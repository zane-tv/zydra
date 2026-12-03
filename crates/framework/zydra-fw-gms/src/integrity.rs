//! Clean-room Google Play Integrity API stub with configurable verdicts and nonce echo.

use crate::encoding::{base64url_decode, base64url_encode, derive_deterministic_bytes};
use chrono::Utc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use zydra_types::{InstanceId, ZydraError, ZydraResult};

/// Canonical Play Integrity `deviceRecognitionVerdict` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeviceRecognitionVerdict {
    #[serde(rename = "MEETS_BASIC_INTEGRITY")]
    MeetsBasicIntegrity,
    #[serde(rename = "MEETS_DEVICE_INTEGRITY")]
    MeetsDeviceIntegrity,
    #[serde(rename = "MEETS_STRONG_INTEGRITY")]
    MeetsStrongIntegrity,
    #[serde(rename = "MEETS_VIRTUAL_INTEGRITY")]
    MeetsVirtualIntegrity,
}

impl DeviceRecognitionVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MeetsBasicIntegrity => "MEETS_BASIC_INTEGRITY",
            Self::MeetsDeviceIntegrity => "MEETS_DEVICE_INTEGRITY",
            Self::MeetsStrongIntegrity => "MEETS_STRONG_INTEGRITY",
            Self::MeetsVirtualIntegrity => "MEETS_VIRTUAL_INTEGRITY",
        }
    }
}

/// Canonical Play Integrity `appRecognitionVerdict` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppRecognitionVerdict {
    #[serde(rename = "PLAY_RECOGNIZED")]
    PlayRecognized,
    #[serde(rename = "UNRECOGNIZED_VERSION")]
    UnrecognizedVersion,
    #[serde(rename = "UNEVALUATED")]
    Unevaluated,
}

/// Canonical Play Integrity `appLicensingVerdict` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountLicensingVerdict {
    #[serde(rename = "LICENSED")]
    Licensed,
    #[serde(rename = "UNLICENSED")]
    Unlicensed,
    #[serde(rename = "UNEVALUATED")]
    Unevaluated,
}

/// Configurable verdict profile emitted by [`PlayIntegrityStub`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityVerdictConfig {
    pub device_verdicts: Vec<DeviceRecognitionVerdict>,
    pub app_verdict: AppRecognitionVerdict,
    pub licensing_verdict: AccountLicensingVerdict,
    pub version_code: i64,
}

impl Default for IntegrityVerdictConfig {
    fn default() -> Self {
        Self {
            device_verdicts: vec![
                DeviceRecognitionVerdict::MeetsBasicIntegrity,
                DeviceRecognitionVerdict::MeetsDeviceIntegrity,
            ],
            app_verdict: AppRecognitionVerdict::PlayRecognized,
            licensing_verdict: AccountLicensingVerdict::Licensed,
            version_code: 1,
        }
    }
}

/// Request mirrors `IntegrityTokenRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityTokenRequest {
    pub package_name: String,
    pub nonce: String,
    pub cloud_project_number: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityRequestDetails {
    pub request_package_name: String,
    pub timestamp_millis: String,
    pub nonce: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppIntegrityDetails {
    pub app_recognition_verdict: AppRecognitionVerdict,
    pub package_name: String,
    pub certificate_sha256_digest: Vec<String>,
    pub version_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceIntegrityDetails {
    pub device_recognition_verdict: Vec<DeviceRecognitionVerdict>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountIntegrityDetails {
    pub app_licensing_verdict: AccountLicensingVerdict,
}

/// Decoded Play Integrity attestation payload matching Google's official JSON schema.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityPayload {
    pub request_details: IntegrityRequestDetails,
    pub app_integrity: AppIntegrityDetails,
    pub device_integrity: DeviceIntegrityDetails,
    pub account_details: AccountIntegrityDetails,
}

/// Result returned by [`PlayIntegrityStub::request_integrity_token`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityTokenResponse {
    pub token: String,
    pub payload: IntegrityPayload,
}

/// Clean-room Play Integrity API stub with configurable verdicts and exact nonce echo.
pub struct PlayIntegrityStub {
    instance_id: InstanceId,
    config: RwLock<IntegrityVerdictConfig>,
}

impl PlayIntegrityStub {
    pub fn new(instance_id: InstanceId) -> Self {
        Self::with_config(instance_id, IntegrityVerdictConfig::default())
    }

    pub fn with_config(instance_id: InstanceId, config: IntegrityVerdictConfig) -> Self {
        Self {
            instance_id,
            config: RwLock::new(config),
        }
    }

    pub fn config(&self) -> IntegrityVerdictConfig {
        self.config.read().clone()
    }

    pub fn set_config(&self, config: IntegrityVerdictConfig) {
        *self.config.write() = config;
    }

    /// Issue a mock Play Integrity token whose payload echoes `request.nonce` and the
    /// configured device/app/account integrity verdicts.
    pub fn request_integrity_token(
        &self,
        request: IntegrityTokenRequest,
    ) -> ZydraResult<IntegrityTokenResponse> {
        if request.package_name.trim().is_empty() {
            return Err(ZydraError::Usage(
                "Play Integrity request requires a non-empty package_name".into(),
            ));
        }
        if request.nonce.trim().is_empty() {
            return Err(ZydraError::Usage(
                "Play Integrity request requires a non-empty nonce".into(),
            ));
        }

        let cfg = self.config.read().clone();
        let cert_digest = base64url_encode(&derive_deterministic_bytes(
            &[b"zydra-apk-cert", request.package_name.as_bytes()],
            32,
        ));

        let payload = IntegrityPayload {
            request_details: IntegrityRequestDetails {
                request_package_name: request.package_name.clone(),
                timestamp_millis: Utc::now().timestamp_millis().to_string(),
                nonce: request.nonce.clone(),
            },
            app_integrity: AppIntegrityDetails {
                app_recognition_verdict: cfg.app_verdict,
                package_name: request.package_name,
                certificate_sha256_digest: vec![cert_digest],
                version_code: cfg.version_code.to_string(),
            },
            device_integrity: DeviceIntegrityDetails {
                device_recognition_verdict: cfg.device_verdicts,
            },
            account_details: AccountIntegrityDetails {
                app_licensing_verdict: cfg.licensing_verdict,
            },
        };

        let header_b64 = base64url_encode(br#"{"alg":"ES256","typ":"JWT","kid":"zydra-play-integrity"}"#);
        let payload_json = serde_json::to_vec(&payload)
            .map_err(|e| ZydraError::Internal(format!("serialize integrity payload: {e}")))?;
        let payload_b64 = base64url_encode(&payload_json);
        let sig_bytes = derive_deterministic_bytes(
            &[
                b"zydra-integrity-sig",
                self.instance_id.as_str().as_bytes(),
                header_b64.as_bytes(),
                payload_b64.as_bytes(),
            ],
            48,
        );
        let sig_b64 = base64url_encode(&sig_bytes);
        let token = format!("{header_b64}.{payload_b64}.{sig_b64}");

        Ok(IntegrityTokenResponse { token, payload })
    }

    /// Decode and parse the JSON [`IntegrityPayload`] embedded inside a mock token.
    pub fn decode_mock_token_payload(token: &str) -> ZydraResult<IntegrityPayload> {
        let mut parts = token.split('.');
        let _header = parts
            .next()
            .ok_or_else(|| ZydraError::Format("integrity token missing header".into()))?;
        let payload_b64 = parts
            .next()
            .ok_or_else(|| ZydraError::Format("integrity token missing payload".into()))?;
        let _sig = parts
            .next()
            .ok_or_else(|| ZydraError::Format("integrity token missing signature".into()))?;
        if parts.next().is_some() {
            return Err(ZydraError::Format("integrity token has extra segments".into()));
        }
        let raw = base64url_decode(payload_b64)?;
        serde_json::from_slice(&raw)
            .map_err(|e| ZydraError::Format(format!("invalid integrity payload JSON: {e}")))
    }
}
