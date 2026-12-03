//! Preset library of realistic ARM64 Android 14 (API 34) virtual device identities.

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zydra_types::{DeviceIdentity, ANDROID_14_API_LEVEL, ANDROID_14_RELEASE};

/// Built-in realistic ARM64 Android 14 hardware presets for Zydra instances.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevicePreset {
    Pixel8,
    Pixel8Pro,
    SamsungGalaxyS24,
    OnePlus12,
    Xiaomi14,
    GenericTablet,
}

impl DevicePreset {
    /// All supported built-in ARM64 Android 14 device presets.
    pub const ALL: &'static [DevicePreset] = &[
        Self::Pixel8,
        Self::Pixel8Pro,
        Self::SamsungGalaxyS24,
        Self::OnePlus12,
        Self::Xiaomi14,
        Self::GenericTablet,
    ];

    /// Return all available presets.
    pub fn all() -> &'static [DevicePreset] {
        Self::ALL
    }

    /// Human-readable display label matching Zydra UI/CLI preset names.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Pixel8 => "Pixel 8",
            Self::Pixel8Pro => "Pixel 8 Pro",
            Self::SamsungGalaxyS24 => "Samsung Galaxy S24",
            Self::OnePlus12 => "OnePlus 12",
            Self::Xiaomi14 => "Xiaomi 14",
            Self::GenericTablet => "Generic Tablet 1200x1920",
        }
    }

    /// Canonical CLI/API slug for this preset.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Pixel8 => "pixel-8",
            Self::Pixel8Pro => "pixel-8-pro",
            Self::SamsungGalaxyS24 => "samsung-galaxy-s24",
            Self::OnePlus12 => "oneplus-12",
            Self::Xiaomi14 => "xiaomi-14",
            Self::GenericTablet => "generic-tablet",
        }
    }

    /// Case-insensitive lookup by display name, slug, or common alias.
    pub fn from_name(name: &str) -> Option<Self> {
        let norm: String = name
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();

        match norm.as_str() {
            "pixel8" | "shiba" => Some(Self::Pixel8),
            "pixel8pro" | "husky" => Some(Self::Pixel8Pro),
            "samsunggalaxys24" | "galaxys24" | "s24" | "sms921b" => Some(Self::SamsungGalaxyS24),
            "oneplus12" | "op12" | "cph2581" => Some(Self::OnePlus12),
            "xiaomi14" | "mi14" | "houji" => Some(Self::Xiaomi14),
            "generictablet" | "generictablet1200x1920" | "tablet" | "tablet1200x1920" => {
                Some(Self::GenericTablet)
            }
            _ => None,
        }
    }

    /// Generate a fresh [`DeviceIdentity`] for this preset with unique randomized `android_id`
    /// and hardware `serial`, valid Android 14 fingerprint, and `arm64-v8a` ABI.
    pub fn build_identity(self) -> DeviceIdentity {
        let android_id = random_hex_16();
        let serial_suffix = random_hex_16()[..8].to_ascii_uppercase();

        match self {
            Self::Pixel8 => DeviceIdentity {
                model: "Pixel 8".to_string(),
                manufacturer: "Google".to_string(),
                brand: "google".to_string(),
                device: "shiba".to_string(),
                product: "shiba".to_string(),
                fingerprint: "google/shiba/shiba:14/AP2A.240905.003/12231197:user/release-keys"
                    .to_string(),
                android_id,
                serial: format!("ZYDP8{serial_suffix}"),
                build_id: "AP2A.240905.003".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1080,
                screen_height: 2400,
                density_dpi: 420,
            },
            Self::Pixel8Pro => DeviceIdentity {
                model: "Pixel 8 Pro".to_string(),
                manufacturer: "Google".to_string(),
                brand: "google".to_string(),
                device: "husky".to_string(),
                product: "husky".to_string(),
                fingerprint: "google/husky/husky:14/AP2A.240905.003/12231197:user/release-keys"
                    .to_string(),
                android_id,
                serial: format!("ZYDP8P{serial_suffix}"),
                build_id: "AP2A.240905.003".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1344,
                screen_height: 2992,
                density_dpi: 489,
            },
            Self::SamsungGalaxyS24 => DeviceIdentity {
                model: "SM-S921B".to_string(),
                manufacturer: "samsung".to_string(),
                brand: "samsung".to_string(),
                device: "e1s".to_string(),
                product: "e1sxxx".to_string(),
                fingerprint:
                    "samsung/e1sxxx/e1s:14/UP1A.231005.007/S921BXXS3AXH7:user/release-keys"
                        .to_string(),
                android_id,
                serial: format!("R5CW{serial_suffix}"),
                build_id: "UP1A.231005.007".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1080,
                screen_height: 2340,
                density_dpi: 450,
            },
            Self::OnePlus12 => DeviceIdentity {
                model: "CPH2581".to_string(),
                manufacturer: "OnePlus".to_string(),
                brand: "OnePlus".to_string(),
                device: "OP5929L1".to_string(),
                product: "CPH2581EEA".to_string(),
                fingerprint:
                    "OnePlus/CPH2581EEA/OP5929L1:14/UKQ1.230924.001/T.19f0524-1:user/release-keys"
                        .to_string(),
                android_id,
                serial: format!("ZYDOP12{serial_suffix}"),
                build_id: "UKQ1.230924.001".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1440,
                screen_height: 3168,
                density_dpi: 510,
            },
            Self::Xiaomi14 => DeviceIdentity {
                model: "23127PN0CG".to_string(),
                manufacturer: "Xiaomi".to_string(),
                brand: "Xiaomi".to_string(),
                device: "houji".to_string(),
                product: "houji_global".to_string(),
                fingerprint:
                    "Xiaomi/houji_global/houji:14/UKQ1.230804.001/V816.0.10.0.UNCMIXM:user/release-keys"
                        .to_string(),
                android_id,
                serial: format!("ZYDXM14{serial_suffix}"),
                build_id: "UKQ1.230804.001".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1200,
                screen_height: 2670,
                density_dpi: 460,
            },
            Self::GenericTablet => DeviceIdentity {
                model: "Generic Tablet 1200x1920".to_string(),
                manufacturer: "Zydra".to_string(),
                brand: "generic".to_string(),
                device: "zydra_tab".to_string(),
                product: "zydra_tab_arm64".to_string(),
                fingerprint:
                    "generic/zydra_tab_arm64/zydra_tab:14/AP2A.240905.003/12231197:user/release-keys"
                        .to_string(),
                android_id,
                serial: format!("ZYDTAB{serial_suffix}"),
                build_id: "AP2A.240905.003".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1200,
                screen_height: 1920,
                density_dpi: 240,
            },
        }
    }
}

fn random_hex_16() -> String {
    Uuid::new_v4().simple().to_string()[..16].to_string()
}
