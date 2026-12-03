//! `WebViewConfig` and Android 14 Chrome Mobile User-Agent formatting.

use zydra_types::{DeviceIdentity, InstanceId, NetworkProfile, ProxyKind};

/// Default Chromium version reported in Zydra's Android 14 WebView User-Agent string.
pub const DEFAULT_ANDROID_14_CHROME_VERSION: &str = "128.0.6613.127";

/// Build a canonical Android 14 WebView User-Agent string (`...; wv)` + `Version/4.0 Chrome/... Mobile`).
pub fn android14_webview_user_agent(identity: &DeviceIdentity) -> String {
    format!(
        "Mozilla/5.0 (Linux; Android {}; {} Build/{}; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/{} Mobile Safari/537.36",
        identity.release,
        identity.model,
        identity.build_id,
        DEFAULT_ANDROID_14_CHROME_VERSION
    )
}

/// Build a canonical Android 14 Chrome Mobile User-Agent string (non-`wv`).
pub fn android14_chrome_user_agent(identity: &DeviceIdentity) -> String {
    format!(
        "Mozilla/5.0 (Linux; Android {}; {} Build/{}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{} Mobile Safari/537.36",
        identity.release,
        identity.model,
        identity.build_id,
        DEFAULT_ANDROID_14_CHROME_VERSION
    )
}

/// Deterministically derive a RFC-4122-formatted UUID string from an [`InstanceId`]
/// so macOS `WKWebsiteDataStore::dataStoreForIdentifier:` jails cookies, IndexedDB,
/// and localStorage per virtual Android instance.
pub fn derive_data_store_uuid(instance_id: &InstanceId) -> String {
    let mut s1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut s2: u64 = 0x9e37_79b9_7f4a_7c15;
    for (idx, &b) in instance_id.as_str().as_bytes().iter().enumerate() {
        s1 ^= u64::from(b);
        s1 = s1.wrapping_mul(0x0000_0100_0000_01b3);
        s2 ^= u64::from(b).wrapping_add((idx as u64).wrapping_mul(31));
        s2 = s2.rotate_left(13).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    }
    // SplitMix64 finalizer
    let mix = |mut z: u64| -> u64 {
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let hi = mix(s1);
    let lo = mix(s2);
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&hi.to_be_bytes());
    bytes[8..].copy_from_slice(&lo.to_be_bytes());
    // Set UUID v5 version nibble and RFC 4122 variant bits.
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn format_proxy_url(network: &NetworkProfile) -> Option<String> {
    let scheme = match network.proxy_kind {
        ProxyKind::None => return None,
        ProxyKind::Http => "http",
        ProxyKind::Https => "https",
        ProxyKind::Socks5 => "socks5",
    };
    let host = network.proxy_host.as_deref()?;
    let port = network.proxy_port.unwrap_or(8080);
    if let (Some(u), Some(p)) = (&network.proxy_username, &network.proxy_password) {
        Some(format!("{scheme}://{u}:{p}@{host}:{port}"))
    } else {
        Some(format!("{scheme}://{host}:{port}"))
    }
}

/// Configuration for an Android `WebView` session jailed to a Zydra instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewConfig {
    pub instance_id: InstanceId,
    /// Deterministic UUID string isolating macOS `WKWebsiteDataStore` storage per instance.
    pub data_store_id: String,
    /// Spoofed Android 14 Chrome Mobile / WebView User-Agent string.
    pub user_agent: String,
    pub javascript_enabled: bool,
    pub dom_storage_enabled: bool,
    /// Optional proxy URL (e.g. `http://127.0.0.1:8888` or `socks5://...`).
    pub proxy_url: Option<String>,
    /// Allow untrusted/MITM certificates when inspecting HTTPS traffic.
    pub ssl_pinning_bypass: bool,
    pub viewport_width: u32,
    pub viewport_height: u32,
}

impl WebViewConfig {
    /// Create a default Android 14 jailed [`WebViewConfig`] for an [`InstanceId`].
    pub fn new(instance_id: InstanceId) -> Self {
        let identity = DeviceIdentity::default();
        let data_store_id = derive_data_store_uuid(&instance_id);
        Self {
            instance_id,
            data_store_id,
            user_agent: android14_webview_user_agent(&identity),
            javascript_enabled: true,
            dom_storage_enabled: true,
            proxy_url: None,
            ssl_pinning_bypass: false,
            viewport_width: identity.screen_width,
            viewport_height: identity.screen_height,
        }
    }

    /// Build a [`WebViewConfig`] synchronized with an instance's [`DeviceIdentity`] and [`NetworkProfile`].
    pub fn for_instance(
        instance_id: InstanceId,
        identity: &DeviceIdentity,
        network: &NetworkProfile,
    ) -> Self {
        let data_store_id = derive_data_store_uuid(&instance_id);
        Self {
            instance_id,
            data_store_id,
            user_agent: android14_webview_user_agent(identity),
            javascript_enabled: true,
            dom_storage_enabled: true,
            proxy_url: format_proxy_url(network),
            ssl_pinning_bypass: network.ssl_pinning_bypass || network.mitm_enabled,
            viewport_width: identity.screen_width,
            viewport_height: identity.screen_height,
        }
    }
}
