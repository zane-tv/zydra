//! Zydra Signature Light (`Warm-Alabaster`) and Dark (`Warm-Obsidian`) desktop theme system,
//! synchronized with macOS `WindowAppearance` and persisted in `~/.zydra/ui.json`.

use crate::i18n::LocalePreference;
use gpui::{Hsla, WindowAppearance, hsla, rgb};
use std::fs;
use std::path::{Path, PathBuf};

/// User-selected theme preference persisted in `~/.zydra/ui.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePreference {
    /// Follow macOS System Appearance automatically (default).
    #[default]
    System,
    /// Warm-Alabaster macOS Light Mode.
    Light,
    /// Warm-Obsidian anodized Dark Mode (matching `AppIcon.icns`).
    Dark,
}

impl ThemePreference {
    pub const ALL: [ThemePreference; 3] = [
        ThemePreference::System,
        ThemePreference::Light,
        ThemePreference::Dark,
    ];

    pub fn resolve(self, appearance: WindowAppearance) -> ResolvedTheme {
        match self {
            Self::Light => ResolvedTheme::Light,
            Self::Dark => ResolvedTheme::Dark,
            Self::System => ResolvedTheme::from_appearance(appearance),
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            Self::System => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Auto",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    pub fn icon_glyph(self) -> &'static str {
        match self {
            Self::System => "◐",
            Self::Light => "☀",
            Self::Dark => "☾",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// Concrete resolved theme mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedTheme {
    Light,
    Dark,
}

impl ResolvedTheme {
    pub fn from_appearance(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::Light,
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn palette(self) -> ZydraPalette {
        match self {
            Self::Light => ZydraPalette::light(),
            Self::Dark => ZydraPalette::dark(),
        }
    }
}

/// Persisted desktop UI & runtime default preferences stored in `~/.zydra/ui.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiPreferences {
    pub theme: ThemePreference,
    pub locale: LocalePreference,
    pub sidebar_open: bool,
    pub inspector_open: bool,
    pub console_open: bool,
    pub fleet_table_mode: bool,
    // Runtime & Budget defaults
    pub default_ram_cap_mb: u32,
    pub default_gc_heap_mb: u32,
    pub default_preset: String,
    pub sandbox_seatbelt_enabled: bool,
    pub lazy_headless_render: bool,
    // Network & API defaults
    pub api_port: u16,
    pub api_bearer_token: String,
    pub adb_port: u16,
    pub default_proxy_url: String,
    pub default_mitm_enabled: bool,
    pub default_ssl_bypass: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            locale: LocalePreference::System,
            sidebar_open: true,
            inspector_open: true,
            console_open: false,
            fleet_table_mode: true,
            default_ram_cap_mb: 384,
            default_gc_heap_mb: 192,
            default_preset: "Pixel 8".to_string(),
            sandbox_seatbelt_enabled: true,
            lazy_headless_render: true,
            api_port: 7777,
            api_bearer_token: String::new(),
            adb_port: 5037,
            default_proxy_url: String::new(),
            default_mitm_enabled: false,
            default_ssl_bypass: false,
        }
    }
}

impl UiPreferences {
    /// Default preferences file path (`$ZYDRA_HOME/ui.json` or `~/.zydra/ui.json`).
    pub fn default_path() -> PathBuf {
        if let Ok(home) = std::env::var("ZYDRA_HOME") {
            return PathBuf::from(home).join("ui.json");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".zydra").join("ui.json");
        }
        PathBuf::from("/tmp/.zydra/ui.json")
    }

    pub fn load_default() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse_json(&raw)
    }

    pub fn save_default(&self) {
        let _ = self.save_to(&Self::default_path());
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.to_json())
    }

    pub fn to_json(&self) -> String {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        format!(
            "{{\n  \"theme\": \"{}\",\n  \"locale\": \"{}\",\n  \"sidebar_open\": {},\n  \"inspector_open\": {},\n  \"console_open\": {},\n  \"fleet_table_mode\": {},\n  \"default_ram_cap_mb\": {},\n  \"default_gc_heap_mb\": {},\n  \"default_preset\": \"{}\",\n  \"sandbox_seatbelt_enabled\": {},\n  \"lazy_headless_render\": {},\n  \"api_port\": {},\n  \"api_bearer_token\": \"{}\",\n  \"adb_port\": {},\n  \"default_proxy_url\": \"{}\",\n  \"default_mitm_enabled\": {},\n  \"default_ssl_bypass\": {}\n}}\n",
            self.theme.as_str(),
            self.locale.as_str(),
            self.sidebar_open,
            self.inspector_open,
            self.console_open,
            self.fleet_table_mode,
            self.default_ram_cap_mb,
            self.default_gc_heap_mb,
            esc(&self.default_preset),
            self.sandbox_seatbelt_enabled,
            self.lazy_headless_render,
            self.api_port,
            esc(&self.api_bearer_token),
            self.adb_port,
            esc(&self.default_proxy_url),
            self.default_mitm_enabled,
            self.default_ssl_bypass,
        )
    }

    pub fn parse_json(raw: &str) -> Self {
        let mut prefs = Self::default();
        let unescape = |s: &str| {
            s.trim()
                .trim_matches('"')
                .replace("\\\"", "\"")
                .replace("\\\\", "\\")
        };
        for line in raw.lines() {
            let trimmed = line.trim().trim_end_matches(',');
            let Some((key_raw, val_raw)) = trimmed.split_once(':') else {
                continue;
            };
            let key = key_raw.trim().trim_matches('"');
            let val = val_raw.trim();
            match key {
                "theme" => prefs.theme = ThemePreference::from_str_lossy(&unescape(val)),
                "locale" => prefs.locale = LocalePreference::from_str_lossy(&unescape(val)),
                "sidebar_open" => prefs.sidebar_open = val == "true",
                "inspector_open" => prefs.inspector_open = val == "true",
                "console_open" => prefs.console_open = val == "true",
                "fleet_table_mode" => prefs.fleet_table_mode = val == "true",
                "default_ram_cap_mb" => {
                    if let Ok(v) = val.parse::<u32>() {
                        prefs.default_ram_cap_mb = v.clamp(128, 2048);
                    }
                }
                "default_gc_heap_mb" => {
                    if let Ok(v) = val.parse::<u32>() {
                        prefs.default_gc_heap_mb = v.clamp(64, 1024);
                    }
                }
                "default_preset" => {
                    let s = unescape(val);
                    if !s.is_empty() {
                        prefs.default_preset = s;
                    }
                }
                "sandbox_seatbelt_enabled" => prefs.sandbox_seatbelt_enabled = val == "true",
                "lazy_headless_render" => prefs.lazy_headless_render = val == "true",
                "api_port" => {
                    if let Ok(v) = val.parse::<u16>() {
                        if v >= 1024 {
                            prefs.api_port = v;
                        }
                    }
                }
                "api_bearer_token" => prefs.api_bearer_token = unescape(val),
                "adb_port" => {
                    if let Ok(v) = val.parse::<u16>() {
                        if v >= 1024 {
                            prefs.adb_port = v;
                        }
                    }
                }
                "default_proxy_url" => prefs.default_proxy_url = unescape(val),
                "default_mitm_enabled" => prefs.default_mitm_enabled = val == "true",
                "default_ssl_bypass" => prefs.default_ssl_bypass = val == "true",
                _ => {}
            }
        }
        prefs
    }
}

/// Semantic color palette for Zydra's native macOS desktop shell (both Warm-Alabaster Light
/// and Warm-Obsidian Dark modes).
#[derive(Debug, Clone, Copy)]
pub struct ZydraPalette {
    pub mode: ResolvedTheme,

    // Chrome & Surfaces
    pub titlebar_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub canvas_bg: Hsla,
    pub surface_bg: Hsla,
    pub surface_elevated: Hsla,
    pub surface_hover: Hsla,
    pub surface_active: Hsla,
    pub console_bg: Hsla,
    pub console_header_bg: Hsla,
    pub status_bar_bg: Hsla,
    pub input_bg: Hsla,
    pub modal_bg: Hsla,
    pub overlay_scrim: Hsla,
    pub stage_backdrop: Hsla,

    // Borders (1px hairline precision)
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,

    // Typography
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,

    // Primary Actions (Monochrome high-contrast pill / desktop button)
    pub primary_fill: Hsla,
    pub primary_fill_hover: Hsla,
    pub primary_fill_active: Hsla,
    pub primary_fg: Hsla,

    // Brand Coral Accent (#ff8868 — restrained active indicator & subtle optical warmth)
    pub coral: Hsla,
    pub coral_soft: Hsla,
    pub coral_border: Hsla,

    // Functional Status Signals
    pub sprout: Hsla,
    pub sunbeam: Hsla,
    pub ember: Hsla,

    // Micro-badges & macOS Keycaps
    pub badge_bg: Hsla,
    pub badge_fg: Hsla,
    pub keycap_bg: Hsla,
    pub keycap_border: Hsla,
    pub keycap_fg: Hsla,

    // Code / Logcat Semantic Colors inside Console
    pub code_key: Hsla,
    pub code_string: Hsla,
    pub code_error: Hsla,
}

#[inline]
fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl ZydraPalette {
    /// Warm-Alabaster macOS Light Mode (`#f4f3ef` sidebar, `#ffffff` canvas, `#f8f7f4` surface, `#111111` ink).
    pub fn light() -> Self {
        let coral = c(0xff8868);
        Self {
            mode: ResolvedTheme::Light,

            titlebar_bg: c(0xf7f6f2),
            sidebar_bg: c(0xf4f3ef),
            canvas_bg: c(0xffffff),
            surface_bg: c(0xf8f7f4),
            surface_elevated: c(0xf0eee9),
            surface_hover: c(0xeeece6),
            surface_active: c(0xe8e4dc),
            console_bg: c(0xf5f4f0),
            console_header_bg: c(0xefede7),
            status_bar_bg: c(0xf4f3ef),
            input_bg: c(0xffffff),
            modal_bg: c(0xffffff),
            overlay_scrim: hsla(0.0, 0.0, 0.06, 0.28),
            stage_backdrop: c(0xf2f0eb),

            border: c(0xe4e2dc),
            border_subtle: c(0xedece7),
            border_strong: c(0xd0cdc5),

            text_primary: c(0x111111),
            text_secondary: c(0x5c5b57),
            text_muted: c(0x8c8a84),

            primary_fill: c(0x111111),
            primary_fill_hover: c(0x262626),
            primary_fill_active: c(0x363636),
            primary_fg: c(0xffffff),

            coral,
            coral_soft: coral.opacity(0.14),
            coral_border: coral.opacity(0.45),

            sprout: c(0x22b83a),
            sunbeam: c(0xe5a000),
            ember: c(0xe5484d),

            badge_bg: c(0xeeebe3),
            badge_fg: c(0x2b2a27),
            keycap_bg: c(0xffffff),
            keycap_border: c(0xdcd9d1),
            keycap_fg: c(0x6e6c66),

            code_key: c(0x032f62),
            code_string: c(0x22763a),
            code_error: c(0xc92a2a),
        }
    }

    /// Warm-Obsidian anodized Dark Mode (`#101012` sidebar, `#151518` canvas, `#1c1c20` surface, `#f5f4f0` ivory ink).
    pub fn dark() -> Self {
        let coral = c(0xff8868);
        Self {
            mode: ResolvedTheme::Dark,

            titlebar_bg: c(0x121215),
            sidebar_bg: c(0x101012),
            canvas_bg: c(0x151518),
            surface_bg: c(0x1c1c20),
            surface_elevated: c(0x232329),
            surface_hover: c(0x25252b),
            surface_active: c(0x2c2c34),
            console_bg: c(0x0d0d10),
            console_header_bg: c(0x131317),
            status_bar_bg: c(0x101012),
            input_bg: c(0x19191d),
            modal_bg: c(0x1a1a1f),
            overlay_scrim: hsla(0.0, 0.0, 0.0, 0.56),
            stage_backdrop: c(0x101013),

            border: c(0x282830),
            border_subtle: c(0x202027),
            border_strong: c(0x3a3a45),

            text_primary: c(0xf5f4f0),
            text_secondary: c(0xa2a1aa),
            text_muted: c(0x6d6c75),

            primary_fill: c(0xf5f4f0),
            primary_fill_hover: c(0xe5e3dc),
            primary_fill_active: c(0xd5d2ca),
            primary_fg: c(0x111113),

            coral,
            coral_soft: coral.opacity(0.16),
            coral_border: coral.opacity(0.45),

            sprout: c(0x30d158),
            sunbeam: c(0xffc940),
            ember: c(0xff6961),

            badge_bg: c(0x24242b),
            badge_fg: c(0xdad8d2),
            keycap_bg: c(0x1f1f25),
            keycap_border: c(0x32323c),
            keycap_fg: c(0x9a99a3),

            code_key: c(0x9ecbff),
            code_string: c(0x91c17a),
            code_error: c(0xff7b72),
        }
    }

    pub fn for_mode(mode: ResolvedTheme) -> Self {
        mode.palette()
    }

    pub fn is_dark(&self) -> bool {
        self.mode.is_dark()
    }
}
