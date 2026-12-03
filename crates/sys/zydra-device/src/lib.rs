//! Virtual Android 14 device identity presets, GPX/KML GPS route player, and thread-safe
//! virtual hardware sensor controller.

mod gps;
mod presets;
mod sensors;

use parking_lot::RwLock;
use std::time::Duration;
use zydra_types::{DeviceIdentity, GpsPoint, SensorState, ZydraResult};

pub use gps::{haversine_distance_m, initial_bearing_deg, GpsRoutePlayer, RouteWaypoint};
pub use presets::DevicePreset;
pub use sensors::{SensorController, SensorSubscription, VALID_ORIENTATIONS};

/// Unified per-instance virtual device identity, GPS, and sensor simulator.
#[derive(Debug)]
pub struct DeviceSimulator {
    identity: RwLock<DeviceIdentity>,
    gps: RwLock<GpsPoint>,
    route: RwLock<Option<GpsRoutePlayer>>,
    sensors: SensorController,
}

impl Default for DeviceSimulator {
    fn default() -> Self {
        Self::from_preset(DevicePreset::Pixel8)
    }
}

impl DeviceSimulator {
    /// Create a simulator from an explicit [`DeviceIdentity`].
    pub fn new(identity: DeviceIdentity) -> Self {
        Self {
            identity: RwLock::new(identity),
            gps: RwLock::new(GpsPoint::default()),
            route: RwLock::new(None),
            sensors: SensorController::default(),
        }
    }

    /// Create a simulator initialized from a realistic ARM64 Android 14 [`DevicePreset`].
    pub fn from_preset(preset: DevicePreset) -> Self {
        Self::new(preset.build_identity())
    }

    /// Create a simulator with explicit identity, GPS point, and initial sensor state.
    pub fn with_state(identity: DeviceIdentity, gps: GpsPoint, sensors: SensorState) -> Self {
        Self {
            identity: RwLock::new(identity),
            gps: RwLock::new(gps),
            route: RwLock::new(None),
            sensors: SensorController::new(sensors),
        }
    }

    /// Return the current [`DeviceIdentity`].
    pub fn identity(&self) -> DeviceIdentity {
        self.identity.read().clone()
    }

    /// Replace the live [`DeviceIdentity`].
    pub fn set_identity(&self, identity: DeviceIdentity) {
        *self.identity.write() = identity;
    }

    /// Switch to a fresh randomized [`DeviceIdentity`] generated from `preset` and return it.
    pub fn apply_preset(&self, preset: DevicePreset) -> DeviceIdentity {
        let next = preset.build_identity();
        self.set_identity(next.clone());
        next
    }

    /// Return the static/last-set [`GpsPoint`] (or active interpolated route point if playing).
    pub fn current_gps(&self) -> GpsPoint {
        if let Some(player) = self.route.read().as_ref() {
            if player.is_playing() {
                return player.current_point();
            }
        }
        *self.gps.read()
    }

    /// Set a static mock [`GpsPoint`] (pauses any active route playback).
    pub fn set_gps(&self, point: GpsPoint) {
        if let Some(player) = self.route.write().as_mut() {
            player.pause();
        }
        *self.gps.write() = point;
    }

    /// Load a GPX route onto this device simulator.
    pub fn load_gpx_route(&self, gpx_xml: &str, speed_mps: f32, loop_route: bool) -> ZydraResult<()> {
        let player = GpsRoutePlayer::from_gpx(gpx_xml)?
            .with_speed_mps(speed_mps)?
            .with_looping(loop_route);
        self.set_route(player);
        Ok(())
    }

    /// Load a KML route onto this device simulator.
    pub fn load_kml_route(&self, kml_xml: &str, speed_mps: f32, loop_route: bool) -> ZydraResult<()> {
        let player = GpsRoutePlayer::from_kml(kml_xml)?
            .with_speed_mps(speed_mps)?
            .with_looping(loop_route);
        self.set_route(player);
        Ok(())
    }

    /// Attach a preconfigured [`GpsRoutePlayer`] and sync the static GPS coordinate to its start.
    pub fn set_route(&self, player: GpsRoutePlayer) {
        let start = player.sample_at(Duration::ZERO);
        *self.gps.write() = start;
        *self.route.write() = Some(player);
    }

    /// Clear any attached GPS route.
    pub fn clear_route(&self) {
        *self.route.write() = None;
    }

    /// Start live playback on the loaded GPS route.
    pub fn start_route(&self) -> bool {
        if let Some(player) = self.route.write().as_mut() {
            player.start();
            true
        } else {
            false
        }
    }

    /// Pause live playback on the loaded GPS route and snapshot the current position.
    pub fn pause_route(&self) {
        if let Some(player) = self.route.write().as_mut() {
            player.pause();
            *self.gps.write() = player.current_point();
        }
    }

    /// Sample the loaded route at an explicit elapsed [`Duration`], if a route is loaded.
    pub fn sample_route_at(&self, elapsed: Duration) -> Option<GpsPoint> {
        self.route
            .read()
            .as_ref()
            .map(|player| player.sample_at(elapsed))
    }

    /// Access the thread-safe [`SensorController`].
    pub fn sensors(&self) -> &SensorController {
        &self.sensors
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use zydra_types::{ZydraError, ANDROID_14_API_LEVEL};

    #[test]
    fn all_presets_generate_valid_unique_android_14_identities() {
        assert_eq!(DevicePreset::all().len(), 6);

        let mut android_ids = HashSet::new();
        let mut serials = HashSet::new();

        for &preset in DevicePreset::all() {
            // Slug and display name round-trip cleanly.
            assert_eq!(DevicePreset::from_name(preset.display_name()), Some(preset));
            assert_eq!(DevicePreset::from_name(preset.slug()), Some(preset));

            let id_a = preset.build_identity();
            let id_b = preset.build_identity();

            assert_eq!(id_a.sdk_int, ANDROID_14_API_LEVEL);
            assert_eq!(id_a.release, "14");
            assert_eq!(id_a.abi, "arm64-v8a");
            assert!(id_a.fingerprint.contains(":14/"));
            assert!(id_a.fingerprint.ends_with(":user/release-keys"));
            assert_eq!(id_a.android_id.len(), 16);
            assert!(id_a.android_id.chars().all(|c| c.is_ascii_hexdigit()));

            // Each invocation produces a unique ANDROID_ID and serial.
            assert_ne!(id_a.android_id, id_b.android_id);
            assert_ne!(id_a.serial, id_b.serial);

            assert!(android_ids.insert(id_a.android_id));
            assert!(android_ids.insert(id_b.android_id));
            assert!(serials.insert(id_a.serial));
            assert!(serials.insert(id_b.serial));
        }

        let tablet = DevicePreset::GenericTablet.build_identity();
        assert_eq!((tablet.screen_width, tablet.screen_height), (1200, 1920));
    }

    #[test]
    fn gpx_route_parsing_and_time_interpolation() {
        let gpx = r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="Zydra">
  <trk>
    <name>Market St Walk</name>
    <trkseg>
      <trkpt lat="37.7749" lon="-122.4194">
        <ele>10.0</ele>
        <time>2026-01-01T00:00:00Z</time>
      </trkpt>
      <trkpt lon="-122.4094" lat="37.7749">
        <ele>30.0</ele>
        <time>2026-01-01T00:02:00Z</time>
      </trkpt>
    </trkseg>
  </trk>
</gpx>"#;

        let player = GpsRoutePlayer::from_gpx(gpx)
            .expect("parse GPX")
            .with_speed_mps(10.0)
            .expect("set speed");
        assert_eq!(player.waypoints().len(), 2);

        let dist = player.total_distance_m();
        // ~0.01 deg longitude at 37.7749 N is roughly ~880 meters.
        assert!(
            dist > 800.0 && dist < 950.0,
            "unexpected haversine distance: {dist} m"
        );

        let dur = player.total_duration_secs();
        let mid = player.sample_at_secs(dur / 2.0);
        assert!((mid.latitude - 37.7749).abs() < 1e-6);
        assert!((mid.longitude - (-122.4144)).abs() < 1e-5);
        assert!((mid.altitude_m - 20.0).abs() < 0.1);
        assert_eq!(mid.speed_mps, 10.0);
        // Moving due East => bearing ~90 deg.
        assert!(
            (mid.bearing_deg - 90.0).abs() < 1.0,
            "expected ~90 deg East bearing, got {}",
            mid.bearing_deg
        );

        // Past the end (non-looping) clamps to final waypoint with speed 0.
        let end = player.sample_at_secs(dur + 60.0);
        assert!((end.longitude - (-122.4094)).abs() < 1e-6);
        assert_eq!(end.speed_mps, 0.0);
    }

    #[test]
    fn kml_route_parsing_and_looping_interpolation() {
        let kml = r#"<?xml version="1.0" encoding="UTF-8"?>
<kml xmlns="http://www.opengis.net/kml/2.2">
  <Document>
    <Placemark>
      <LineString>
        <coordinates>
          -122.0840,37.4220,5.0
          -122.0840,37.4320,25.0
        </coordinates>
      </LineString>
    </Placemark>
  </Document>
</kml>"#;

        let sim = DeviceSimulator::from_preset(DevicePreset::SamsungGalaxyS24);
        sim.load_kml_route(kml, 20.0, true)
            .expect("load KML route");

        let start = sim
            .sample_route_at(Duration::ZERO)
            .expect("sample KML at t=0");
        assert!((start.latitude - 37.4220).abs() < 1e-6);
        assert!((start.longitude - (-122.0840)).abs() < 1e-6);
        assert!((start.altitude_m - 5.0).abs() < 1e-6);
        // Moving due North => bearing ~0 deg.
        assert!(
            start.bearing_deg < 1.0 || start.bearing_deg > 359.0,
            "expected ~0 deg North bearing, got {}",
            start.bearing_deg
        );

        // Verify looping wraps cleanly back onto the route after total_duration.
        let player = GpsRoutePlayer::from_kml(kml)
            .expect("parse KML")
            .with_speed_mps(20.0)
            .expect("speed")
            .with_looping(true);
        let half_t = player.total_duration_secs() / 2.0;
        let looped_half = player.sample_at_secs(player.total_duration_secs() + half_t);
        assert!((looped_half.latitude - 37.4270).abs() < 1e-4);
        assert!((looped_half.altitude_m - 15.0).abs() < 0.2);
    }

    #[test]
    fn sensor_controller_transitions_validation_and_subscriptions() {
        let sim = DeviceSimulator::from_preset(DevicePreset::OnePlus12);
        let sensors = sim.sensors();
        let sub = sensors.subscribe();
        assert_eq!(sensors.subscriber_count(), 1);

        sensors
            .set_battery(42, false, 34.2)
            .expect("update battery");
        let ev1 = sub.try_recv().expect("receive battery event");
        assert_eq!(ev1.battery_level, 42);
        assert!(!ev1.battery_charging);
        assert!((ev1.battery_temp_c - 34.2).abs() < 1e-4);

        sensors
            .set_accelerometer([1.2, 8.9, -0.5])
            .expect("update accel");
        let ev2 = sub.try_recv().expect("receive accel event");
        assert_eq!(ev2.accelerometer, [1.2, 8.9, -0.5]);

        sensors
            .set_gyroscope([0.1, -0.2, 0.3])
            .expect("update gyro");
        let ev3 = sub.try_recv().expect("receive gyro event");
        assert_eq!(ev3.gyroscope, [0.1, -0.2, 0.3]);

        for valid_angle in [0u16, 90, 180, 270] {
            sensors
                .set_orientation(valid_angle)
                .expect("valid orientation");
            let ev = sub.try_recv().expect("receive orientation event");
            assert_eq!(ev.orientation_deg, valid_angle);
        }

        // Invalid battery level and orientation angles are rejected without mutating state.
        assert!(matches!(
            sensors.set_battery_level(101),
            Err(ZydraError::Usage(_))
        ));
        assert!(matches!(
            sensors.set_orientation(45),
            Err(ZydraError::Usage(_))
        ));
        assert_eq!(sensors.state().battery_level, 42);
        assert_eq!(sensors.state().orientation_deg, 270);

        // Dropping subscription automatically prunes subscriber on next broadcast.
        drop(sub);
        sensors.set_battery_charging(true);
        assert_eq!(sensors.subscriber_count(), 0);
    }
}
