//! Clean-room `FusedLocationProviderClient` backed by live [`zydra_types::GpsPoint`] updates.

use chrono::Utc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use zydra_types::GpsPoint;

const MAX_LOCATION_HISTORY: usize = 64;

/// Android GMS `Priority` constants for `LocationRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
pub enum LocationPriority {
    HighAccuracy = 100,
    BalancedPowerAccuracy = 102,
    LowPower = 104,
    NoPower = 105,
}

/// Snapshot of a fused location fix delivered to Android apps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocationFix {
    pub point: GpsPoint,
    pub provider: String,
    pub timestamp_ms: i64,
    pub elapsed_realtime_nanos: u64,
    pub mock: bool,
}

/// Active subscription registered via `requestLocationUpdates`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocationRequestSpec {
    pub id: u64,
    pub package_name: String,
    pub interval_ms: u64,
    pub priority: LocationPriority,
}

/// Callback invoked whenever a new [`LocationFix`] arrives.
pub type LocationListener = Arc<dyn Fn(&LocationFix) + Send + Sync>;

struct ActiveSubscription {
    spec: LocationRequestSpec,
    listener: LocationListener,
}

struct LocationState {
    current_gps: GpsPoint,
    last_fix: Option<LocationFix>,
    mock_mode: bool,
    history: VecDeque<LocationFix>,
    subscriptions: BTreeMap<u64, ActiveSubscription>,
}

/// Clean-room Google Play Services `FusedLocationProvider` driven by live [`GpsPoint`] updates.
pub struct FusedLocationProvider {
    origin: Instant,
    next_request_id: AtomicU64,
    state: RwLock<LocationState>,
}

impl Default for FusedLocationProvider {
    fn default() -> Self {
        Self::new(GpsPoint::default())
    }
}

impl FusedLocationProvider {
    pub fn new(initial_gps: GpsPoint) -> Self {
        let origin = Instant::now();
        let initial_fix = LocationFix {
            point: initial_gps,
            provider: "fused".to_string(),
            timestamp_ms: Utc::now().timestamp_millis(),
            elapsed_realtime_nanos: 0,
            mock: false,
        };
        let mut history = VecDeque::with_capacity(MAX_LOCATION_HISTORY);
        history.push_back(initial_fix.clone());

        Self {
            origin,
            next_request_id: AtomicU64::new(1),
            state: RwLock::new(LocationState {
                current_gps: initial_gps,
                last_fix: Some(initial_fix),
                mock_mode: false,
                history,
                subscriptions: BTreeMap::new(),
            }),
        }
    }

    pub fn current_gps(&self) -> GpsPoint {
        self.state.read().current_gps
    }

    /// Mirrors `FusedLocationProviderClient.getLastLocation()`.
    pub fn last_location(&self) -> Option<LocationFix> {
        self.state.read().last_fix.clone()
    }

    pub fn set_mock_mode(&self, enabled: bool) {
        self.state.write().mock_mode = enabled;
    }

    pub fn is_mock_mode(&self) -> bool {
        self.state.read().mock_mode
    }

    /// Apply a live [`GpsPoint`] update from the virtual device controller and notify all listeners.
    pub fn update_location(&self, point: GpsPoint) -> LocationFix {
        let (fix, listeners) = {
            let mut guard = self.state.write();
            guard.current_gps = point;
            let fix = LocationFix {
                point,
                provider: "fused".to_string(),
                timestamp_ms: Utc::now().timestamp_millis(),
                elapsed_realtime_nanos: self.origin.elapsed().as_nanos() as u64,
                mock: guard.mock_mode,
            };
            guard.last_fix = Some(fix.clone());
            if guard.history.len() >= MAX_LOCATION_HISTORY {
                guard.history.pop_front();
            }
            guard.history.push_back(fix.clone());
            let listeners: Vec<LocationListener> = guard
                .subscriptions
                .values()
                .map(|sub| Arc::clone(&sub.listener))
                .collect();
            (fix, listeners)
        };

        for listener in listeners {
            listener(&fix);
        }
        fix
    }

    /// Register a callback for fused location updates (`requestLocationUpdates`).
    pub fn request_location_updates(
        &self,
        package_name: impl Into<String>,
        interval_ms: u64,
        priority: LocationPriority,
        listener: LocationListener,
    ) -> u64 {
        let id = self.next_request_id.fetch_add(1, Ordering::SeqCst);
        let spec = LocationRequestSpec {
            id,
            package_name: package_name.into(),
            interval_ms,
            priority,
        };
        self.state
            .write()
            .subscriptions
            .insert(id, ActiveSubscription { spec, listener });
        id
    }

    pub fn remove_location_updates(&self, request_id: u64) -> bool {
        self.state.write().subscriptions.remove(&request_id).is_some()
    }

    pub fn active_requests(&self) -> Vec<LocationRequestSpec> {
        self.state
            .read()
            .subscriptions
            .values()
            .map(|s| s.spec.clone())
            .collect()
    }

    pub fn location_history(&self, limit: usize) -> Vec<LocationFix> {
        let guard = self.state.read();
        let start = guard.history.len().saturating_sub(limit);
        guard.history.iter().skip(start).cloned().collect()
    }
}
