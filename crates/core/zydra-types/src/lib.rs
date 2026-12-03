//! Frozen domain types, budgets, profiles, UI trees, and structured error codes for Zydra.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use thiserror::Error;
use uuid::Uuid;

/// Target Android API level for Zydra's clean-room framework (Android 14).
pub const ANDROID_14_API_LEVEL: u32 = 34;
pub const ANDROID_14_RELEASE: &str = "14";

/// Hard architectural targets used for RAM budget guards and diagnostics.
pub const DEFAULT_INSTANCE_MAX_RAM_MB: u32 = 384;
pub const DEFAULT_INSTANCE_GC_HEAP_MB: u32 = 192;
pub const TARGET_MAX_RAM_PER_SIMPLE_INSTANCE_MB: u32 = 500;
pub const TARGET_MAX_COLD_BOOT_MS: u64 = 2_000;

/// Unique identifier for a virtual Android device instance.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct InstanceId(pub String);

impl InstanceId {
    pub fn new() -> Self {
        let raw = Uuid::new_v4().simple().to_string();
        Self(format!("zyd-{}", &raw[..12]))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for InstanceId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for InstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for InstanceId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for InstanceId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceStatus {
    Stopped,
    Starting,
    Running,
    Headless,
    Paused,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum LaunchMode {
    /// Boot directly into a single Android package/activity (< 2s cold boot).
    DirectApk {
        package: String,
        activity: Option<String>,
    },
    /// Boot Zydra's ultra-light built-in mini-launcher listing installed packages.
    MiniLauncher,
    /// Boot without attaching a visible GPU surface (lazy render on screencap/stream).
    Headless { package: Option<String> },
}

impl Default for LaunchMode {
    fn default() -> Self {
        Self::MiniLauncher
    }
}

/// Virtualized Android `android.os.Build` & system properties per instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceIdentity {
    pub model: String,
    pub manufacturer: String,
    pub brand: String,
    pub device: String,
    pub product: String,
    pub fingerprint: String,
    pub android_id: String,
    pub serial: String,
    pub build_id: String,
    pub sdk_int: u32,
    pub release: String,
    pub abi: String,
    pub locale: String,
    pub timezone: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub density_dpi: u32,
}

impl Default for DeviceIdentity {
    fn default() -> Self {
        let rand_hex = &Uuid::new_v4().simple().to_string()[..16];
        Self {
            model: "Pixel 8".to_string(),
            manufacturer: "Google".to_string(),
            brand: "google".to_string(),
            device: "shiba".to_string(),
            product: "shiba".to_string(),
            fingerprint: "google/shiba/shiba:14/AP2A.240905.003/12231197:user/release-keys"
                .to_string(),
            android_id: rand_hex.to_string(),
            serial: format!("ZYDRA{}", &rand_hex[..8].to_uppercase()),
            build_id: "AP2A.240905.003".to_string(),
            sdk_int: ANDROID_14_API_LEVEL,
            release: ANDROID_14_RELEASE.to_string(),
            abi: "arm64-v8a".to_string(),
            locale: "en-US".to_string(),
            timezone: "UTC".to_string(),
            screen_width: 1080,
            screen_height: 2400,
            density_dpi: 420,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyKind {
    None,
    Http,
    Https,
    Socks5,
}

impl Default for ProxyKind {
    fn default() -> Self {
        Self::None
    }
}

/// Per-instance network virtualization & MITM inspection profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkProfile {
    pub proxy_kind: ProxyKind,
    pub proxy_host: Option<String>,
    pub proxy_port: Option<u16>,
    pub proxy_username: Option<String>,
    pub proxy_password: Option<String>,
    pub mitm_enabled: bool,
    pub ssl_pinning_bypass: bool,
    pub offline: bool,
    pub latency_ms: u32,
    pub bandwidth_kbps: Option<u32>,
}

impl Default for NetworkProfile {
    fn default() -> Self {
        Self {
            proxy_kind: ProxyKind::None,
            proxy_host: None,
            proxy_port: None,
            proxy_username: None,
            proxy_password: None,
            mitm_enabled: false,
            ssl_pinning_bypass: false,
            offline: false,
            latency_ms: 0,
            bandwidth_kbps: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GpsPoint {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude_m: f64,
    pub speed_mps: f32,
    pub bearing_deg: f32,
    pub accuracy_m: f32,
}

impl Default for GpsPoint {
    fn default() -> Self {
        Self {
            latitude: 37.7749,
            longitude: -122.4194,
            altitude_m: 15.0,
            speed_mps: 0.0,
            bearing_deg: 0.0,
            accuracy_m: 5.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensorState {
    pub battery_level: u8,
    pub battery_charging: bool,
    pub battery_temp_c: f32,
    pub accelerometer: [f32; 3],
    pub gyroscope: [f32; 3],
    pub orientation_deg: u16,
}

impl Default for SensorState {
    fn default() -> Self {
        Self {
            battery_level: 85,
            battery_charging: true,
            battery_temp_c: 29.5,
            accelerometer: [0.0, 9.81, 0.0],
            gyroscope: [0.0, 0.0, 0.0],
            orientation_deg: 0,
        }
    }
}

/// Strict per-instance resource limits so 10-20 instances fit cleanly on 16 GB Macs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceLimits {
    pub max_ram_mb: u32,
    pub gc_heap_mb: u32,
    pub max_open_fds: u32,
    pub cpu_quota_pct: Option<u32>,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_ram_mb: DEFAULT_INSTANCE_MAX_RAM_MB,
            gc_heap_mb: DEFAULT_INSTANCE_GC_HEAP_MB,
            max_open_fds: 1024,
            cpu_quota_pct: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPackage {
    pub package_name: String,
    pub label: String,
    pub version_name: String,
    pub version_code: i64,
    pub main_activity: Option<String>,
    pub split_apks: Vec<String>,
    pub has_native_arm64: bool,
    pub install_dir: PathBuf,
    pub size_bytes: u64,
    pub installed_at: DateTime<Utc>,
}

/// Persisted virtual Android device profile stored under `~/.zydra/instances/<id>/profile.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstanceProfile {
    pub id: InstanceId,
    pub name: String,
    pub status: InstanceStatus,
    pub created_at: DateTime<Utc>,
    pub identity: DeviceIdentity,
    pub network: NetworkProfile,
    pub gps: GpsPoint,
    pub sensors: SensorState,
    pub limits: ResourceLimits,
    pub installed_packages: Vec<InstalledPackage>,
    pub privileged_mode: bool,
    pub adb_port: Option<u16>,
    pub jdwp_port: Option<u16>,
    pub rootfs_dir: PathBuf,
}

impl InstanceProfile {
    pub fn new(name: impl Into<String>, rootfs_dir: PathBuf) -> Self {
        Self {
            id: InstanceId::new(),
            name: name.into(),
            status: InstanceStatus::Stopped,
            created_at: Utc::now(),
            identity: DeviceIdentity::default(),
            network: NetworkProfile::default(),
            gps: GpsPoint::default(),
            sensors: SensorState::default(),
            limits: ResourceLimits::default(),
            installed_packages: Vec::new(),
            privileged_mode: false,
            adb_port: None,
            jdwp_port: None,
            rootfs_dir,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct InstanceMetrics {
    pub rss_mb: f64,
    pub gc_heap_mb: f64,
    pub cpu_pct: f32,
    pub boot_ms: u64,
    pub fps: f32,
    pub frame_count: u64,
    pub active_threads: u32,
    pub pid: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RamBudgetStatus {
    pub host_total_mb: u64,
    pub budget_mb: u64,
    pub used_mb: u64,
    pub available_mb: u64,
    pub running_instances: usize,
    pub max_recommended_instances: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    pub id: String,
    pub instance_id: InstanceId,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub size_bytes: u64,
    pub apfs_cow: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseInfo {
    pub lease_id: String,
    pub instance_id: InstanceId,
    pub holder: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub ephemeral: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HookKind {
    Trace,
    ReturnBool { value: bool },
    ReturnInt { value: i32 },
    ReturnNull,
    ReturnString { value: String },
    SslPinningBypass,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookSpec {
    pub id: String,
    pub class_name: String,
    pub method_name: String,
    pub descriptor: Option<String>,
    pub hook: HookKind,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum LogLevel {
    Verbose,
    Debug,
    Info,
    Warn,
    Error,
    Assert,
}

impl LogLevel {
    pub fn short_char(self) -> char {
        match self {
            Self::Verbose => 'V',
            Self::Debug => 'D',
            Self::Info => 'I',
            Self::Warn => 'W',
            Self::Error => 'E',
            Self::Assert => 'A',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp_ms: i64,
    pub level: LogLevel,
    pub tag: String,
    pub pid: u32,
    pub tid: u32,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpTrafficEntry {
    pub id: String,
    pub timestamp_ms: i64,
    pub method: String,
    pub url: String,
    pub status_code: u16,
    pub request_headers: BTreeMap<String, String>,
    pub response_headers: BTreeMap<String, String>,
    pub request_size: usize,
    pub response_size: usize,
    pub duration_ms: u64,
    pub tls_intercepted: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const fn from_argb(argb: u32) -> Self {
        Self {
            a: ((argb >> 24) & 0xff) as u8,
            r: ((argb >> 16) & 0xff) as u8,
            g: ((argb >> 8) & 0xff) as u8,
            b: (argb & 0xff) as u8,
        }
    }

    pub const fn to_argb(self) -> u32 {
        ((self.a as u32) << 24)
            | ((self.r as u32) << 16)
            | ((self.g as u32) << 8)
            | (self.b as u32)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

/// Accessibility / View hierarchy node compatible with `uiautomator dump`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiNode {
    pub index: usize,
    pub class_name: String,
    pub package: String,
    pub resource_id: String,
    pub text: String,
    pub content_desc: String,
    pub bounds: Rect,
    pub clickable: bool,
    pub enabled: bool,
    pub focused: bool,
    pub scrollable: bool,
    pub checked: bool,
    pub children: Vec<UiNode>,
}

impl UiNode {
    /// Render the hierarchy into standard Android `uiautomator` XML format.
    pub fn to_uiautomator_xml(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<hierarchy rotation=\"0\">\n");
        self.write_xml_into(&mut out, 1);
        out.push_str("</hierarchy>\n");
        out
    }

    fn write_xml_into(&self, out: &mut String, depth: usize) {
        for _ in 0..depth {
            out.push_str("  ");
        }
        let esc = |s: &str| {
            s.replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        out.push_str(&format!(
            "<node index=\"{}\" text=\"{}\" resource-id=\"{}\" class=\"{}\" package=\"{}\" content-desc=\"{}\" clickable=\"{}\" enabled=\"{}\" focused=\"{}\" scrollable=\"{}\" checked=\"{}\" bounds=\"[{},{}][{},{}]\"",
            self.index,
            esc(&self.text),
            esc(&self.resource_id),
            esc(&self.class_name),
            esc(&self.package),
            esc(&self.content_desc),
            self.clickable,
            self.enabled,
            self.focused,
            self.scrollable,
            self.checked,
            self.bounds.left,
            self.bounds.top,
            self.bounds.right,
            self.bounds.bottom,
        ));
        if self.children.is_empty() {
            out.push_str(" />\n");
        } else {
            out.push_str(">\n");
            for child in &self.children {
                child.write_xml_into(out, depth + 1);
            }
            for _ in 0..depth {
                out.push_str("  ");
            }
            out.push_str("</node>\n");
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    Tap {
        x: f32,
        y: f32,
    },
    Swipe {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        duration_ms: u32,
    },
    TouchDown {
        pointer_id: u32,
        x: f32,
        y: f32,
    },
    TouchMove {
        pointer_id: u32,
        x: f32,
        y: f32,
    },
    TouchUp {
        pointer_id: u32,
        x: f32,
        y: f32,
    },
    Key {
        keycode: i32,
        down: bool,
    },
    Text {
        text: String,
    },
    Back,
    Home,
    Recents,
    Rotate {
        degrees: u16,
    },
}

/// Unified Zydra error enum with deterministic JSON-RPC error codes & CLI exit codes.
#[derive(Debug, Error)]
pub enum ZydraError {
    #[error("invalid usage: {0}")]
    Usage(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("instance busy: {0}")]
    Busy(String),
    #[error("boot timeout after {0}ms")]
    BootTimeout(u64),
    #[error("resource budget exhausted: {0}")]
    ResourceExhausted(String),
    #[error("sandbox violation or error: {0}")]
    Sandbox(String),
    #[error("runtime execution error: {0}")]
    Runtime(String),
    #[error("apk/dex format error: {0}")]
    Format(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("internal error: {0}")]
    Internal(String),
}

impl ZydraError {
    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Usage(_) => "usage",
            Self::NotFound(_) => "not_found",
            Self::Busy(_) => "busy",
            Self::BootTimeout(_) => "boot_timeout",
            Self::ResourceExhausted(_) => "resource_exhausted",
            Self::Sandbox(_) => "sandbox",
            Self::Runtime(_) => "runtime",
            Self::Format(_) => "format",
            Self::Network(_) => "network",
            Self::Protocol(_) => "protocol",
            Self::Io(_) => "io",
            Self::Internal(_) => "internal",
        }
    }

    pub fn jsonrpc_code(&self) -> i32 {
        match self {
            Self::Usage(_) => -32602,
            Self::Protocol(_) => -32600,
            Self::NotFound(_) => -32003,
            Self::Busy(_) => -32004,
            Self::BootTimeout(_) => -32005,
            Self::Sandbox(_) => -32006,
            Self::Runtime(_) => -32007,
            Self::Format(_) => -32008,
            Self::ResourceExhausted(_) => -32009,
            Self::Network(_) => -32010,
            Self::Io(_) | Self::Internal(_) => -32001,
        }
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) | Self::Protocol(_) => 2,
            Self::NotFound(_) => 3,
            Self::Busy(_) => 4,
            Self::BootTimeout(_) => 5,
            Self::Sandbox(_) => 6,
            Self::Runtime(_) => 7,
            Self::Format(_) => 8,
            Self::ResourceExhausted(_) => 9,
            Self::Network(_) => 10,
            Self::Io(_) | Self::Internal(_) => 1,
        }
    }
}

pub type ZydraResult<T> = Result<T, ZydraError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uiautomator_xml_escapes_and_formats_bounds() {
        let root = UiNode {
            index: 0,
            class_name: "android.widget.FrameLayout".into(),
            package: "com.example.app".into(),
            resource_id: "com.example.app:id/root".into(),
            text: String::new(),
            content_desc: String::new(),
            bounds: Rect::new(0, 0, 1080, 2400),
            clickable: false,
            enabled: true,
            focused: false,
            scrollable: false,
            checked: false,
            children: vec![UiNode {
                index: 0,
                class_name: "android.widget.Button".into(),
                package: "com.example.app".into(),
                resource_id: "com.example.app:id/login".into(),
                text: "Sign in & Go <now>".into(),
                content_desc: "Login button".into(),
                bounds: Rect::new(100, 500, 980, 620),
                clickable: true,
                enabled: true,
                focused: false,
                scrollable: false,
                checked: false,
                children: vec![],
            }],
        };
        let xml = root.to_uiautomator_xml();
        assert!(xml.contains("bounds=\"[100,500][980,620]\""));
        assert!(xml.contains("Sign in &amp; Go &lt;now&gt;"));
    }

    #[test]
    fn color_argb_roundtrip() {
        let c = ColorRgba::from_argb(0xFF_0A_0A_0A);
        assert_eq!(c, ColorRgba::rgba(0x0A, 0x0A, 0x0A, 0xFF));
        assert_eq!(c.to_argb(), 0xFF_0A_0A_0A);
    }
}
