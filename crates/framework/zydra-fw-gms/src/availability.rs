//! Clean-room `com.google.android.gms.common.GoogleApiAvailability` stub.

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

pub const CONNECTION_RESULT_SUCCESS: i32 = 0;
pub const CONNECTION_RESULT_SERVICE_MISSING: i32 = 1;
pub const CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED: i32 = 2;
pub const CONNECTION_RESULT_SERVICE_DISABLED: i32 = 3;
pub const CONNECTION_RESULT_SERVICE_INVALID: i32 = 9;
pub const CONNECTION_RESULT_SERVICE_UPDATING: i32 = 18;

pub const DEFAULT_GMS_VERSION_CODE: i32 = 243_600_000;
pub const DEFAULT_GMS_VERSION_NAME: &str = "24.36.33 (190400-672625982)";
pub const GMS_PACKAGE_NAME: &str = "com.google.android.gms";
pub const GSF_PACKAGE_NAME: &str = "com.google.android.gsf";

/// Snapshot of `GoogleApiAvailability` configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GmsAvailabilityState {
    pub status_code: i32,
    pub apk_version: i32,
    pub version_name: String,
}

impl Default for GmsAvailabilityState {
    fn default() -> Self {
        Self {
            status_code: CONNECTION_RESULT_SUCCESS,
            apk_version: DEFAULT_GMS_VERSION_CODE,
            version_name: DEFAULT_GMS_VERSION_NAME.to_string(),
        }
    }
}

/// Clean-room `GoogleApiAvailability` returning `SUCCESS (0)` and version `243600000` by default.
pub struct GoogleApiAvailability {
    state: RwLock<GmsAvailabilityState>,
}

impl Default for GoogleApiAvailability {
    fn default() -> Self {
        Self::new()
    }
}

impl GoogleApiAvailability {
    pub fn new() -> Self {
        Self {
            state: RwLock::new(GmsAvailabilityState::default()),
        }
    }

    pub fn with_version(apk_version: i32, version_name: impl Into<String>) -> Self {
        Self {
            state: RwLock::new(GmsAvailabilityState {
                status_code: CONNECTION_RESULT_SUCCESS,
                apk_version,
                version_name: version_name.into(),
            }),
        }
    }

    /// Mirrors `GoogleApiAvailability.isGooglePlayServicesAvailable(Context)`.
    pub fn is_google_play_services_available(&self) -> i32 {
        self.state.read().status_code
    }

    /// Mirrors `GoogleApiAvailability.isGooglePlayServicesAvailable(Context, int minApkVersion)`.
    pub fn is_google_play_services_available_with_min_version(&self, min_apk_version: i32) -> i32 {
        let guard = self.state.read();
        if guard.status_code != CONNECTION_RESULT_SUCCESS {
            return guard.status_code;
        }
        if guard.apk_version >= min_apk_version {
            CONNECTION_RESULT_SUCCESS
        } else {
            CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED
        }
    }

    pub fn apk_version(&self) -> i32 {
        self.state.read().apk_version
    }

    pub fn version_name(&self) -> String {
        self.state.read().version_name.clone()
    }

    pub fn set_status_code(&self, status_code: i32) {
        self.state.write().status_code = status_code;
    }

    pub fn set_apk_version(&self, apk_version: i32) {
        self.state.write().apk_version = apk_version;
    }

    pub fn is_user_resolvable_error(&self, error_code: i32) -> bool {
        matches!(
            error_code,
            CONNECTION_RESULT_SERVICE_MISSING
                | CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED
                | CONNECTION_RESULT_SERVICE_DISABLED
                | CONNECTION_RESULT_SERVICE_INVALID
        )
    }

    pub fn error_string(&self, error_code: i32) -> &'static str {
        match error_code {
            CONNECTION_RESULT_SUCCESS => "SUCCESS",
            CONNECTION_RESULT_SERVICE_MISSING => "SERVICE_MISSING",
            CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED => "SERVICE_VERSION_UPDATE_REQUIRED",
            CONNECTION_RESULT_SERVICE_DISABLED => "SERVICE_DISABLED",
            CONNECTION_RESULT_SERVICE_INVALID => "SERVICE_INVALID",
            CONNECTION_RESULT_SERVICE_UPDATING => "SERVICE_UPDATING",
            _ => "UNKNOWN_ERROR_CODE",
        }
    }
}
