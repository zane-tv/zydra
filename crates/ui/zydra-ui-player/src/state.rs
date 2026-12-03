//! State model, coordinate normalization, gesture classification, logcat filtering,
//! widget mutations, and `PlayerAction` callbacks for Zydra's Focus Player.

use gpui::{Image, ImageFormat};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zydra_theme::{Locale, ResolvedTheme, Strings};
use zydra_types::{
    DeviceIdentity, GpsPoint, HookKind, HookSpec, HttpTrafficEntry, InputEvent, InstanceId,
    InstanceMetrics, InstanceProfile, InstanceStatus, LogEntry, LogLevel, NetworkProfile,
    ProxyKind, SensorState, SnapshotInfo, UiNode,
};

/// Supported Android package extensions for dropping directly onto a running virtual device.
pub const SUPPORTED_APK_EXTENSIONS: &[&str] = &["apk", "apks", "xapk", "apkm"];

/// Returns `true` if `path` has a supported APK/bundle extension.
pub fn is_supported_apk_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| SUPPORTED_APK_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Right collapsible Inspector tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerWidgetTab {
    #[default]
    Network,
    GpsAndSensors,
    Identity,
    Snapshots,
    UiTree,
    Hooks,
}

impl PlayerWidgetTab {
    pub const ALL: [Self; 6] = [
        Self::Network,
        Self::GpsAndSensors,
        Self::Identity,
        Self::Snapshots,
        Self::UiTree,
        Self::Hooks,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Network => "Network",
            Self::GpsAndSensors => "GPS",
            Self::Identity => "Identity",
            Self::Snapshots => "Snapshots",
            Self::UiTree => "UI Tree",
            Self::Hooks => "Hooks",
        }
    }

    pub fn localized_label(self, t: &Strings) -> &'static str {
        match self {
            Self::Network => t.tab_network,
            Self::GpsAndSensors => t.tab_gps,
            Self::Identity => t.tab_identity,
            Self::Snapshots => t.tab_snapshots,
            Self::UiTree => t.tab_ui_tree,
            Self::Hooks => t.tab_hooks,
        }
    }
}

/// Bottom collapsible Developer Console tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeveloperTerminalTab {
    #[default]
    Logcat,
    AdbShell,
    HttpInspector,
}

impl DeveloperTerminalTab {
    pub const ALL: [Self; 3] = [Self::Logcat, Self::AdbShell, Self::HttpInspector];

    pub fn label(self) -> &'static str {
        match self {
            Self::Logcat => "Logcat",
            Self::AdbShell => "ADB Shell",
            Self::HttpInspector => "HTTP Inspector",
        }
    }

    pub fn localized_label(self, t: &Strings) -> &'static str {
        match self {
            Self::Logcat => t.console_logcat,
            Self::AdbShell => t.console_adb,
            Self::HttpInspector => t.console_http,
        }
    }
}

/// Screen viewport rectangle in window pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewportRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ViewportRect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_valid(self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }
}

/// Logical Android device screen geometry including current rotation angle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceDimensions {
    pub width: u32,
    pub height: u32,
    pub orientation_deg: u16,
}

impl DeviceDimensions {
    pub fn from_profile(profile: &InstanceProfile) -> Self {
        Self {
            width: profile.identity.screen_width.max(1),
            height: profile.identity.screen_height.max(1),
            orientation_deg: profile.sensors.orientation_deg % 360,
        }
    }

    /// Effective `(width, height)` after accounting for `90°` or `270°` landscape rotation.
    pub fn effective_size(self) -> (u32, u32) {
        let angle = self.orientation_deg % 360;
        if angle == 90 || angle == 270 {
            (self.height.max(1), self.width.max(1))
        } else {
            (self.width.max(1), self.height.max(1))
        }
    }

    pub fn aspect_ratio(self) -> f32 {
        let (w, h) = self.effective_size();
        w as f32 / h as f32
    }
}

/// Compute the aspect-locked virtual screen rect fitted (letterboxed) inside `container`.
pub fn compute_fitted_screen_rect(container: ViewportRect, device: DeviceDimensions) -> ViewportRect {
    if !container.is_valid() {
        return ViewportRect::default();
    }
    let target_aspect = device.aspect_ratio();
    let container_aspect = container.width / container.height;

    let (fitted_w, fitted_h) = if container_aspect > target_aspect {
        let h = container.height;
        (h * target_aspect, h)
    } else {
        let w = container.width;
        (w, w / target_aspect)
    };

    ViewportRect {
        x: container.x + (container.width - fitted_w) * 0.5,
        y: container.y + (container.height - fitted_h) * 0.5,
        width: fitted_w,
        height: fitted_h,
    }
}

/// Normalize a window-space pointer coordinate `(pointer_x, pointer_y)` inside `viewport`
/// into exact Android device screen pixels `(device_x, device_y)`.
///
/// Returns `None` if `viewport` is invalid or the pointer falls outside the fitted screen surface.
pub fn normalize_point_to_device(
    viewport: ViewportRect,
    pointer_x: f32,
    pointer_y: f32,
    device: DeviceDimensions,
) -> Option<(f32, f32)> {
    let fitted = compute_fitted_screen_rect(viewport, device);
    if !fitted.is_valid() {
        return None;
    }
    if pointer_x < fitted.x
        || pointer_x > fitted.x + fitted.width
        || pointer_y < fitted.y
        || pointer_y > fitted.y + fitted.height
    {
        return None;
    }

    let norm_x = ((pointer_x - fitted.x) / fitted.width).clamp(0.0, 1.0);
    let norm_y = ((pointer_y - fitted.y) / fitted.height).clamp(0.0, 1.0);
    let (dev_w, dev_h) = device.effective_size();
    Some((norm_x * dev_w as f32, norm_y * dev_h as f32))
}

/// Normalize a pointer point into `[0.0, 1.0]` screen-relative coordinates for painting tap ripples.
pub fn normalize_point_unit(
    viewport: ViewportRect,
    pointer_x: f32,
    pointer_y: f32,
    device: DeviceDimensions,
) -> Option<(f32, f32)> {
    let fitted = compute_fitted_screen_rect(viewport, device);
    if !fitted.is_valid() {
        return None;
    }
    if pointer_x < fitted.x
        || pointer_x > fitted.x + fitted.width
        || pointer_y < fitted.y
        || pointer_y > fitted.y + fitted.height
    {
        return None;
    }
    Some((
        ((pointer_x - fitted.x) / fitted.width).clamp(0.0, 1.0),
        ((pointer_y - fitted.y) / fitted.height).clamp(0.0, 1.0),
    ))
}

/// Classify a pointer press/release gesture in Android device pixel space into `Tap` or `Swipe`.
pub fn classify_pointer_gesture(
    start: (f32, f32),
    end: (f32, f32),
    duration_ms: u32,
) -> InputEvent {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let dist_sq = dx * dx + dy * dy;
    const SWIPE_THRESHOLD_PX: f32 = 18.0;
    if dist_sq >= SWIPE_THRESHOLD_PX * SWIPE_THRESHOLD_PX {
        InputEvent::Swipe {
            x1: start.0,
            y1: start.1,
            x2: end.0,
            y2: end.1,
            duration_ms: duration_ms.clamp(60, 2_000),
        }
    } else {
        InputEvent::Tap {
            x: end.0,
            y: end.1,
        }
    }
}

/// Map a desktop keyboard stroke on the focused device stage into an Android [`InputEvent`].
pub fn map_keystroke_to_input_event(
    key: &str,
    key_char: Option<&str>,
    control: bool,
    platform: bool,
) -> Option<InputEvent> {
    if control || platform {
        return None;
    }
    match key {
        "escape" => Some(InputEvent::Back),
        "enter" | "return" => Some(InputEvent::Key {
            keycode: 66, // KEYCODE_ENTER
            down: true,
        }),
        "backspace" => Some(InputEvent::Key {
            keycode: 67, // KEYCODE_DEL
            down: true,
        }),
        "tab" => Some(InputEvent::Key {
            keycode: 61, // KEYCODE_TAB
            down: true,
        }),
        "up" => Some(InputEvent::Key {
            keycode: 19, // KEYCODE_DPAD_UP
            down: true,
        }),
        "down" => Some(InputEvent::Key {
            keycode: 20, // KEYCODE_DPAD_DOWN
            down: true,
        }),
        "left" => Some(InputEvent::Key {
            keycode: 21, // KEYCODE_DPAD_LEFT
            down: true,
        }),
        "right" => Some(InputEvent::Key {
            keycode: 22, // KEYCODE_DPAD_RIGHT
            down: true,
        }),
        _ => {
            if let Some(ch) = key_char {
                if !ch.is_empty() && !ch.chars().all(|c| c.is_control()) {
                    return Some(InputEvent::Text {
                        text: ch.to_string(),
                    });
                }
            }
            None
        }
    }
}

/// Tactile ripple feedback rendered on the device stage after a click/tap or swipe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapRipple {
    pub id: u64,
    pub start_norm: (f32, f32),
    pub end_norm: (f32, f32),
    pub is_swipe: bool,
}

/// Built-in realistic Android 14 device identity presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceIdentityPreset {
    Pixel8,
    GalaxyS24Ultra,
    OnePlus12,
    PixelTablet,
}

impl DeviceIdentityPreset {
    pub const ALL: [Self; 4] = [
        Self::Pixel8,
        Self::GalaxyS24Ultra,
        Self::OnePlus12,
        Self::PixelTablet,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pixel8 => "Pixel 8",
            Self::GalaxyS24Ultra => "Galaxy S24 Ultra",
            Self::OnePlus12 => "OnePlus 12",
            Self::PixelTablet => "Pixel Tablet",
        }
    }

    pub fn apply_to(self, base: &DeviceIdentity) -> DeviceIdentity {
        let mut id = base.clone();
        match self {
            Self::Pixel8 => {
                id.model = "Pixel 8".into();
                id.manufacturer = "Google".into();
                id.brand = "google".into();
                id.device = "shiba".into();
                id.product = "shiba".into();
                id.fingerprint =
                    "google/shiba/shiba:14/AP2A.240905.003/12231197:user/release-keys".into();
                id.screen_width = 1080;
                id.screen_height = 2400;
                id.density_dpi = 420;
            }
            Self::GalaxyS24Ultra => {
                id.model = "SM-S928B".into();
                id.manufacturer = "samsung".into();
                id.brand = "samsung".into();
                id.device = "e3q".into();
                id.product = "e3qxxx".into();
                id.fingerprint =
                    "samsung/e3qxxx/e3q:14/UP1A.231005.007/S928BXXU3AXH7:user/release-keys".into();
                id.screen_width = 1440;
                id.screen_height = 3120;
                id.density_dpi = 560;
            }
            Self::OnePlus12 => {
                id.model = "CPH2581".into();
                id.manufacturer = "OnePlus".into();
                id.brand = "OnePlus".into();
                id.device = "OP5929L1".into();
                id.product = "CPH2581EEA".into();
                id.fingerprint =
                    "OnePlus/CPH2581EEA/OP5929L1:14/UKQ1.230924.001/T.19e577e-1:user/release-keys"
                        .into();
                id.screen_width = 1440;
                id.screen_height = 3168;
                id.density_dpi = 560;
            }
            Self::PixelTablet => {
                id.model = "Pixel Tablet".into();
                id.manufacturer = "Google".into();
                id.brand = "google".into();
                id.device = "tangorpro".into();
                id.product = "tangorpro".into();
                id.fingerprint =
                    "google/tangorpro/tangorpro:14/AP2A.240905.003/12231197:user/release-keys"
                        .into();
                id.screen_width = 1600;
                id.screen_height = 2560;
                id.density_dpi = 320;
            }
        }
        id
    }
}

/// GPX/KML route playback state for GPS spoofing.
#[derive(Debug, Clone, PartialEq)]
pub struct GpxReplayState {
    pub route_name: Option<String>,
    pub waypoints: Vec<GpsPoint>,
    pub current_index: usize,
    pub playing: bool,
    pub speed_multiplier: f32,
}

impl Default for GpxReplayState {
    fn default() -> Self {
        Self {
            route_name: None,
            waypoints: Vec::new(),
            current_index: 0,
            playing: false,
            speed_multiplier: 1.0,
        }
    }
}

impl GpxReplayState {
    /// Load a built-in San Francisco Embarcadero test route for instant GPX replay verification.
    pub fn load_demo_route(&mut self) {
        self.route_name = Some("sf-embarcadero-loop.gpx".to_string());
        self.waypoints = vec![
            GpsPoint {
                latitude: 37.7955,
                longitude: -122.3937,
                altitude_m: 6.0,
                speed_mps: 3.4,
                bearing_deg: 315.0,
                accuracy_m: 4.0,
            },
            GpsPoint {
                latitude: 37.8012,
                longitude: -122.4008,
                altitude_m: 7.0,
                speed_mps: 4.1,
                bearing_deg: 312.0,
                accuracy_m: 3.5,
            },
            GpsPoint {
                latitude: 37.8080,
                longitude: -122.4177,
                altitude_m: 5.0,
                speed_mps: 2.8,
                bearing_deg: 280.0,
                accuracy_m: 3.2,
            },
            GpsPoint {
                latitude: 37.8058,
                longitude: -122.4321,
                altitude_m: 12.0,
                speed_mps: 3.9,
                bearing_deg: 255.0,
                accuracy_m: 4.0,
            },
        ];
        self.current_index = 0;
        self.playing = false;
    }

    /// Advance to the next GPX waypoint (wrapping around) and return it.
    pub fn step_next(&mut self) -> Option<GpsPoint> {
        if self.waypoints.is_empty() {
            return None;
        }
        let point = self.waypoints[self.current_index % self.waypoints.len()];
        self.current_index = (self.current_index + 1) % self.waypoints.len();
        Some(point)
    }
}

/// Flattened UI tree row used for rendering the interactive `uiautomator` explorer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatUiTreeRow {
    pub path: Vec<usize>,
    pub depth: usize,
    pub class_short: String,
    pub resource_id: String,
    pub text: String,
    pub clickable: bool,
    pub bounds: zydra_types::Rect,
}

impl FlatUiTreeRow {
    pub fn center(&self) -> (f32, f32) {
        (
            (self.bounds.left + self.bounds.right) as f32 * 0.5,
            (self.bounds.top + self.bounds.bottom) as f32 * 0.5,
        )
    }
}

/// Flatten a recursive [`UiNode`] hierarchy into display rows with deterministic paths.
pub fn flatten_ui_tree(root: &UiNode) -> Vec<FlatUiTreeRow> {
    fn walk(node: &UiNode, depth: usize, path: &mut Vec<usize>, out: &mut Vec<FlatUiTreeRow>) {
        let short = node
            .class_name
            .rsplit('.')
            .next()
            .unwrap_or(&node.class_name)
            .to_string();
        out.push(FlatUiTreeRow {
            path: path.clone(),
            depth,
            class_short: short,
            resource_id: node.resource_id.clone(),
            text: node.text.clone(),
            clickable: node.clickable,
            bounds: node.bounds,
        });
        for (i, child) in node.children.iter().enumerate() {
            path.push(i);
            walk(child, depth + 1, path, out);
            path.pop();
        }
    }

    let mut out = Vec::new();
    let mut path = vec![0];
    walk(root, 0, &mut path, &mut out);
    out
}

/// Single line inside the interactive `ADB Shell` terminal tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbShellLine {
    pub is_command: bool,
    pub text: String,
}

/// Clean callback enum connecting [`crate::FocusPlayerView`] directly to `InstanceController`.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerAction {
    BackToFleet,
    PopOutWindow(InstanceId),
    ToggleHeadless {
        id: InstanceId,
        headless: bool,
    },
    CaptureScreenshot(InstanceId),
    ToggleRecording {
        id: InstanceId,
        start: bool,
    },
    Rotate {
        id: InstanceId,
        degrees: u16,
    },
    SendInput {
        id: InstanceId,
        event: InputEvent,
    },
    InstallApk {
        id: InstanceId,
        paths: Vec<PathBuf>,
    },
    UpdateNetwork {
        id: InstanceId,
        profile: NetworkProfile,
    },
    UpdateGps {
        id: InstanceId,
        gps: GpsPoint,
    },
    UpdateSensors {
        id: InstanceId,
        sensors: SensorState,
    },
    UpdateIdentity {
        id: InstanceId,
        identity: DeviceIdentity,
    },
    CreateSnapshot {
        id: InstanceId,
        name: String,
    },
    RestoreSnapshot {
        id: InstanceId,
        snapshot_id: String,
    },
    DeleteSnapshot {
        id: InstanceId,
        snapshot_id: String,
    },
    RefreshUiTree(InstanceId),
    TapUiNode {
        id: InstanceId,
        x: f32,
        y: f32,
    },
    AddHook {
        id: InstanceId,
        hook: HookSpec,
    },
    RemoveHook {
        id: InstanceId,
        hook_id: String,
    },
    ToggleHook {
        id: InstanceId,
        hook_id: String,
        enabled: bool,
    },
    SetPrivileged {
        id: InstanceId,
        enabled: bool,
    },
    RunAdbShell {
        id: InstanceId,
        command: String,
    },
    ClearLogcat(InstanceId),
    ClearHttpTraffic(InstanceId),
}

/// Outcome of applying a desktop keyboard stroke inside the ADB Shell prompt input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdbKeyOutcome {
    Ignored,
    Updated,
    Submit(String),
}

/// Complete reactive state for [`crate::FocusPlayerView`].
#[derive(Clone)]
pub struct PlayerState {
    pub profile: InstanceProfile,
    pub metrics: InstanceMetrics,
    pub theme: ResolvedTheme,
    pub locale: Locale,
    pub inspector_open: bool,
    pub show_back_button: bool,
    pub inspector_epoch: u64,
    pub console_epoch: u64,
    pub ram_history: Vec<f32>,
    pub frame_image: Option<Arc<Image>>,
    pub recording: bool,
    pub active_widget_tab: PlayerWidgetTab,
    pub active_terminal_tab: DeveloperTerminalTab,
    pub terminal_expanded: bool,
    pub widget_tab_epoch: u64,
    pub terminal_tab_epoch: u64,
    pub snapshots: Vec<SnapshotInfo>,
    pub ui_tree: Option<UiNode>,
    pub selected_ui_node_path: Option<Vec<usize>>,
    pub hooks: Vec<HookSpec>,
    pub logcat: Vec<LogEntry>,
    pub logcat_min_level: LogLevel,
    pub logcat_query: String,
    pub http_traffic: Vec<HttpTrafficEntry>,
    pub selected_http_id: Option<String>,
    pub adb_history: Vec<AdbShellLine>,
    pub adb_input: String,
    pub gpx_replay: GpxReplayState,
    pub last_ripple: Option<TapRipple>,
    pub ripple_counter: u64,
    pub last_notice: Option<String>,
    /// Whether the collapsible On-Screen Virtual Keyboard dock is visible below the device stage.
    pub virtual_keyboard_open: bool,
    /// Shift modifier toggle for the On-Screen Virtual Keyboard.
    pub virtual_shift_active: bool,
    /// Simulated Android media volume (`0..=100`, step `10`) controlled by virtual Vol+/Vol− keys.
    pub volume_level: u8,
}

impl PlayerState {
    /// Maximum number of rolling RAM samples retained for the Inspector telemetry sparkline.
    pub const RAM_HISTORY_MAX_SAMPLES: usize = 32;

    pub fn new(profile: InstanceProfile) -> Self {
        let model = profile.identity.model.clone();
        let sdk = profile.identity.sdk_int;
        let id_str = profile.id.as_str().to_string();
        Self {
            profile,
            metrics: InstanceMetrics::default(),
            theme: ResolvedTheme::Dark,
            locale: Locale::En,
            inspector_open: true,
            show_back_button: false,
            inspector_epoch: 0,
            console_epoch: 0,
            ram_history: Vec::new(),
            frame_image: None,
            recording: false,
            active_widget_tab: PlayerWidgetTab::Network,
            active_terminal_tab: DeveloperTerminalTab::Logcat,
            terminal_expanded: false,
            widget_tab_epoch: 0,
            terminal_tab_epoch: 0,
            snapshots: Vec::new(),
            ui_tree: None,
            selected_ui_node_path: None,
            hooks: Vec::new(),
            logcat: Vec::new(),
            logcat_min_level: LogLevel::Verbose,
            logcat_query: String::new(),
            http_traffic: Vec::new(),
            selected_http_id: None,
            adb_history: vec![AdbShellLine {
                is_command: false,
                text: format!("Connected to {id_str} ({model} · Android API {sdk} · arm64-v8a)"),
            }],
            adb_input: String::new(),
            gpx_replay: GpxReplayState::default(),
            last_ripple: None,
            ripple_counter: 0,
            last_notice: None,
            virtual_keyboard_open: false,
            virtual_shift_active: false,
            volume_level: 70,
        }
    }

    pub fn set_theme(&mut self, mode: ResolvedTheme) {
        self.theme = mode;
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    pub fn strings(&self) -> &'static Strings {
        self.locale.strings()
    }

    pub fn set_inspector_open(&mut self, open: bool) {
        if open && !self.inspector_open {
            self.inspector_epoch = self.inspector_epoch.wrapping_add(1);
        }
        self.inspector_open = open;
    }

    pub fn set_console_open(&mut self, open: bool) {
        if open && !self.terminal_expanded {
            self.console_epoch = self.console_epoch.wrapping_add(1);
        }
        self.terminal_expanded = open;
    }

    pub fn set_show_back_button(&mut self, show: bool) {
        self.show_back_button = show;
    }

    pub fn toggle_virtual_keyboard(&mut self) -> bool {
        self.virtual_keyboard_open = !self.virtual_keyboard_open;
        self.virtual_keyboard_open
    }

    pub fn toggle_virtual_shift(&mut self) -> bool {
        self.virtual_shift_active = !self.virtual_shift_active;
        self.virtual_shift_active
    }

    /// Adjust simulated device volume (`0..=100`) and return the clamped new level.
    pub fn adjust_volume(&mut self, delta: i8) -> u8 {
        let next = (self.volume_level as i16 + delta as i16).clamp(0, 100) as u8;
        self.volume_level = next;
        next
    }

    /// Update live instance metrics and append an RSS sample to the rolling sparkline history.
    pub fn record_metrics(&mut self, metrics: InstanceMetrics) {
        self.metrics = metrics;
        self.push_ram_sample(metrics.rss_mb as f32);
    }

    /// Push a single RAM usage sample (in MB) into the rolling sparkline buffer.
    pub fn push_ram_sample(&mut self, rss_mb: f32) {
        let clamped = if rss_mb.is_finite() {
            rss_mb.max(0.0)
        } else {
            0.0
        };
        self.ram_history.push(clamped);
        if self.ram_history.len() > Self::RAM_HISTORY_MAX_SAMPLES {
            let drain = self.ram_history.len() - Self::RAM_HISTORY_MAX_SAMPLES;
            self.ram_history.drain(..drain);
        }
    }

    /// Ratio of live RSS usage against this instance's configured `max_ram_mb` cap (`0.0..=1.0`).
    pub fn ram_usage_ratio(&self) -> f32 {
        let cap = self.profile.limits.max_ram_mb.max(1) as f32;
        (self.metrics.rss_mb as f32 / cap).clamp(0.0, 1.0)
    }

    /// Return at least 2 samples ready for `wave_sparkline_canvas`.
    pub fn sparkline_samples(&self) -> Vec<f32> {
        if self.ram_history.len() >= 2 {
            self.ram_history.clone()
        } else if let Some(&only) = self.ram_history.first() {
            vec![only, only]
        } else {
            let base = if self.metrics.rss_mb.is_finite() {
                self.metrics.rss_mb.max(0.0) as f32
            } else {
                0.0
            };
            vec![base, base]
        }
    }

    pub fn device_dimensions(&self) -> DeviceDimensions {
        DeviceDimensions::from_profile(&self.profile)
    }

    pub fn is_headless(&self) -> bool {
        matches!(self.profile.status, InstanceStatus::Headless)
    }

    pub fn select_widget_tab(&mut self, tab: PlayerWidgetTab) {
        if self.active_widget_tab != tab {
            self.active_widget_tab = tab;
            self.widget_tab_epoch = self.widget_tab_epoch.wrapping_add(1);
        }
    }

    pub fn select_terminal_tab(&mut self, tab: DeveloperTerminalTab) {
        if self.active_terminal_tab != tab {
            self.active_terminal_tab = tab;
            self.terminal_tab_epoch = self.terminal_tab_epoch.wrapping_add(1);
        }
        self.set_console_open(true);
    }

    /// Update the rendered virtual screen image from raw PNG bytes.
    /// Returns `true` only when the frame bytes actually changed (by content hash).
    pub fn set_frame_png(&mut self, png_bytes: Vec<u8>) -> bool {
        if png_bytes.is_empty() {
            return self.frame_image.take().is_some();
        }
        let next = Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes));
        if self
            .frame_image
            .as_ref()
            .is_some_and(|cur| cur.id() == next.id())
        {
            return false;
        }
        self.frame_image = Some(next);
        true
    }

    /// Record a new tactile tap/swipe ripple animation on the stage.
    pub fn record_ripple(&mut self, start_norm: (f32, f32), end_norm: (f32, f32), is_swipe: bool) {
        self.ripple_counter = self.ripple_counter.wrapping_add(1);
        self.last_ripple = Some(TapRipple {
            id: self.ripple_counter,
            start_norm,
            end_norm,
            is_swipe,
        });
    }

    /// Filter logcat entries by `logcat_min_level` and optional tag/message substring query.
    pub fn filtered_logcat(&self) -> Vec<&LogEntry> {
        let q = self.logcat_query.trim().to_ascii_lowercase();
        self.logcat
            .iter()
            .filter(|entry| entry.level >= self.logcat_min_level)
            .filter(|entry| {
                if q.is_empty() {
                    return true;
                }
                entry.tag.to_ascii_lowercase().contains(&q)
                    || entry.message.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    // --- Widget state mutators (all return updated domain value ready to dispatch via PlayerAction) ---

    pub fn set_proxy_kind(&mut self, kind: ProxyKind) -> NetworkProfile {
        self.profile.network.proxy_kind = kind;
        if kind != ProxyKind::None && self.profile.network.proxy_host.is_none() {
            self.profile.network.proxy_host = Some("127.0.0.1".to_string());
            self.profile.network.proxy_port = Some(if kind == ProxyKind::Socks5 { 1080 } else { 8080 });
        }
        self.profile.network.clone()
    }

    pub fn set_proxy_endpoint(&mut self, host: impl Into<String>, port: u16) -> NetworkProfile {
        self.profile.network.proxy_host = Some(host.into());
        self.profile.network.proxy_port = Some(port);
        if self.profile.network.proxy_kind == ProxyKind::None {
            self.profile.network.proxy_kind = ProxyKind::Http;
        }
        self.profile.network.clone()
    }

    pub fn toggle_mitm(&mut self) -> NetworkProfile {
        self.profile.network.mitm_enabled = !self.profile.network.mitm_enabled;
        self.profile.network.clone()
    }

    pub fn toggle_ssl_pinning_bypass(&mut self) -> NetworkProfile {
        self.profile.network.ssl_pinning_bypass = !self.profile.network.ssl_pinning_bypass;
        self.profile.network.clone()
    }

    pub fn toggle_offline(&mut self) -> NetworkProfile {
        self.profile.network.offline = !self.profile.network.offline;
        self.profile.network.clone()
    }

    pub fn set_latency_ms(&mut self, latency_ms: u32) -> NetworkProfile {
        self.profile.network.latency_ms = latency_ms.min(5_000);
        self.profile.network.clone()
    }

    pub fn set_gps(&mut self, gps: GpsPoint) -> GpsPoint {
        self.profile.gps = gps;
        gps
    }

    pub fn step_gpx_replay(&mut self) -> Option<GpsPoint> {
        let next = self.gpx_replay.step_next()?;
        self.profile.gps = next;
        Some(next)
    }

    pub fn set_battery_level(&mut self, level: u8) -> SensorState {
        self.profile.sensors.battery_level = level.min(100);
        self.profile.sensors
    }

    pub fn toggle_battery_charging(&mut self) -> SensorState {
        self.profile.sensors.battery_charging = !self.profile.sensors.battery_charging;
        self.profile.sensors
    }

    pub fn set_orientation_deg(&mut self, degrees: u16) -> SensorState {
        self.profile.sensors.orientation_deg = degrees % 360;
        self.profile.sensors
    }

    pub fn cycle_orientation(&mut self) -> u16 {
        let next = (self.profile.sensors.orientation_deg + 90) % 360;
        self.profile.sensors.orientation_deg = next;
        next
    }

    pub fn apply_identity_preset(&mut self, preset: DeviceIdentityPreset) -> DeviceIdentity {
        self.profile.identity = preset.apply_to(&self.profile.identity);
        self.profile.identity.clone()
    }

    pub fn randomize_android_id(&mut self) -> DeviceIdentity {
        let fresh = DeviceIdentity::default();
        self.profile.identity.android_id = fresh.android_id;
        self.profile.identity.serial = fresh.serial;
        self.profile.identity.clone()
    }

    pub fn toggle_privileged_mode(&mut self) -> bool {
        self.profile.privileged_mode = !self.profile.privileged_mode;
        self.profile.privileged_mode
    }

    pub fn add_preset_hook(&mut self, class_name: &str, method_name: &str, hook: HookKind) -> HookSpec {
        let id = format!("hook-{}", self.hooks.len() + 1);
        let spec = HookSpec {
            id,
            class_name: class_name.to_string(),
            method_name: method_name.to_string(),
            descriptor: None,
            hook,
            enabled: true,
        };
        self.hooks.push(spec.clone());
        spec
    }

    pub fn toggle_hook_enabled(&mut self, hook_id: &str) -> Option<bool> {
        let hook = self.hooks.iter_mut().find(|h| h.id == hook_id)?;
        hook.enabled = !hook.enabled;
        Some(hook.enabled)
    }

    pub fn remove_hook(&mut self, hook_id: &str) -> bool {
        let before = self.hooks.len();
        self.hooks.retain(|h| h.id != hook_id);
        self.hooks.len() < before
    }

    pub fn submit_adb_command(&mut self, command: impl Into<String>) -> Option<String> {
        let trimmed = command.into().trim().to_string();
        if trimmed.is_empty() {
            return None;
        }
        self.adb_history.push(AdbShellLine {
            is_command: true,
            text: trimmed.clone(),
        });
        self.adb_input.clear();
        Some(trimmed)
    }

    /// Apply a desktop keyboard event to the focused ADB Shell command prompt.
    ///
    /// Supports `Enter`/`Return` to submit, `Backspace` to delete the previous character,
    /// `⌘Backspace` (`platform == true`) or `Escape` to clear the entire current line,
    /// and printable UTF-8 text entry.
    pub fn apply_adb_input_keystroke(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        control: bool,
        platform: bool,
    ) -> AdbKeyOutcome {
        match key {
            "enter" | "return" => {
                let current = self.adb_input.clone();
                if let Some(command) = self.submit_adb_command(current) {
                    AdbKeyOutcome::Submit(command)
                } else {
                    AdbKeyOutcome::Ignored
                }
            }
            "backspace" => {
                if self.adb_input.is_empty() {
                    return AdbKeyOutcome::Ignored;
                }
                if platform {
                    self.adb_input.clear();
                } else {
                    self.adb_input.pop();
                }
                AdbKeyOutcome::Updated
            }
            "escape" => {
                if self.adb_input.is_empty() {
                    AdbKeyOutcome::Ignored
                } else {
                    self.adb_input.clear();
                    AdbKeyOutcome::Updated
                }
            }
            _ => {
                if !control && !platform {
                    if let Some(ch) = key_char {
                        if !ch.is_empty() && !ch.chars().all(|c| c.is_control()) {
                            self.adb_input.push_str(ch);
                            return AdbKeyOutcome::Updated;
                        }
                    }
                }
                AdbKeyOutcome::Ignored
            }
        }
    }

    pub fn handle_dropped_apks(&mut self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let accepted: Vec<PathBuf> = paths
            .iter()
            .filter(|p| is_supported_apk_path(p))
            .cloned()
            .collect();
        if accepted.is_empty() {
            self.last_notice = Some("Ignored drop — only .apk, .apks, .xapk, .apkm supported".into());
        } else {
            self.last_notice = Some(format!("Installing {} APK package(s)…", accepted.len()));
        }
        accepted
    }
}
