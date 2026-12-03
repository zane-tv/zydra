//! Integration between Zydra's Warm-Alabaster (Light) & Warm-Obsidian (Dark) desktop themes
//! and `gpui-component` (`0.5.1`).

use crate::palette::{ResolvedTheme, ZydraPalette};
use crate::tokens::{ZydraColors, ZydraFonts, ZydraRadii};
use gpui::{App, px};
use gpui_component::{Theme, ThemeColor, ThemeMode};

/// Construct `gpui_component::ThemeColor` for a resolved Light or Dark theme.
pub fn zydra_theme_colors_for(mode: ResolvedTheme) -> ThemeColor {
    let p = ZydraPalette::for_mode(mode);

    ThemeColor {
        accent: p.badge_bg,
        accent_foreground: p.text_primary,
        accordion: p.surface_bg,
        accordion_hover: p.surface_hover,
        background: p.canvas_bg,
        border: p.border,
        group_box: p.surface_bg,
        group_box_foreground: p.text_primary,
        caret: p.coral,
        chart_1: p.text_primary,
        chart_2: p.coral,
        chart_3: p.text_secondary,
        chart_4: p.text_muted,
        chart_5: p.border_strong,
        danger: p.ember,
        danger_active: p.ember.opacity(0.85),
        danger_foreground: p.primary_fg,
        danger_hover: p.ember.opacity(0.92),
        description_list_label: p.surface_bg,
        description_list_label_foreground: p.text_secondary,
        drag_border: p.coral,
        drop_target: p.coral_soft,
        foreground: p.text_primary,
        info: p.badge_bg,
        info_active: p.surface_active,
        info_foreground: p.text_primary,
        info_hover: p.surface_hover,
        input: p.border,
        link: p.text_primary,
        link_active: p.coral,
        link_hover: p.text_secondary,
        list: p.canvas_bg,
        list_active: p.surface_active,
        list_active_border: p.border_strong,
        list_even: p.surface_bg,
        list_head: p.surface_bg,
        list_hover: p.surface_hover,
        muted: p.surface_bg,
        muted_foreground: p.text_secondary,
        popover: p.modal_bg,
        popover_foreground: p.text_primary,
        primary: p.primary_fill,
        primary_active: p.primary_fill_active,
        primary_foreground: p.primary_fg,
        primary_hover: p.primary_fill_hover,
        progress_bar: p.coral,
        ring: p.border_strong,
        scrollbar: p.canvas_bg,
        scrollbar_thumb: p.border_strong,
        scrollbar_thumb_hover: p.text_muted,
        secondary: p.surface_bg,
        secondary_active: p.surface_active,
        secondary_foreground: p.text_primary,
        secondary_hover: p.surface_hover,
        selection: p.coral_soft,
        sidebar: p.sidebar_bg,
        sidebar_accent: p.surface_active,
        sidebar_accent_foreground: p.text_primary,
        sidebar_border: p.border,
        sidebar_foreground: p.text_primary,
        sidebar_primary: p.primary_fill,
        sidebar_primary_foreground: p.primary_fg,
        skeleton: p.surface_elevated,
        slider_bar: p.coral,
        slider_thumb: p.primary_fill,
        success: p.sprout,
        success_foreground: p.primary_fg,
        success_hover: p.sprout.opacity(0.92),
        success_active: p.sprout.opacity(0.85),
        bullish: p.sprout,
        bearish: p.ember,
        switch: p.border_strong,
        switch_thumb: p.canvas_bg,
        tab: ZydraColors::transparent(),
        tab_active: p.surface_active,
        tab_active_foreground: p.text_primary,
        tab_bar: p.titlebar_bg,
        tab_bar_segmented: p.surface_bg,
        tab_foreground: p.text_secondary,
        table: p.canvas_bg,
        table_active: p.surface_active,
        table_active_border: p.border_strong,
        table_even: p.surface_bg,
        table_head: p.sidebar_bg,
        table_head_foreground: p.text_muted,
        table_hover: p.surface_hover,
        table_row_border: p.border_subtle,
        title_bar: p.titlebar_bg,
        title_bar_border: p.border,
        tiles: p.surface_bg,
        warning: p.sunbeam,
        warning_active: p.sunbeam.opacity(0.85),
        warning_hover: p.sunbeam.opacity(0.92),
        warning_foreground: p.text_primary,
        overlay: p.overlay_scrim,
        window_border: p.border,
        red: p.ember,
        red_light: p.ember.opacity(0.18),
        green: p.sprout,
        green_light: p.sprout.opacity(0.18),
        blue: p.code_key,
        blue_light: p.surface_elevated,
        yellow: p.sunbeam,
        yellow_light: p.badge_bg,
        magenta: p.coral,
        magenta_light: p.coral_soft,
        cyan: p.text_secondary,
        cyan_light: p.surface_elevated,
    }
}

/// Legacy `DESIGN.md` light `ThemeColor` accessor.
pub fn zydra_theme_colors() -> ThemeColor {
    zydra_theme_colors_for(ResolvedTheme::Light)
}

/// Apply Zydra's Warm-Alabaster (Light) or Warm-Obsidian (Dark) theme globally to `gpui-component`.
pub fn apply_zydra_theme_mode(cx: &mut App, mode: ResolvedTheme) {
    let colors = zydra_theme_colors_for(mode);
    if !cx.has_global::<Theme>() {
        cx.set_global(Theme::from(&colors));
    }

    let theme = Theme::global_mut(cx);
    theme.mode = match mode {
        ResolvedTheme::Light => ThemeMode::Light,
        ResolvedTheme::Dark => ThemeMode::Dark,
    };
    theme.colors = colors;
    theme.font_family = ZydraFonts::system_ui_fallback();
    theme.font_size = px(13.0);
    theme.mono_font_family = ZydraFonts::system_mono_fallback();
    theme.mono_font_size = px(11.5);
    theme.radius = ZydraRadii::input();
    theme.radius_lg = px(10.0);
    theme.shadow = false;
    theme.tile_shadow = false;
    theme.tile_radius = px(10.0);
    theme.tile_grid_size = px(4.0);
}

/// Apply Zydra's Light theme globally (convenience wrapper).
pub fn apply_zydra_theme(cx: &mut App) {
    apply_zydra_theme_mode(cx, ResolvedTheme::Light);
}
