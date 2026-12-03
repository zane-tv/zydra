//! Clean-room Google Play Services (GMS / microG-style) compatibility stubs for Zydra.
//!
//! Ensures popular Android APKs run cleanly without crashing when probing GMS APIs:
//! - [`GoogleApiAvailability`]: reports `SUCCESS (0)` and version `243600000`
//! - [`FusedLocationProvider`]: backed by live [`zydra_types::GpsPoint`] updates
//! - [`FcmStub`]: deterministic per-instance/per-package mock FCM tokens & push queues
//! - [`AccountManagerStub`] & [`GoogleSignInStub`]: per-instance isolated mock accounts
//! - [`PlayIntegrityStub`]: configurable verdicts (`MEETS_BASIC_INTEGRITY`, `MEETS_DEVICE_INTEGRITY`) + nonce echo

pub mod accounts;
pub mod availability;
mod encoding;
pub mod fcm;
pub mod integrity;
pub mod location;

pub use accounts::{
    AccountManagerStub, AndroidAccount, GoogleSignInAccount, GoogleSignInOptions, GoogleSignInStub,
    GOOGLE_ACCOUNT_TYPE,
};
pub use availability::{
    GmsAvailabilityState, GoogleApiAvailability, CONNECTION_RESULT_SERVICE_DISABLED,
    CONNECTION_RESULT_SERVICE_INVALID, CONNECTION_RESULT_SERVICE_MISSING,
    CONNECTION_RESULT_SERVICE_UPDATING, CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED,
    CONNECTION_RESULT_SUCCESS, DEFAULT_GMS_VERSION_CODE, DEFAULT_GMS_VERSION_NAME,
    GMS_PACKAGE_NAME, GSF_PACKAGE_NAME,
};
pub use fcm::{FcmMessage, FcmStub};
pub use integrity::{
    AccountIntegrityDetails, AccountLicensingVerdict, AppIntegrityDetails, AppRecognitionVerdict,
    DeviceIntegrityDetails, DeviceRecognitionVerdict, IntegrityPayload, IntegrityRequestDetails,
    IntegrityTokenRequest, IntegrityTokenResponse, IntegrityVerdictConfig, PlayIntegrityStub,
};
pub use location::{
    FusedLocationProvider, LocationFix, LocationListener, LocationPriority, LocationRequestSpec,
};

use zydra_types::{GpsPoint, InstanceId};

/// Aggregated per-instance GMS compatibility services facade.
pub struct GmsServices {
    pub instance_id: InstanceId,
    pub availability: GoogleApiAvailability,
    pub location: FusedLocationProvider,
    pub fcm: FcmStub,
    pub accounts: AccountManagerStub,
    pub google_sign_in: GoogleSignInStub,
    pub play_integrity: PlayIntegrityStub,
}

impl GmsServices {
    pub fn new(instance_id: InstanceId, initial_gps: GpsPoint) -> Self {
        Self {
            availability: GoogleApiAvailability::new(),
            location: FusedLocationProvider::new(initial_gps),
            fcm: FcmStub::new(instance_id.clone()),
            accounts: AccountManagerStub::new(instance_id.clone()),
            google_sign_in: GoogleSignInStub::new(instance_id.clone()),
            play_integrity: PlayIntegrityStub::new(instance_id.clone()),
            instance_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[test]
    fn google_api_availability_reports_success_and_version_243600000() {
        let avail = GoogleApiAvailability::new();
        assert_eq!(avail.is_google_play_services_available(), CONNECTION_RESULT_SUCCESS);
        assert_eq!(avail.apk_version(), 243_600_000);
        assert_eq!(
            avail.is_google_play_services_available_with_min_version(240_000_000),
            CONNECTION_RESULT_SUCCESS
        );
        assert_eq!(
            avail.is_google_play_services_available_with_min_version(250_000_000),
            CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED
        );
        assert!(avail.is_user_resolvable_error(CONNECTION_RESULT_SERVICE_VERSION_UPDATE_REQUIRED));
        assert_eq!(avail.error_string(CONNECTION_RESULT_SUCCESS), "SUCCESS");
    }

    #[test]
    fn fused_location_provider_tracks_live_gps_updates_and_notifies_listeners() {
        let initial = GpsPoint {
            latitude: 37.7749,
            longitude: -122.4194,
            altitude_m: 12.0,
            speed_mps: 0.0,
            bearing_deg: 0.0,
            accuracy_m: 5.0,
        };
        let provider = FusedLocationProvider::new(initial);
        assert_eq!(provider.last_location().unwrap().point.latitude, 37.7749);

        let received = Arc::new(Mutex::new(Vec::<GpsPoint>::new()));
        let recv_clone = Arc::clone(&received);
        let req_id = provider.request_location_updates(
            "com.example.maps",
            1_000,
            LocationPriority::HighAccuracy,
            Arc::new(move |fix| {
                recv_clone.lock().push(fix.point);
            }),
        );
        assert_eq!(provider.active_requests().len(), 1);

        let tokyo = GpsPoint {
            latitude: 35.6762,
            longitude: 139.6503,
            altitude_m: 40.0,
            speed_mps: 2.5,
            bearing_deg: 90.0,
            accuracy_m: 3.0,
        };
        provider.set_mock_mode(true);
        let fix = provider.update_location(tokyo);
        assert!(fix.mock);
        assert_eq!(provider.current_gps().latitude, 35.6762);
        assert_eq!(received.lock().len(), 1);
        assert_eq!(received.lock()[0].longitude, 139.6503);

        assert!(provider.remove_location_updates(req_id));
        provider.update_location(initial);
        // Listener no longer notified after removal
        assert_eq!(received.lock().len(), 1);
        assert_eq!(provider.location_history(10).len(), 3);
    }

    #[test]
    fn fcm_stub_deterministic_tokens_topic_fanout_and_delivery_queue() {
        let fcm_a = FcmStub::new(InstanceId::from("zyd-fcm-a"));
        let fcm_a2 = FcmStub::new(InstanceId::from("zyd-fcm-a"));
        let fcm_b = FcmStub::new(InstanceId::from("zyd-fcm-b"));

        let tok_a = fcm_a.get_token("com.example.chat");
        let tok_a_repeat = fcm_a2.get_token("com.example.chat");
        let tok_a_other_pkg = fcm_a.get_token("com.example.news");
        let tok_b = fcm_b.get_token("com.example.chat");

        assert!(tok_a.contains(":APA91b"));
        assert_eq!(tok_a, tok_a_repeat);
        assert_ne!(tok_a, tok_a_other_pkg);
        assert_ne!(tok_a, tok_b);

        // Token rotation produces a new deterministic token
        let rotated = fcm_a.delete_token("com.example.chat");
        assert_ne!(rotated, tok_a);
        assert_eq!(fcm_a.get_token("com.example.chat"), rotated);

        // Topic fanout and delivery queue drain vs retained inbox
        fcm_a.subscribe_to_topic("com.example.chat", "alerts");
        fcm_a.subscribe_to_topic("com.example.news", "alerts");
        let mut data = BTreeMap::new();
        data.insert("kind".into(), "breaking".into());
        let ids = fcm_a.send_to_topic("alerts", Some("Alert".into()), Some("Hello".into()), data);
        assert_eq!(ids.len(), 2);

        let delivered = fcm_a.poll_delivery_queue("com.example.chat");
        assert_eq!(delivered.len(), 1);
        assert_eq!(delivered[0].title.as_deref(), Some("Alert"));
        assert!(fcm_a.poll_delivery_queue("com.example.chat").is_empty());
        assert_eq!(fcm_a.inbox("com.example.chat").len(), 1);
    }

    #[test]
    fn account_manager_and_google_sign_in_are_isolated_per_instance() {
        let gms_a = GmsServices::new(InstanceId::from("zyd-acct-a"), GpsPoint::default());
        let gms_b = GmsServices::new(InstanceId::from("zyd-acct-b"), GpsPoint::default());

        gms_a
            .accounts
            .add_account("qa-a@example.com", GOOGLE_ACCOUNT_TYPE)
            .expect("add account a");
        gms_b
            .accounts
            .add_account("qa-b@example.com", GOOGLE_ACCOUNT_TYPE)
            .expect("add account b");

        assert_eq!(gms_a.accounts.get_accounts_by_type(GOOGLE_ACCOUNT_TYPE).len(), 1);
        assert_eq!(
            gms_a.accounts.get_accounts()[0].name,
            "qa-a@example.com"
        );
        assert_eq!(
            gms_b.accounts.get_accounts()[0].name,
            "qa-b@example.com"
        );

        let tok1 = gms_a
            .accounts
            .get_or_issue_auth_token("qa-a@example.com", GOOGLE_ACCOUNT_TYPE, "oauth2:email")
            .expect("issue token");
        assert!(tok1.starts_with("ya29.zydra_"));
        assert_eq!(
            gms_a.accounts.peek_auth_token("qa-a@example.com", GOOGLE_ACCOUNT_TYPE, "oauth2:email"),
            Some(tok1.clone())
        );
        gms_a.accounts.invalidate_auth_token(GOOGLE_ACCOUNT_TYPE, &tok1);
        assert!(gms_a
            .accounts
            .peek_auth_token("qa-a@example.com", GOOGLE_ACCOUNT_TYPE, "oauth2:email")
            .is_none());

        // GoogleSignIn flow isolated to instance A
        gms_a
            .google_sign_in
            .configure_mock_account("qa-a@example.com", "Alice Tester");
        let opts = GoogleSignInOptions {
            request_email: true,
            request_id_token_client_id: Some("12345.apps.googleusercontent.com".into()),
            request_server_auth_code: true,
            scopes: vec!["https://www.googleapis.com/auth/drive.readonly".into()],
        };
        assert!(gms_a.google_sign_in.silent_sign_in(&opts).is_none());
        let signed_in = gms_a.google_sign_in.sign_in(&opts).expect("sign in");
        assert_eq!(signed_in.email, "qa-a@example.com");
        assert!(signed_in.id_token.as_deref().unwrap().split('.').count() == 3);
        assert!(signed_in.server_auth_code.is_some());
        assert!(gms_b.google_sign_in.last_signed_in_account().is_none());

        gms_a.google_sign_in.sign_out();
        assert!(gms_a.google_sign_in.last_signed_in_account().is_none());
    }

    #[test]
    fn play_integrity_stub_echoes_nonce_and_configurable_verdicts() {
        let integrity = PlayIntegrityStub::new(InstanceId::from("zyd-int-1"));
        let resp = integrity
            .request_integrity_token(IntegrityTokenRequest {
                package_name: "com.example.banking".into(),
                nonce: "nonce_abc_1234567890".into(),
                cloud_project_number: Some(987_654_321),
            })
            .expect("integrity token");

        assert_eq!(resp.payload.request_details.nonce, "nonce_abc_1234567890");
        assert_eq!(
            resp.payload.device_integrity.device_recognition_verdict,
            vec![
                DeviceRecognitionVerdict::MeetsBasicIntegrity,
                DeviceRecognitionVerdict::MeetsDeviceIntegrity,
            ]
        );

        // Decode embedded JWS payload and confirm round-trip fidelity
        let decoded = PlayIntegrityStub::decode_mock_token_payload(&resp.token)
            .expect("decode mock integrity token");
        assert_eq!(decoded, resp.payload);

        // Reconfigure to strong integrity only
        integrity.set_config(IntegrityVerdictConfig {
            device_verdicts: vec![
                DeviceRecognitionVerdict::MeetsBasicIntegrity,
                DeviceRecognitionVerdict::MeetsDeviceIntegrity,
                DeviceRecognitionVerdict::MeetsStrongIntegrity,
            ],
            app_verdict: AppRecognitionVerdict::PlayRecognized,
            licensing_verdict: AccountLicensingVerdict::Licensed,
            version_code: 42,
        });
        let strong = integrity
            .request_integrity_token(IntegrityTokenRequest {
                package_name: "com.example.banking".into(),
                nonce: "strong_nonce_999".into(),
                cloud_project_number: None,
            })
            .expect("strong token");
        assert_eq!(strong.payload.request_details.nonce, "strong_nonce_999");
        assert!(strong
            .payload
            .device_integrity
            .device_recognition_verdict
            .contains(&DeviceRecognitionVerdict::MeetsStrongIntegrity));
        assert_eq!(strong.payload.app_integrity.version_code, "42");
    }
}
