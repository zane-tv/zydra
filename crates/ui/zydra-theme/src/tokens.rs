//! Exact `DESIGN.md` design tokens: colors, typography, spacing, and binary radii.
//!
//! Strictly warm cream editorial monochrome light mode:
//! - Paper `#ffffff` page canvas
//! - Cream `#f9f8f6` flat cards & drawers (16px radius, zero shadow stacks)
//! - Sand `#f2ede5` warm wash & Beta/status tag pills
//! - Jet Ink `#0a0a0a` primary text & filled pill CTAs (NEVER `#000000` pure black)
//! - Charcoal `#151515` developer terminal & code panels only (12px radius)

use gpui::{Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Hsla, Pixels, Rgba, SharedString, px, rgb};

/// Exact hex values transcribed 1:1 from `DESIGN.md`.
pub struct ZydraHex;

impl ZydraHex {
    // Core Monochrome & Surface Tokens
    pub const JET_INK: u32 = 0x0a0a0a;
    pub const CHARCOAL: u32 = 0x151515;
    pub const FOG: u32 = 0x858585;
    pub const PEWTER: u32 = 0x9d9d9d;
    pub const STEEL: u32 = 0x545454;
    pub const DOVE: u32 = 0xd5d9e2;
    pub const CREAM: u32 = 0xf9f8f6;
    pub const PAPER: u32 = 0xffffff;
    pub const SAND: u32 = 0xf2ede5;
    pub const SLATE: u32 = 0x3b3b3b;

    // Rationed Terminal Traffic-Light & Beta Accents
    pub const EMBER: u32 = 0xff5f57;
    pub const SUNBEAM: u32 = 0xffbd2e;
    pub const SPROUT: u32 = 0x28c840;

    // Subtle Surface-Atmosphere Gradient Tokens (NEVER used for buttons or UI copy)
    pub const ORB_CORAL: u32 = 0xff8868;
    pub const ORB_PEACH: u32 = 0xffa888;
    pub const SPECTRUM_INDIGO: u32 = 0x6366f1;
    pub const SPECTRUM_PINK: u32 = 0xec4899;
    pub const SPECTRUM_ORANGE: u32 = 0xf97316;
    pub const SPECTRUM_AMBER: u32 = 0xf59e0b;

    // Terminal Code-Block Internal Syntax Tokens (inside Charcoal #151515 panels only)
    pub const CODE_KEY_LIGHT: u32 = 0x032f62;
    pub const CODE_KEY_DARK: u32 = 0x9ecbff;
    pub const CODE_STRING: u32 = 0x91c17a;
    pub const CODE_ERROR: u32 = 0xd73a49;
    pub const CODE_BORDER: u32 = 0x262626;
    pub const CODE_SURFACE_ELEVATED: u32 = 0x1e1e1e;
}

/// Complete `DESIGN.md` color token system returning `gpui::Hsla` and `gpui::Rgba`.
pub struct ZydraColors;

impl ZydraColors {
    // --- RGBA Accessors (exact hex -> Rgba) ---

    #[inline]
    pub fn jet_ink_rgba() -> Rgba {
        rgb(ZydraHex::JET_INK)
    }

    #[inline]
    pub fn charcoal_rgba() -> Rgba {
        rgb(ZydraHex::CHARCOAL)
    }

    #[inline]
    pub fn fog_rgba() -> Rgba {
        rgb(ZydraHex::FOG)
    }

    #[inline]
    pub fn pewter_rgba() -> Rgba {
        rgb(ZydraHex::PEWTER)
    }

    #[inline]
    pub fn steel_rgba() -> Rgba {
        rgb(ZydraHex::STEEL)
    }

    #[inline]
    pub fn dove_rgba() -> Rgba {
        rgb(ZydraHex::DOVE)
    }

    #[inline]
    pub fn cream_rgba() -> Rgba {
        rgb(ZydraHex::CREAM)
    }

    #[inline]
    pub fn paper_rgba() -> Rgba {
        rgb(ZydraHex::PAPER)
    }

    #[inline]
    pub fn sand_rgba() -> Rgba {
        rgb(ZydraHex::SAND)
    }

    #[inline]
    pub fn slate_rgba() -> Rgba {
        rgb(ZydraHex::SLATE)
    }

    #[inline]
    pub fn ember_rgba() -> Rgba {
        rgb(ZydraHex::EMBER)
    }

    #[inline]
    pub fn sunbeam_rgba() -> Rgba {
        rgb(ZydraHex::SUNBEAM)
    }

    #[inline]
    pub fn sprout_rgba() -> Rgba {
        rgb(ZydraHex::SPROUT)
    }

    // --- HSLA Accessors (primary GPUI Styled API colors) ---

    /// `#0a0a0a` — Primary text, filled CTA buttons, wordmark. NEVER `#000000`.
    #[inline]
    pub fn jet_ink() -> Hsla {
        Self::jet_ink_rgba().into()
    }

    /// `#151515` — Dark surface exclusively for terminal / logcat / ADB / HTTP panels.
    #[inline]
    pub fn charcoal() -> Hsla {
        Self::charcoal_rgba().into()
    }

    /// `#858585` — Secondary text, icon strokes, inactive navigation items.
    #[inline]
    pub fn fog() -> Hsla {
        Self::fog_rgba().into()
    }

    /// `#9d9d9d` — Tertiary text, stat labels, meta captions.
    #[inline]
    pub fn pewter() -> Hsla {
        Self::pewter_rgba().into()
    }

    /// `#545454` — Mid-weight body text & inline telemetry stats.
    #[inline]
    pub fn steel() -> Hsla {
        Self::steel_rgba().into()
    }

    /// `#d5d9e2` — Sole 1px hairline border / focus ring token.
    #[inline]
    pub fn dove() -> Hsla {
        Self::dove_rgba().into()
    }

    /// `#f9f8f6` — Flat cards, drawers, elevated light panels (zero shadow stacks).
    #[inline]
    pub fn cream() -> Hsla {
        Self::cream_rgba().into()
    }

    /// `#ffffff` — Full-bleed page canvas, text on Jet Ink CTAs, light inputs.
    #[inline]
    pub fn paper() -> Hsla {
        Self::paper_rgba().into()
    }

    /// `#f2ede5` — Warm wash highlight zones, Beta/API badge pills, drop-zone wash.
    #[inline]
    pub fn sand() -> Hsla {
        Self::sand_rgba().into()
    }

    /// `#3b3b3b` — Muted heading variant for secondary headlines & section labels.
    #[inline]
    pub fn slate() -> Hsla {
        Self::slate_rgba().into()
    }

    /// `#ff5f57` — Terminal red traffic-light dot & active recording indicator.
    #[inline]
    pub fn ember() -> Hsla {
        Self::ember_rgba().into()
    }

    /// `#ffbd2e` — Terminal yellow traffic-light dot & booting/warning dot.
    #[inline]
    pub fn sunbeam() -> Hsla {
        Self::sunbeam_rgba().into()
    }

    /// `#28c840` — Terminal green traffic-light dot & live running status dot.
    #[inline]
    pub fn sprout() -> Hsla {
        Self::sprout_rgba().into()
    }

    // --- Subtle Atmosphere & Terminal Syntax Helpers ---

    /// Hover tint for Jet Ink filled pills (slight warm charcoal lift, never pure black).
    #[inline]
    pub fn jet_ink_hover() -> Hsla {
        rgb(0x222222).into()
    }

    /// Active press tint for Jet Ink filled pills.
    #[inline]
    pub fn jet_ink_active() -> Hsla {
        rgb(0x303030).into()
    }

    /// Coral orb atmosphere (`#ff8868`) — blurred glow behind Charcoal terminals & stage only.
    #[inline]
    pub fn orb_coral() -> Hsla {
        rgb(ZydraHex::ORB_CORAL).into()
    }

    /// Peach orb atmosphere (`#ffa888`) — outer radial falloff behind Charcoal terminals & stage.
    #[inline]
    pub fn orb_peach() -> Hsla {
        rgb(ZydraHex::ORB_PEACH).into()
    }

    /// Linear spectrum stop 0 (`#6366f1`) — active progress bar hairline only.
    #[inline]
    pub fn spectrum_indigo() -> Hsla {
        rgb(ZydraHex::SPECTRUM_INDIGO).into()
    }

    /// Linear spectrum stop 1 (`#ec4899`) — active progress bar hairline only.
    #[inline]
    pub fn spectrum_pink() -> Hsla {
        rgb(ZydraHex::SPECTRUM_PINK).into()
    }

    /// Linear spectrum stop 2 (`#f97316`) — active progress bar hairline only.
    #[inline]
    pub fn spectrum_orange() -> Hsla {
        rgb(ZydraHex::SPECTRUM_ORANGE).into()
    }

    /// Linear spectrum stop 3 (`#f59e0b`) — active progress bar hairline only.
    #[inline]
    pub fn spectrum_amber() -> Hsla {
        rgb(ZydraHex::SPECTRUM_AMBER).into()
    }

    #[inline]
    pub fn code_key_dark() -> Hsla {
        rgb(ZydraHex::CODE_KEY_DARK).into()
    }

    #[inline]
    pub fn code_string() -> Hsla {
        rgb(ZydraHex::CODE_STRING).into()
    }

    #[inline]
    pub fn code_error() -> Hsla {
        rgb(ZydraHex::CODE_ERROR).into()
    }

    #[inline]
    pub fn code_border() -> Hsla {
        rgb(ZydraHex::CODE_BORDER).into()
    }

    #[inline]
    pub fn code_surface_elevated() -> Hsla {
        rgb(ZydraHex::CODE_SURFACE_ELEVATED).into()
    }

    #[inline]
    pub fn transparent() -> Hsla {
        Hsla::transparent_black()
    }

    /// Returns true if an opaque color is pure `#000000` (forbidden by `DESIGN.md`).
    pub fn is_pure_black(color: Rgba) -> bool {
        let r = (color.r * 255.0).round() as u8;
        let g = (color.g * 255.0).round() as u8;
        let b = (color.b * 255.0).round() as u8;
        color.a > 0.0 && r == 0 && g == 0 && b == 0
    }

    /// Convert an `Rgba` color back to a 24-bit `0xRRGGBB` hex integer.
    pub fn to_hex_u32(color: Rgba) -> u32 {
        let r = (color.r * 255.0).round() as u32;
        let g = (color.g * 255.0).round() as u32;
        let b = (color.b * 255.0).round() as u32;
        (r << 16) | (g << 8) | b
    }

    /// WCAG 2.1 relative luminance for contrast verification.
    pub fn relative_luminance(color: Rgba) -> f32 {
        fn linearize(channel: f32) -> f32 {
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(color.r) + 0.7152 * linearize(color.g) + 0.0722 * linearize(color.b)
    }

    /// WCAG 2.1 contrast ratio between two opaque colors (1.0 ..= 21.0).
    pub fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
        let l1 = Self::relative_luminance(a);
        let l2 = Self::relative_luminance(b);
        let (bright, dark) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (bright + 0.05) / (dark + 0.05)
    }
}

/// Binary radii system strictly matching `DESIGN.md`.
///
/// No intermediate rounding:
/// - `9999px` for every button, pill, tag, and tab
/// - `16px` for flat Cream cards and drawers
/// - `12px` for Charcoal terminal/code panels
/// - `8px` for inner media/small frames
/// - `6px` for hairline inputs
pub struct ZydraRadii;

impl ZydraRadii {
    pub const PILL_PX: f32 = 9999.0;
    pub const CARD_PX: f32 = 16.0;
    pub const TERMINAL_PX: f32 = 12.0;
    pub const SMALL_CARD_PX: f32 = 8.0;
    pub const INPUT_PX: f32 = 6.0;
    pub const SM_PX: f32 = 3.0;

    #[inline]
    pub fn pill() -> Pixels {
        px(Self::PILL_PX)
    }

    #[inline]
    pub fn card() -> Pixels {
        px(Self::CARD_PX)
    }

    #[inline]
    pub fn terminal() -> Pixels {
        px(Self::TERMINAL_PX)
    }

    #[inline]
    pub fn small_card() -> Pixels {
        px(Self::SMALL_CARD_PX)
    }

    #[inline]
    pub fn input() -> Pixels {
        px(Self::INPUT_PX)
    }

    #[inline]
    pub fn sm() -> Pixels {
        px(Self::SM_PX)
    }
}

/// 4px base unit spacing & layout constants from `DESIGN.md`.
pub struct ZydraSpacing;

impl ZydraSpacing {
    pub const UNIT_PX: f32 = 4.0;
    pub const S4_PX: f32 = 4.0;
    pub const S8_PX: f32 = 8.0;
    pub const S12_PX: f32 = 12.0;
    pub const S16_PX: f32 = 16.0;
    pub const S20_PX: f32 = 20.0;
    pub const S24_PX: f32 = 24.0;
    pub const S32_PX: f32 = 32.0;
    pub const S40_PX: f32 = 40.0;
    pub const S48_PX: f32 = 48.0;
    pub const S64_PX: f32 = 64.0;
    pub const S80_PX: f32 = 80.0;
    pub const S96_PX: f32 = 96.0;
    pub const S144_PX: f32 = 144.0;

    pub const TOP_BAR_HEIGHT_PX: f32 = 64.0;
    pub const PAGE_MAX_WIDTH_PX: f32 = 1200.0;
    pub const SECTION_GAP_PX: f32 = 80.0;
    pub const CARD_PADDING_PX: f32 = 40.0;
    pub const ELEMENT_GAP_PX: f32 = 12.0;
    pub const TRAFFIC_DOT_SIZE_PX: f32 = 8.0;

    #[inline]
    pub fn s4() -> Pixels {
        px(Self::S4_PX)
    }

    #[inline]
    pub fn s8() -> Pixels {
        px(Self::S8_PX)
    }

    #[inline]
    pub fn s12() -> Pixels {
        px(Self::S12_PX)
    }

    #[inline]
    pub fn s16() -> Pixels {
        px(Self::S16_PX)
    }

    #[inline]
    pub fn s20() -> Pixels {
        px(Self::S20_PX)
    }

    #[inline]
    pub fn s24() -> Pixels {
        px(Self::S24_PX)
    }

    #[inline]
    pub fn s32() -> Pixels {
        px(Self::S32_PX)
    }

    #[inline]
    pub fn s40() -> Pixels {
        px(Self::S40_PX)
    }

    #[inline]
    pub fn s48() -> Pixels {
        px(Self::S48_PX)
    }

    #[inline]
    pub fn s64() -> Pixels {
        px(Self::S64_PX)
    }

    #[inline]
    pub fn s80() -> Pixels {
        px(Self::S80_PX)
    }

    #[inline]
    pub fn top_bar_height() -> Pixels {
        px(Self::TOP_BAR_HEIGHT_PX)
    }

    #[inline]
    pub fn page_max_width() -> Pixels {
        px(Self::PAGE_MAX_WIDTH_PX)
    }

    #[inline]
    pub fn traffic_dot() -> Pixels {
        px(Self::TRAFFIC_DOT_SIZE_PX)
    }
}

/// Three-font editorial typography system from `DESIGN.md`:
/// - `universalSans` (Inter / system-ui fallback) for UI copy (weights 400 & 500)
/// - `universalSansDisplay` (Inter Display / system-ui fallback) for quiet oversized weight-400 headers
/// - `GeistMono` (JetBrains Mono / Menlo fallback) for telemetry, ADB, logcat, packages, and code tabs
pub struct ZydraFonts;

impl ZydraFonts {
    pub const UI_PRIMARY: &'static str = "universalSans";
    pub const DISPLAY_PRIMARY: &'static str = "universalSansDisplay";
    pub const MONO_PRIMARY: &'static str = "GeistMono";

    // Type Scale (px)
    pub const STAT_LABEL_PX: f32 = 11.0;
    pub const CAPTION_PX: f32 = 12.0;
    pub const MONO_SM_PX: f32 = 11.0;
    pub const MONO_PX: f32 = 12.0;
    pub const MONO_TAB_PX: f32 = 13.0;
    pub const BODY_SM_PX: f32 = 14.0;
    pub const BODY_PX: f32 = 16.0;
    pub const STAT_VALUE_PX: f32 = 18.0;
    pub const HEADING_SM_PX: f32 = 24.0;
    pub const SUBHEADING_PX: f32 = 30.0;
    pub const HEADING_PX: f32 = 48.0;
    pub const HEADING_LG_PX: f32 = 60.0;
    pub const DISPLAY_PX: f32 = 72.0;

    /// Primary UI font family name (resolves cleanly on macOS via fallbacks).
    pub fn ui_family() -> SharedString {
        SharedString::new_static(Self::UI_PRIMARY)
    }

    /// Editorial display font family name.
    pub fn display_family() -> SharedString {
        SharedString::new_static(Self::DISPLAY_PRIMARY)
    }

    /// Technical monospace font family name.
    pub fn mono_family() -> SharedString {
        SharedString::new_static(Self::MONO_PRIMARY)
    }

    /// System-guaranteed UI fallback font family for `gpui-component` global theme.
    pub fn system_ui_fallback() -> SharedString {
        if cfg!(target_os = "macos") {
            SharedString::new_static(".SystemUIFont")
        } else {
            SharedString::new_static("Inter")
        }
    }

    /// System-guaranteed monospace fallback font family for `gpui-component` global theme.
    pub fn system_mono_fallback() -> SharedString {
        if cfg!(target_os = "macos") {
            SharedString::new_static("Menlo")
        } else if cfg!(target_os = "windows") {
            SharedString::new_static("Consolas")
        } else {
            SharedString::new_static("DejaVu Sans Mono")
        }
    }

    /// Constructed `gpui::Font` for UI copy (`universalSans` -> `Inter` -> `.SystemUIFont`).
    pub fn ui_font(weight: FontWeight) -> Font {
        Font {
            family: Self::ui_family(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Inter".to_string(),
                ".SystemUIFont".to_string(),
                "Helvetica Neue".to_string(),
            ])),
            weight,
            style: FontStyle::Normal,
        }
    }

    /// Constructed `gpui::Font` for quiet display headlines (`universalSansDisplay`, typically weight 400).
    pub fn display_font(weight: FontWeight) -> Font {
        Font {
            family: Self::display_family(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Inter Display".to_string(),
                "Inter".to_string(),
                ".SystemUIFont".to_string(),
                "Helvetica Neue".to_string(),
            ])),
            weight,
            style: FontStyle::Normal,
        }
    }

    /// Constructed `gpui::Font` for technical telemetry, tabs, logcat, and ADB snippets.
    pub fn mono_font(weight: FontWeight) -> Font {
        Font {
            family: Self::mono_family(),
            features: FontFeatures::default(),
            fallbacks: Some(FontFallbacks::from_fonts(vec![
                "Geist Mono".to_string(),
                "JetBrains Mono".to_string(),
                "SF Mono".to_string(),
                "Menlo".to_string(),
                "Consolas".to_string(),
            ])),
            weight,
            style: FontStyle::Normal,
        }
    }

    #[inline]
    pub fn caption() -> Pixels {
        px(Self::CAPTION_PX)
    }

    #[inline]
    pub fn body_sm() -> Pixels {
        px(Self::BODY_SM_PX)
    }

    #[inline]
    pub fn body() -> Pixels {
        px(Self::BODY_PX)
    }

    #[inline]
    pub fn stat_value() -> Pixels {
        px(Self::STAT_VALUE_PX)
    }

    #[inline]
    pub fn stat_label() -> Pixels {
        px(Self::STAT_LABEL_PX)
    }

    #[inline]
    pub fn heading_sm() -> Pixels {
        px(Self::HEADING_SM_PX)
    }

    #[inline]
    pub fn subheading() -> Pixels {
        px(Self::SUBHEADING_PX)
    }

    #[inline]
    pub fn heading() -> Pixels {
        px(Self::HEADING_PX)
    }

    #[inline]
    pub fn mono_sm() -> Pixels {
        px(Self::MONO_SM_PX)
    }

    #[inline]
    pub fn mono() -> Pixels {
        px(Self::MONO_PX)
    }

    #[inline]
    pub fn mono_tab() -> Pixels {
        px(Self::MONO_TAB_PX)
    }
}
