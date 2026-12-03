//! GPX and KML GPS route parser and time-based live coordinate interpolator.

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use zydra_types::{GpsPoint, ZydraError, ZydraResult};

const EARTH_RADIUS_M: f64 = 6_371_000.0;
const DEFAULT_ROUTE_SPEED_MPS: f32 = 5.0;
const DEFAULT_ACCURACY_M: f32 = 4.5;

/// A parsed waypoint along a GPS track.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RouteWaypoint {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_m: f64,
    pub timestamp_ms: Option<i64>,
}

/// Parses GPX and KML GPS routes and interpolates live [`GpsPoint`] positions over time.
#[derive(Debug, Clone)]
pub struct GpsRoutePlayer {
    waypoints: Vec<RouteWaypoint>,
    cumulative_dist_m: Vec<f64>,
    speed_mps: f32,
    accuracy_m: f32,
    loop_route: bool,
    accumulated_elapsed: Duration,
    started_at: Option<Instant>,
}

impl GpsRoutePlayer {
    /// Construct a player from explicit waypoints (must contain at least 1 valid waypoint).
    pub fn from_waypoints(waypoints: Vec<RouteWaypoint>) -> ZydraResult<Self> {
        if waypoints.is_empty() {
            return Err(ZydraError::Format(
                "GPS route must contain at least one waypoint".to_string(),
            ));
        }
        for (i, wp) in waypoints.iter().enumerate() {
            validate_coords(wp.latitude, wp.longitude).map_err(|msg| {
                ZydraError::Format(format!("invalid waypoint #{i}: {msg}"))
            })?;
        }

        let mut cumulative_dist_m = Vec::with_capacity(waypoints.len());
        cumulative_dist_m.push(0.0);
        let mut total = 0.0;
        for pair in waypoints.windows(2) {
            total += haversine_distance_m(
                pair[0].latitude,
                pair[0].longitude,
                pair[1].latitude,
                pair[1].longitude,
            );
            cumulative_dist_m.push(total);
        }

        Ok(Self {
            waypoints,
            cumulative_dist_m,
            speed_mps: DEFAULT_ROUTE_SPEED_MPS,
            accuracy_m: DEFAULT_ACCURACY_M,
            loop_route: false,
            accumulated_elapsed: Duration::ZERO,
            started_at: None,
        })
    }

    /// Parse a GPX XML document containing `<trkpt lat="..." lon="...">` (or `<rtept>` / `<wpt>`).
    pub fn from_gpx(gpx_xml: &str) -> ZydraResult<Self> {
        let mut waypoints = parse_gpx_tag_points(gpx_xml, "trkpt")?;
        if waypoints.is_empty() {
            waypoints = parse_gpx_tag_points(gpx_xml, "rtept")?;
        }
        if waypoints.is_empty() {
            waypoints = parse_gpx_tag_points(gpx_xml, "wpt")?;
        }
        if waypoints.is_empty() {
            return Err(ZydraError::Format(
                "no <trkpt>, <rtept>, or <wpt> waypoints found in GPX input".to_string(),
            ));
        }
        Self::from_waypoints(waypoints)
    }

    /// Parse a KML XML document containing `<coordinates>lon,lat[,alt] ...</coordinates>`.
    pub fn from_kml(kml_xml: &str) -> ZydraResult<Self> {
        let mut waypoints = Vec::new();
        let lower = kml_xml.to_ascii_lowercase();
        let mut cursor = 0usize;

        while let Some(rel_open) = lower[cursor..].find("<coordinates") {
            let tag_start = cursor + rel_open;
            let Some(rel_gt) = kml_xml[tag_start..].find('>') else {
                return Err(ZydraError::Format(
                    "unterminated <coordinates> tag in KML".to_string(),
                ));
            };
            let body_start = tag_start + rel_gt + 1;
            let Some(rel_close) = lower[body_start..].find("</coordinates>") else {
                return Err(ZydraError::Format(
                    "missing closing </coordinates> tag in KML".to_string(),
                ));
            };
            let body_end = body_start + rel_close;
            let body = &kml_xml[body_start..body_end];

            for token in body.split_whitespace() {
                let mut parts = token.split(',');
                let lon_str = parts.next().ok_or_else(|| {
                    ZydraError::Format(format!("malformed KML coordinate tuple '{token}'"))
                })?;
                let lat_str = parts.next().ok_or_else(|| {
                    ZydraError::Format(format!("missing latitude in KML tuple '{token}'"))
                })?;
                let alt_str = parts.next();

                let longitude: f64 = lon_str.trim().parse().map_err(|_| {
                    ZydraError::Format(format!("invalid KML longitude '{lon_str}'"))
                })?;
                let latitude: f64 = lat_str.trim().parse().map_err(|_| {
                    ZydraError::Format(format!("invalid KML latitude '{lat_str}'"))
                })?;
                let altitude_m: f64 = match alt_str {
                    Some(s) if !s.trim().is_empty() => s.trim().parse().map_err(|_| {
                        ZydraError::Format(format!("invalid KML altitude '{s}'"))
                    })?,
                    _ => 0.0,
                };

                validate_coords(latitude, longitude).map_err(ZydraError::Format)?;
                waypoints.push(RouteWaypoint {
                    latitude,
                    longitude,
                    altitude_m,
                    timestamp_ms: None,
                });
            }

            cursor = body_end + "</coordinates>".len();
        }

        if waypoints.is_empty() {
            return Err(ZydraError::Format(
                "no <coordinates> waypoints found in KML input".to_string(),
            ));
        }

        Self::from_waypoints(waypoints)
    }

    /// Configure playback ground speed in meters per second.
    pub fn with_speed_mps(mut self, speed_mps: f32) -> ZydraResult<Self> {
        if !speed_mps.is_finite() || speed_mps <= 0.0 {
            return Err(ZydraError::Usage(
                "route playback speed_mps must be finite and > 0".to_string(),
            ));
        }
        self.speed_mps = speed_mps;
        Ok(self)
    }

    /// Configure whether route playback loops back to the start upon reaching the end.
    pub fn with_looping(mut self, loop_route: bool) -> Self {
        self.loop_route = loop_route;
        self
    }

    /// Configure simulated horizontal accuracy in meters.
    pub fn with_accuracy_m(mut self, accuracy_m: f32) -> Self {
        self.accuracy_m = accuracy_m.max(0.5);
        self
    }

    /// Return the parsed waypoints.
    pub fn waypoints(&self) -> &[RouteWaypoint] {
        &self.waypoints
    }

    /// Total route length in meters.
    pub fn total_distance_m(&self) -> f64 {
        *self.cumulative_dist_m.last().unwrap_or(&0.0)
    }

    /// Total duration in seconds at the configured `speed_mps`.
    pub fn total_duration_secs(&self) -> f64 {
        self.total_distance_m() / f64::from(self.speed_mps)
    }

    /// Start (or resume) live wall-clock playback.
    pub fn start(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
    }

    /// Pause live playback, preserving the accumulated elapsed position.
    pub fn pause(&mut self) {
        if let Some(started) = self.started_at.take() {
            self.accumulated_elapsed += started.elapsed();
        }
    }

    /// Reset playback position back to `t = 0`.
    pub fn reset(&mut self) {
        self.accumulated_elapsed = Duration::ZERO;
        if self.started_at.is_some() {
            self.started_at = Some(Instant::now());
        }
    }

    /// Returns `true` if live wall-clock playback is currently running.
    pub fn is_playing(&self) -> bool {
        self.started_at.is_some()
    }

    /// Return total elapsed playback time.
    pub fn elapsed(&self) -> Duration {
        match self.started_at {
            Some(started) => self.accumulated_elapsed + started.elapsed(),
            None => self.accumulated_elapsed,
        }
    }

    /// Sample the interpolated [`GpsPoint`] at the player's live elapsed time.
    pub fn current_point(&self) -> GpsPoint {
        self.sample_at(self.elapsed())
    }

    /// Interpolate a [`GpsPoint`] at an explicit elapsed [`Duration`].
    pub fn sample_at(&self, elapsed: Duration) -> GpsPoint {
        self.sample_at_secs(elapsed.as_secs_f64())
    }

    /// Interpolate a [`GpsPoint`] at an explicit elapsed time in seconds.
    pub fn sample_at_secs(&self, elapsed_secs: f64) -> GpsPoint {
        let total_dist = self.total_distance_m();
        if self.waypoints.len() == 1 || total_dist <= 0.0 {
            let wp = self.waypoints[0];
            return GpsPoint {
                latitude: wp.latitude,
                longitude: wp.longitude,
                altitude_m: wp.altitude_m,
                speed_mps: 0.0,
                bearing_deg: 0.0,
                accuracy_m: self.accuracy_m,
            };
        }

        let clamped_secs = elapsed_secs.max(0.0);
        let raw_dist = clamped_secs * f64::from(self.speed_mps);

        let target_dist = if self.loop_route {
            raw_dist % total_dist
        } else if raw_dist >= total_dist {
            let last = *self.waypoints.last().expect("non-empty waypoints");
            let prev = self.waypoints[self.waypoints.len() - 2];
            return GpsPoint {
                latitude: last.latitude,
                longitude: last.longitude,
                altitude_m: last.altitude_m,
                speed_mps: 0.0,
                bearing_deg: initial_bearing_deg(
                    prev.latitude,
                    prev.longitude,
                    last.latitude,
                    last.longitude,
                ),
                accuracy_m: self.accuracy_m,
            };
        } else {
            raw_dist
        };

        // Locate the active segment `[seg_idx, seg_idx + 1]` containing `target_dist`.
        let mut seg_idx = 0usize;
        for i in 0..(self.cumulative_dist_m.len() - 1) {
            if target_dist >= self.cumulative_dist_m[i]
                && target_dist <= self.cumulative_dist_m[i + 1]
            {
                seg_idx = i;
                break;
            }
        }

        let seg_start = self.cumulative_dist_m[seg_idx];
        let seg_end = self.cumulative_dist_m[seg_idx + 1];
        let seg_len = seg_end - seg_start;
        let frac = if seg_len > 0.0 {
            ((target_dist - seg_start) / seg_len).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let a = self.waypoints[seg_idx];
        let b = self.waypoints[seg_idx + 1];

        GpsPoint {
            latitude: a.latitude + (b.latitude - a.latitude) * frac,
            longitude: a.longitude + (b.longitude - a.longitude) * frac,
            altitude_m: a.altitude_m + (b.altitude_m - a.altitude_m) * frac,
            speed_mps: self.speed_mps,
            bearing_deg: initial_bearing_deg(a.latitude, a.longitude, b.latitude, b.longitude),
            accuracy_m: self.accuracy_m,
        }
    }
}

/// Great-circle Haversine distance in meters between two WGS-84 coordinates.
pub fn haversine_distance_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let d_phi = (lat2 - lat1).to_radians();
    let d_lambda = (lon2 - lon1).to_radians();

    let a = (d_phi / 2.0).sin().powi(2)
        + phi1.cos() * phi2.cos() * (d_lambda / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).max(0.0).sqrt());
    EARTH_RADIUS_M * c
}

/// Initial forward azimuth bearing in degrees `[0.0, 360.0)` from `(lat1, lon1)` toward `(lat2, lon2)`.
pub fn initial_bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f32 {
    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let d_lambda = (lon2 - lon1).to_radians();

    let y = d_lambda.sin() * phi2.cos();
    let x = phi1.cos() * phi2.sin() - phi1.sin() * phi2.cos() * d_lambda.cos();
    let deg = y.atan2(x).to_degrees();
    ((deg + 360.0) % 360.0) as f32
}

fn validate_coords(lat: f64, lon: f64) -> Result<(), String> {
    if !lat.is_finite() || !(-90.0..=90.0).contains(&lat) {
        return Err(format!("latitude {lat} out of [-90, 90] range"));
    }
    if !lon.is_finite() || !(-180.0..=180.0).contains(&lon) {
        return Err(format!("longitude {lon} out of [-180, 180] range"));
    }
    Ok(())
}

fn parse_gpx_tag_points(xml: &str, tag: &str) -> ZydraResult<Vec<RouteWaypoint>> {
    let mut points = Vec::new();
    let open_needle = format!("<{tag}");
    let close_needle = format!("</{tag}>");
    let lower = xml.to_ascii_lowercase();
    let mut cursor = 0usize;

    while let Some(rel_start) = lower[cursor..].find(&open_needle) {
        let tag_start = cursor + rel_start;
        // Verify tag name boundary (next char must be whitespace, '>', or '/').
        let after_name = tag_start + open_needle.len();
        if let Some(ch) = xml[after_name..].chars().next() {
            if !ch.is_whitespace() && ch != '>' && ch != '/' {
                cursor = after_name;
                continue;
            }
        }

        let Some(rel_gt) = xml[tag_start..].find('>') else {
            return Err(ZydraError::Format(format!(
                "unterminated <{tag}> element in GPX"
            )));
        };
        let open_end = tag_start + rel_gt;
        let open_slice = &xml[after_name..open_end];
        let self_closing = open_slice.trim_end().ends_with('/');
        let attrs_slice = open_slice.trim_end_matches('/').trim();

        let lat_str = extract_xml_attr(attrs_slice, "lat").ok_or_else(|| {
            ZydraError::Format(format!("GPX <{tag}> missing required 'lat' attribute"))
        })?;
        let lon_str = extract_xml_attr(attrs_slice, "lon").ok_or_else(|| {
            ZydraError::Format(format!("GPX <{tag}> missing required 'lon' attribute"))
        })?;

        let latitude: f64 = lat_str
            .parse()
            .map_err(|_| ZydraError::Format(format!("invalid GPX lat '{lat_str}'")))?;
        let longitude: f64 = lon_str
            .parse()
            .map_err(|_| ZydraError::Format(format!("invalid GPX lon '{lon_str}'")))?;
        validate_coords(latitude, longitude).map_err(ZydraError::Format)?;

        let (altitude_m, timestamp_ms, next_cursor) = if self_closing {
            (0.0, None, open_end + 1)
        } else {
            let body_start = open_end + 1;
            let Some(rel_close) = lower[body_start..].find(&close_needle) else {
                return Err(ZydraError::Format(format!(
                    "missing closing </{tag}> tag in GPX"
                )));
            };
            let body_end = body_start + rel_close;
            let body = &xml[body_start..body_end];

            let ele = extract_xml_child_text(body, "ele")
                .map(|s| {
                    s.trim()
                        .parse::<f64>()
                        .map_err(|_| ZydraError::Format(format!("invalid GPX <ele> '{s}'")))
                })
                .transpose()?
                .unwrap_or(0.0);

            let ts = extract_xml_child_text(body, "time").and_then(|s| {
                DateTime::parse_from_rfc3339(s.trim())
                    .ok()
                    .map(|dt| dt.timestamp_millis())
            });

            (ele, ts, body_end + close_needle.len())
        };

        points.push(RouteWaypoint {
            latitude,
            longitude,
            altitude_m,
            timestamp_ms,
        });
        cursor = next_cursor;
    }

    Ok(points)
}

fn extract_xml_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let bytes = attrs.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let key = &attrs[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            break;
        }
        i += 1; // skip '='
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            break;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let val = &attrs[val_start..i];
        if i < bytes.len() {
            i += 1; // skip closing quote
        }
        if key.eq_ignore_ascii_case(name) {
            return Some(val);
        }
    }
    None
}

fn extract_xml_child_text<'a>(body: &'a str, child_tag: &str) -> Option<&'a str> {
    let lower = body.to_ascii_lowercase();
    let open = format!("<{child_tag}>");
    let close = format!("</{child_tag}>");
    let start = lower.find(&open)? + open.len();
    let end = start + lower[start..].find(&close)?;
    Some(&body[start..end])
}
