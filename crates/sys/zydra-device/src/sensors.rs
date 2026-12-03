//! Thread-safe virtual Android sensor controller (battery, accelerometer, gyroscope, orientation)
//! with live state-change subscriptions.

use parking_lot::{Mutex, RwLock};
use std::sync::mpsc::{self, Receiver, RecvError, RecvTimeoutError, Sender, TryRecvError};
use std::time::Duration;
use zydra_types::{SensorState, ZydraError, ZydraResult};

/// Valid Android screen rotation angles in degrees.
pub const VALID_ORIENTATIONS: [u16; 4] = [0, 90, 180, 270];

/// Live subscription stream receiving [`SensorState`] updates from a [`SensorController`].
#[derive(Debug)]
pub struct SensorSubscription {
    rx: Receiver<SensorState>,
}

impl SensorSubscription {
    /// Block until the next [`SensorState`] update arrives (or the controller is dropped).
    pub fn recv(&self) -> Result<SensorState, RecvError> {
        self.rx.recv()
    }

    /// Non-blocking poll for the next [`SensorState`] update.
    pub fn try_recv(&self) -> Result<SensorState, TryRecvError> {
        self.rx.try_recv()
    }

    /// Wait up to `timeout` for the next [`SensorState`] update.
    pub fn recv_timeout(&self, timeout: Duration) -> Result<SensorState, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }
}

/// Thread-safe virtual hardware sensor state & subscription broadcaster.
#[derive(Debug)]
pub struct SensorController {
    state: RwLock<SensorState>,
    subscribers: Mutex<Vec<Sender<SensorState>>>,
}

impl Default for SensorController {
    fn default() -> Self {
        Self::new(SensorState::default())
    }
}

impl SensorController {
    /// Create a sensor controller initialized to `initial`.
    pub fn new(initial: SensorState) -> Self {
        Self {
            state: RwLock::new(initial),
            subscribers: Mutex::new(Vec::new()),
        }
    }

    /// Read the current [`SensorState`].
    pub fn state(&self) -> SensorState {
        *self.state.read()
    }

    /// Subscribe to future [`SensorState`] transitions.
    pub fn subscribe(&self) -> SensorSubscription {
        let (tx, rx) = mpsc::channel();
        self.subscribers.lock().push(tx);
        SensorSubscription { rx }
    }

    /// Number of currently connected subscribers.
    pub fn subscriber_count(&self) -> usize {
        self.subscribers.lock().len()
    }

    /// Replace the entire [`SensorState`] atomically (validating battery level & orientation).
    pub fn set_state(&self, next: SensorState) -> ZydraResult<()> {
        validate_sensor_state(&next)?;
        {
            let mut guard = self.state.write();
            *guard = next;
        }
        self.broadcast(next);
        Ok(())
    }

    /// Update battery level (`0..=100`), charging status, and temperature (°C).
    pub fn set_battery(&self, level: u8, charging: bool, temp_c: f32) -> ZydraResult<()> {
        validate_battery_level(level)?;
        validate_finite("battery_temp_c", temp_c)?;
        let snapshot = {
            let mut guard = self.state.write();
            guard.battery_level = level;
            guard.battery_charging = charging;
            guard.battery_temp_c = temp_c;
            *guard
        };
        self.broadcast(snapshot);
        Ok(())
    }

    /// Update battery percentage (`0..=100`).
    pub fn set_battery_level(&self, level: u8) -> ZydraResult<()> {
        validate_battery_level(level)?;
        let snapshot = {
            let mut guard = self.state.write();
            guard.battery_level = level;
            *guard
        };
        self.broadcast(snapshot);
        Ok(())
    }

    /// Update battery charging state.
    pub fn set_battery_charging(&self, charging: bool) {
        let snapshot = {
            let mut guard = self.state.write();
            guard.battery_charging = charging;
            *guard
        };
        self.broadcast(snapshot);
    }

    /// Update battery temperature in Celsius.
    pub fn set_battery_temp(&self, temp_c: f32) -> ZydraResult<()> {
        validate_finite("battery_temp_c", temp_c)?;
        let snapshot = {
            let mut guard = self.state.write();
            guard.battery_temp_c = temp_c;
            *guard
        };
        self.broadcast(snapshot);
        Ok(())
    }

    /// Update 3-axis accelerometer reading `[x, y, z]` in m/s².
    pub fn set_accelerometer(&self, xyz: [f32; 3]) -> ZydraResult<()> {
        validate_vec3("accelerometer", xyz)?;
        let snapshot = {
            let mut guard = self.state.write();
            guard.accelerometer = xyz;
            *guard
        };
        self.broadcast(snapshot);
        Ok(())
    }

    /// Update 3-axis gyroscope angular velocity `[x, y, z]` in rad/s.
    pub fn set_gyroscope(&self, xyz: [f32; 3]) -> ZydraResult<()> {
        validate_vec3("gyroscope", xyz)?;
        let snapshot = {
            let mut guard = self.state.write();
            guard.gyroscope = xyz;
            *guard
        };
        self.broadcast(snapshot);
        Ok(())
    }

    /// Update screen orientation in degrees (`0`, `90`, `180`, or `270`).
    pub fn set_orientation(&self, degrees: u16) -> ZydraResult<()> {
        validate_orientation(degrees)?;
        let snapshot = {
            let mut guard = self.state.write();
            guard.orientation_deg = degrees;
            *guard
        };
        self.broadcast(snapshot);
        Ok(())
    }

    fn broadcast(&self, snapshot: SensorState) {
        let mut subs = self.subscribers.lock();
        subs.retain(|tx| tx.send(snapshot).is_ok());
    }
}

fn validate_sensor_state(state: &SensorState) -> ZydraResult<()> {
    validate_battery_level(state.battery_level)?;
    validate_finite("battery_temp_c", state.battery_temp_c)?;
    validate_vec3("accelerometer", state.accelerometer)?;
    validate_vec3("gyroscope", state.gyroscope)?;
    validate_orientation(state.orientation_deg)?;
    Ok(())
}

fn validate_battery_level(level: u8) -> ZydraResult<()> {
    if level > 100 {
        return Err(ZydraError::Usage(format!(
            "battery_level must be in 0..=100, got {level}"
        )));
    }
    Ok(())
}

fn validate_orientation(degrees: u16) -> ZydraResult<()> {
    if !VALID_ORIENTATIONS.contains(&degrees) {
        return Err(ZydraError::Usage(format!(
            "orientation_deg must be one of 0, 90, 180, 270; got {degrees}"
        )));
    }
    Ok(())
}

fn validate_finite(field: &str, value: f32) -> ZydraResult<()> {
    if !value.is_finite() {
        return Err(ZydraError::Usage(format!("{field} must be finite")));
    }
    Ok(())
}

fn validate_vec3(field: &str, xyz: [f32; 3]) -> ZydraResult<()> {
    if !xyz.iter().all(|v| v.is_finite()) {
        return Err(ZydraError::Usage(format!(
            "{field} vector components must all be finite"
        )));
    }
    Ok(())
}
