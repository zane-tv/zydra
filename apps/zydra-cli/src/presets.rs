//! Built-in realistic ARM64 Android 14 (API 34) device identity presets for the CLI.

use zydra_types::{DeviceIdentity, ZydraError, ZydraResult, ANDROID_14_API_LEVEL, ANDROID_14_RELEASE};

/// Canonical CLI preset names matching `zydra-device::DevicePreset`.
pub const AVAILABLE_PRESETS: &[&str] = &[
    "pixel-8",
    "pixel-8-pro",
    "samsung-galaxy-s24",
    "oneplus-12",
    "xiaomi-14",
    "generic-tablet",
];

/// Resolve a device preset name (case-insensitive, supports display names, slugs, and aliases)
/// into a freshly randomized Android 14 [`DeviceIdentity`].
pub fn identity_from_preset(name: &str) -> ZydraResult<DeviceIdentity> {
    let norm: String = name
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();

    // `DeviceIdentity::default()` generates a fresh 16-hex-char `android_id`.
    let base = DeviceIdentity::default();
    let android_id = base.android_id;
    let suffix = android_id[..8.min(android_id.len())].to_ascii_uppercase();

    let identity = match norm.as_str() {
        "pixel8" | "shiba" => DeviceIdentity {
            model: "Pixel 8".to_string(),
            manufacturer: "Google".to_string(),
            brand: "google".to_string(),
            device: "shiba".to_string(),
            product: "shiba".to_string(),
            fingerprint: "google/shiba/shiba:14/AP2A.240905.003/12231197:user/release-keys"
                .to_string(),
            android_id,
            serial: format!("ZYDP8{suffix}"),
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
        "pixel8pro" | "husky" => DeviceIdentity {
            model: "Pixel 8 Pro".to_string(),
            manufacturer: "Google".to_string(),
            brand: "google".to_string(),
            device: "husky".to_string(),
            product: "husky".to_string(),
            fingerprint: "google/husky/husky:14/AP2A.240905.003/12231197:user/release-keys"
                .to_string(),
            android_id,
            serial: format!("ZYDP8P{suffix}"),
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
        "samsunggalaxys24" | "galaxys24" | "s24" | "sms921b" => DeviceIdentity {
            model: "SM-S921B".to_string(),
            manufacturer: "samsung".to_string(),
            brand: "samsung".to_string(),
            device: "e1s".to_string(),
            product: "e1sxxx".to_string(),
            fingerprint:
                "samsung/e1sxxx/e1s:14/UP1A.231005.007/S921BXXS3AXH7:user/release-keys".to_string(),
            android_id,
            serial: format!("R5CW{suffix}"),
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
        "oneplus12" | "op12" | "cph2581" => DeviceIdentity {
            model: "CPH2581".to_string(),
            manufacturer: "OnePlus".to_string(),
            brand: "OnePlus".to_string(),
            device: "OP5929L1".to_string(),
            product: "CPH2581EEA".to_string(),
            fingerprint:
                "OnePlus/CPH2581EEA/OP5929L1:14/UKQ1.230924.001/T.19f0524-1:user/release-keys"
                    .to_string(),
            android_id,
            serial: format!("ZYDOP12{suffix}"),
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
        "xiaomi14" | "mi14" | "houji" => DeviceIdentity {
            model: "23127PN0CG".to_string(),
            manufacturer: "Xiaomi".to_string(),
            brand: "Xiaomi".to_string(),
            device: "houji".to_string(),
            product: "houji_global".to_string(),
            fingerprint:
                "Xiaomi/houji_global/houji:14/UKQ1.230804.001/V816.0.10.0.UNCMIXM:user/release-keys"
                    .to_string(),
            android_id,
            serial: format!("ZYDXM14{suffix}"),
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
        "generictablet" | "generictablet1200x1920" | "tablet" | "tablet1200x1920" => {
            DeviceIdentity {
                model: "Generic Tablet 1200x1920".to_string(),
                manufacturer: "Zydra".to_string(),
                brand: "generic".to_string(),
                device: "zydra_tab".to_string(),
                product: "zydra_tab_arm64".to_string(),
                fingerprint:
                    "generic/zydra_tab_arm64/zydra_tab:14/AP2A.240905.003/12231197:user/release-keys"
                        .to_string(),
                android_id,
                serial: format!("ZYDTAB{suffix}"),
                build_id: "AP2A.240905.003".to_string(),
                sdk_int: ANDROID_14_API_LEVEL,
                release: ANDROID_14_RELEASE.to_string(),
                abi: "arm64-v8a".to_string(),
                locale: "en-US".to_string(),
                timezone: "UTC".to_string(),
                screen_width: 1200,
                screen_height: 1920,
                density_dpi: 240,
            }
        }
        _ => {
            return Err(ZydraError::Usage(format!(
                "unknown device preset '{}'; available presets: {}",
                name,
                AVAILABLE_PRESETS.join(", ")
            )));
        }
    };

    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_all_presets_with_unique_ids() {
        for slug in AVAILABLE_PRESETS {
            let a = identity_from_preset(slug).unwrap();
            let b = identity_from_preset(slug).unwrap();
            assert_eq!(a.sdk_int, 34);
            assert_eq!(a.abi, "arm64-v8a");
            assert_ne!(a.android_id, b.android_id);
        }
        assert!(identity_from_preset("Pixel 8 Pro").is_ok());
        assert!(identity_from_preset("s24").is_ok());
        assert!(identity_from_preset("unknown-phone").is_err());
    }
}
