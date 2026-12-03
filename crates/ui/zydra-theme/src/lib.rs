//! `zydra-theme` — Zydra Signature Light (`Warm-Alabaster`) & Dark (`Warm-Obsidian`) desktop
//! theme system, macOS appearance sync, GPUI motion curves, `gpui-component` integration,
//! and native desktop UI primitives.

pub mod charts;
pub mod gpui_theme;
pub mod i18n;
pub mod motion;
pub mod palette;
pub mod primitives;
pub mod tokens;

pub use charts::{
    capsule_histogram_canvas, circular_arrow_button, dot_matrix_timeline_canvas,
    radial_ring_gauge_canvas, wave_sparkline_canvas,
};

pub use gpui_theme::{apply_zydra_theme, apply_zydra_theme_mode, zydra_theme_colors, zydra_theme_colors_for};
pub use i18n::{Locale, LocalePreference, Strings, detect_system_locale};
pub use motion::{
    ZydraMotion, caret_blink_animation, command_palette_animation, desktop_panel_animation,
    drawer_transition_animation, dropzone_pulse_animation, ease_in_out_cubic, ease_out_cubic,
    ease_out_quint, entrance_animation, lerp, progress_animation, pulse_wave, ripple_animation,
    spring_settle, stagger_progress, staggered_duration, status_pulse_animation,
};
pub use palette::{ResolvedTheme, ThemePreference, UiPreferences, ZydraPalette};
pub use primitives::{
    ambient_coral_orb, blinking_caret, charcoal_mono_tab_pill, charcoal_terminal_frame,
    compact_nav_button, compact_primary_pill, cream_card, desktop_badge, desktop_coral_badge,
    desktop_danger_button, desktop_keycap, desktop_outlined_button, desktop_primary_button,
    desktop_section_label, desktop_segmented_item, desktop_toolbar_button, hairline_input_box,
    mono_tab_pill, nav_link, pill_ghost_button, pill_primary_button, sand_badge_pill,
    spectrum_progress_bar, spectrum_progress_bar_themed, stat_block, status_dot_animated,
    zydra_logo_badge, zydra_logo_mark, zydra_logo_mark_themed,
};
pub use tokens::{ZydraColors, ZydraFonts, ZydraHex, ZydraRadii, ZydraSpacing};

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::WindowAppearance;

    #[test]
    fn exact_design_md_hex_tokens() {
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::jet_ink_rgba()), 0x0a0a0a);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::charcoal_rgba()), 0x151515);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::fog_rgba()), 0x858585);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::pewter_rgba()), 0x9d9d9d);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::steel_rgba()), 0x545454);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::dove_rgba()), 0xd5d9e2);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::cream_rgba()), 0xf9f8f6);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::paper_rgba()), 0xffffff);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::sand_rgba()), 0xf2ede5);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::slate_rgba()), 0x3b3b3b);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::ember_rgba()), 0xff5f57);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::sunbeam_rgba()), 0xffbd2e);
        assert_eq!(ZydraColors::to_hex_u32(ZydraColors::sprout_rgba()), 0x28c840);
    }

    #[test]
    fn light_and_dark_palettes_have_high_contrast_and_distinct_surfaces() {
        let light = ZydraPalette::light();
        let dark = ZydraPalette::dark();
        assert!(!light.is_dark());
        assert!(dark.is_dark());

        let light_contrast =
            ZydraColors::contrast_ratio(light.text_primary.to_rgb(), light.canvas_bg.to_rgb());
        let dark_contrast =
            ZydraColors::contrast_ratio(dark.text_primary.to_rgb(), dark.canvas_bg.to_rgb());
        assert!(light_contrast > 15.0, "light contrast {light_contrast}");
        assert!(dark_contrast > 15.0, "dark contrast {dark_contrast}");

        let light_tc = zydra_theme_colors_for(ResolvedTheme::Light);
        let dark_tc = zydra_theme_colors_for(ResolvedTheme::Dark);
        assert_ne!(
            ZydraColors::to_hex_u32(light_tc.background.to_rgb()),
            ZydraColors::to_hex_u32(dark_tc.background.to_rgb())
        );
    }

    #[test]
    fn theme_preference_resolution_and_ui_json_roundtrip() {
        assert_eq!(
            ThemePreference::System.resolve(WindowAppearance::Dark),
            ResolvedTheme::Dark
        );
        assert_eq!(
            ThemePreference::System.resolve(WindowAppearance::Light),
            ResolvedTheme::Light
        );
        assert_eq!(
            ThemePreference::Dark.resolve(WindowAppearance::Light),
            ResolvedTheme::Dark
        );
        assert_eq!(
            ThemePreference::Light.resolve(WindowAppearance::Dark),
            ResolvedTheme::Light
        );
        assert_eq!(ThemePreference::System.cycle(), ThemePreference::Light);
        assert_eq!(ThemePreference::Light.cycle(), ThemePreference::Dark);
        assert_eq!(ThemePreference::Dark.cycle(), ThemePreference::System);

        let prefs = UiPreferences {
            theme: ThemePreference::Dark,
            locale: LocalePreference::Vi,
            sidebar_open: false,
            inspector_open: true,
            console_open: true,
            fleet_table_mode: false,
            default_ram_cap_mb: 512,
            default_gc_heap_mb: 256,
            default_preset: "Pixel 8 Pro".to_string(),
            sandbox_seatbelt_enabled: true,
            lazy_headless_render: false,
            api_port: 8888,
            api_bearer_token: "secret-tok".to_string(),
            adb_port: 5038,
            default_proxy_url: "socks5://127.0.0.1:1080".to_string(),
            default_mitm_enabled: true,
            default_ssl_bypass: true,
        };
        let encoded = prefs.to_json();
        let decoded = UiPreferences::parse_json(&encoded);
        assert_eq!(decoded, prefs);

        for loc in Locale::ALL {
            let s = loc.strings();
            assert!(!s.settings_title.is_empty());
            assert!(!s.nav_fleet.is_empty());
            assert!(!s.api_check_mcp.is_empty());
        }
    }

    #[test]
    fn binary_radii_and_motion_bounds() {
        assert_eq!(f32::from(ZydraRadii::pill()), 9999.0);
        assert_eq!(f32::from(ZydraRadii::card()), 16.0);
        for i in 0..=100 {
            let t = i as f32 / 100.0;
            for v in [
                ease_out_cubic(t),
                ease_out_quint(t),
                ease_in_out_cubic(t),
                spring_settle(t),
                pulse_wave(t),
                stagger_progress(t, 4),
            ] {
                assert!((0.0..=1.0).contains(&v));
            }
        }
    }
}
