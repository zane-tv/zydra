//! Layout sizing, spacing, typography, and Android 14 Material 3 palette tokens.

use zydra_types::ColorRgba;

/// Dimension specification modeled after Android `LayoutParams`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutSize {
    MatchParent,
    WrapContent,
    Exact(i32),
}

impl Default for LayoutSize {
    fn default() -> Self {
        Self::WrapContent
    }
}

/// Insets in logical pixels (px).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EdgeInsets {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl EdgeInsets {
    pub const fn zero() -> Self {
        Self {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        }
    }

    pub const fn all(v: i32) -> Self {
        Self {
            left: v,
            top: v,
            right: v,
            bottom: v,
        }
    }

    pub const fn symmetric(horizontal: i32, vertical: i32) -> Self {
        Self {
            left: horizontal,
            top: vertical,
            right: horizontal,
            bottom: vertical,
        }
    }

    pub const fn horizontal(&self) -> i32 {
        self.left + self.right
    }

    pub const fn vertical(&self) -> i32 {
        self.top + self.bottom
    }
}

/// Flex axis for `LinearLayout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Vertical,
    Horizontal,
}

/// Horizontal text alignment inside text widgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

impl Default for TextAlign {
    fn default() -> Self {
        Self::Start
    }
}

/// View visibility state matching Android `View.VISIBLE / INVISIBLE / GONE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Visible,
    Invisible,
    Gone,
}

impl Default for Visibility {
    fn default() -> Self {
        Self::Visible
    }
}

/// Styling and layout attributes attached to a [`crate::ViewNode`].
#[derive(Debug, Clone, PartialEq)]
pub struct ViewStyle {
    pub width: LayoutSize,
    pub height: LayoutSize,
    pub padding: EdgeInsets,
    pub margin: EdgeInsets,
    pub weight: f32,
    pub gap: i32,
    pub background: Option<ColorRgba>,
    pub border_color: Option<ColorRgba>,
    pub border_width: f32,
    pub corner_radius: f32,
    pub text_color: ColorRgba,
    pub font_size: f32,
    pub bold: bool,
    pub visibility: Visibility,
}

impl Default for ViewStyle {
    fn default() -> Self {
        Self {
            width: LayoutSize::WrapContent,
            height: LayoutSize::WrapContent,
            padding: EdgeInsets::zero(),
            margin: EdgeInsets::zero(),
            weight: 0.0,
            gap: 0,
            background: None,
            border_color: None,
            border_width: 0.0,
            corner_radius: 0.0,
            text_color: ThemePalette::android14_dark().on_surface,
            font_size: 32.0,
            bold: false,
            visibility: Visibility::Visible,
        }
    }
}

/// Android 14 Material You inspired color tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemePalette {
    pub background: ColorRgba,
    pub surface: ColorRgba,
    pub surface_container: ColorRgba,
    pub surface_variant: ColorRgba,
    pub primary: ColorRgba,
    pub primary_pressed: ColorRgba,
    pub on_primary: ColorRgba,
    pub on_surface: ColorRgba,
    pub on_surface_muted: ColorRgba,
    pub outline: ColorRgba,
    pub outline_focused: ColorRgba,
    pub accent_pill: ColorRgba,
}

impl ThemePalette {
    pub const fn android14_dark() -> Self {
        Self {
            background: ColorRgba::from_argb(0xFF_0E_11_16),
            surface: ColorRgba::from_argb(0xFF_16_1B_22),
            surface_container: ColorRgba::from_argb(0xFF_1E_25_30),
            surface_variant: ColorRgba::from_argb(0xFF_26_30_3E),
            primary: ColorRgba::from_argb(0xFF_A8_C7_FA),
            primary_pressed: ColorRgba::from_argb(0xFF_7C_AA_F7),
            on_primary: ColorRgba::from_argb(0xFF_06_2E_6F),
            on_surface: ColorRgba::from_argb(0xFF_E6_ED_F3),
            on_surface_muted: ColorRgba::from_argb(0xFF_90_9D_AC),
            outline: ColorRgba::from_argb(0xFF_3B_45_54),
            outline_focused: ColorRgba::from_argb(0xFF_A8_C7_FA),
            accent_pill: ColorRgba::from_argb(0xFF_1F_3A_5F),
        }
    }

    pub const fn android14_light() -> Self {
        Self {
            background: ColorRgba::from_argb(0xFF_F8_F9_FA),
            surface: ColorRgba::from_argb(0xFF_FF_FF_FF),
            surface_container: ColorRgba::from_argb(0xFF_F0_F4_F8),
            surface_variant: ColorRgba::from_argb(0xFF_E2_E8_F0),
            primary: ColorRgba::from_argb(0xFF_1A_73_E8),
            primary_pressed: ColorRgba::from_argb(0xFF_15_57_B0),
            on_primary: ColorRgba::from_argb(0xFF_FF_FF_FF),
            on_surface: ColorRgba::from_argb(0xFF_1F_23_28),
            on_surface_muted: ColorRgba::from_argb(0xFF_57_60_6A),
            outline: ColorRgba::from_argb(0xFF_CB_D5_E1),
            outline_focused: ColorRgba::from_argb(0xFF_1A_73_E8),
            accent_pill: ColorRgba::from_argb(0xFF_D2_E3_FC),
        }
    }
}
