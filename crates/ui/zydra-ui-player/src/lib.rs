//! `zydra-ui-player` — Native macOS 3-pane Interactive Focus Player GPUI view with tactile
//! anodized device stage, collapsible 308px Device Inspector, and collapsible 220px Developer
//! Console supporting both Warm-Alabaster Light and Warm-Obsidian Dark modes.

pub mod i18n;
pub mod stage;
pub mod state;
pub mod terminal;
pub mod view;
pub mod widgets;

pub use i18n::{PlayerCopy, player_copy};
pub use stage::{bounds_to_viewport_rect, stage_screen_size_px};
pub use state::{
    AdbKeyOutcome, AdbShellLine, DeveloperTerminalTab, DeviceDimensions, DeviceIdentityPreset,
    FlatUiTreeRow, GpxReplayState, PlayerAction, PlayerState, PlayerWidgetTab,
    SUPPORTED_APK_EXTENSIONS, TapRipple, ViewportRect, classify_pointer_gesture,
    compute_fitted_screen_rect, flatten_ui_tree, is_supported_apk_path,
    map_keystroke_to_input_event, normalize_point_to_device, normalize_point_unit,
};
pub use view::{FocusPlayerView, PlayerActionHandler};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zydra_theme::{Locale, ResolvedTheme};
    use zydra_types::{
        GpsPoint, HookKind, InputEvent, InstanceMetrics, InstanceProfile, LogEntry, LogLevel,
        ProxyKind, Rect, UiNode,
    };

    fn sample_profile() -> InstanceProfile {
        InstanceProfile::new("Pixel QA", PathBuf::from("/tmp/zyd-player-test"))
    }

    #[test]
    fn widget_and_terminal_tab_switching_bumps_epochs() {
        let mut state = PlayerState::new(sample_profile());
        assert_eq!(state.active_widget_tab, PlayerWidgetTab::Network);
        assert_eq!(state.active_terminal_tab, DeveloperTerminalTab::Logcat);
        assert_eq!(state.widget_tab_epoch, 0);
        assert_eq!(state.terminal_tab_epoch, 0);

        state.select_widget_tab(PlayerWidgetTab::Hooks);
        assert_eq!(state.active_widget_tab, PlayerWidgetTab::Hooks);
        assert_eq!(state.widget_tab_epoch, 1);

        // Selecting the already-active tab is a no-op on epoch
        state.select_widget_tab(PlayerWidgetTab::Hooks);
        assert_eq!(state.widget_tab_epoch, 1);

        state.terminal_expanded = false;
        state.select_terminal_tab(DeveloperTerminalTab::HttpInspector);
        assert_eq!(state.active_terminal_tab, DeveloperTerminalTab::HttpInspector);
        assert_eq!(state.terminal_tab_epoch, 1);
        assert!(state.terminal_expanded);
    }

    #[test]
    fn coordinate_normalization_maps_portrait_landscape_and_letterbox() {
        let portrait = DeviceDimensions {
            width: 1080,
            height: 2400,
            orientation_deg: 0,
        };
        // Exact 9:20 viewport at origin (100, 50)
        let vp = ViewportRect::new(100.0, 50.0, 270.0, 600.0);
        let center = normalize_point_to_device(vp, 235.0, 350.0, portrait).unwrap();
        assert!((center.0 - 540.0).abs() < 0.5);
        assert!((center.1 - 1200.0).abs() < 0.5);

        let top_left = normalize_point_to_device(vp, 100.0, 50.0, portrait).unwrap();
        assert_eq!(top_left, (0.0, 0.0));

        // Outside viewport returns None
        assert!(normalize_point_to_device(vp, 99.0, 50.0, portrait).is_none());
        assert!(normalize_point_to_device(vp, 235.0, 700.0, portrait).is_none());

        // Letterboxed wider container centers the portrait screen horizontally
        let wide_vp = ViewportRect::new(0.0, 0.0, 600.0, 600.0);
        let fitted = compute_fitted_screen_rect(wide_vp, portrait);
        assert!((fitted.width - 270.0).abs() < 0.5);
        assert!((fitted.x - 165.0).abs() < 0.5);
        // Point in left letterbox margin is rejected
        assert!(normalize_point_to_device(wide_vp, 50.0, 300.0, portrait).is_none());
        // Center of wide container maps to center of screen
        let wide_center = normalize_point_to_device(wide_vp, 300.0, 300.0, portrait).unwrap();
        assert!((wide_center.0 - 540.0).abs() < 0.5);
        assert!((wide_center.1 - 1200.0).abs() < 0.5);

        // Landscape rotation (90 deg) swaps logical device width/height -> 2400x1080
        let landscape = DeviceDimensions {
            width: 1080,
            height: 2400,
            orientation_deg: 90,
        };
        assert_eq!(landscape.effective_size(), (2400, 1080));
        let land_vp = ViewportRect::new(0.0, 0.0, 600.0, 270.0);
        let land_center = normalize_point_to_device(land_vp, 300.0, 135.0, landscape).unwrap();
        assert!((land_center.0 - 1200.0).abs() < 0.5);
        assert!((land_center.1 - 540.0).abs() < 0.5);
    }

    #[test]
    fn gesture_classification_and_keystroke_mapping() {
        assert_eq!(
            classify_pointer_gesture((100.0, 200.0), (104.0, 203.0), 40),
            InputEvent::Tap { x: 104.0, y: 203.0 }
        );
        assert_eq!(
            classify_pointer_gesture((100.0, 200.0), (100.0, 600.0), 220),
            InputEvent::Swipe {
                x1: 100.0,
                y1: 200.0,
                x2: 100.0,
                y2: 600.0,
                duration_ms: 220,
            }
        );

        assert_eq!(
            map_keystroke_to_input_event("escape", None, false, false),
            Some(InputEvent::Back)
        );
        assert_eq!(
            map_keystroke_to_input_event("enter", None, false, false),
            Some(InputEvent::Key {
                keycode: 66,
                down: true,
            })
        );
        assert_eq!(
            map_keystroke_to_input_event("a", Some("a"), false, false),
            Some(InputEvent::Text {
                text: "a".to_string()
            })
        );
        // Platform shortcuts (Cmd+C etc.) are not sent as raw Android text
        assert_eq!(
            map_keystroke_to_input_event("c", Some("c"), false, true),
            None
        );
    }

    #[test]
    fn logcat_filtering_by_level_and_query() {
        let mut state = PlayerState::new(sample_profile());
        state.logcat = vec![
            LogEntry {
                timestamp_ms: 1,
                level: LogLevel::Debug,
                tag: "ActivityManager".into(),
                pid: 100,
                tid: 100,
                message: "Start proc com.example".into(),
            },
            LogEntry {
                timestamp_ms: 2,
                level: LogLevel::Warn,
                tag: "OkHttp".into(),
                pid: 101,
                tid: 102,
                message: "Certificate pin warning".into(),
            },
            LogEntry {
                timestamp_ms: 3,
                level: LogLevel::Error,
                tag: "ZydraDex".into(),
                pid: 101,
                tid: 103,
                message: "NullPointerException in LoginActivity".into(),
            },
        ];

        assert_eq!(state.filtered_logcat().len(), 3);

        state.logcat_min_level = LogLevel::Warn;
        assert_eq!(state.filtered_logcat().len(), 2);

        state.logcat_query = "okhttp".into();
        let matches = state.filtered_logcat();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].tag, "OkHttp");
    }

    #[test]
    fn widget_state_updates_network_gps_identity_hooks_and_ui_tree() {
        let mut state = PlayerState::new(sample_profile());

        // Network & Proxy
        let net = state.set_proxy_kind(ProxyKind::Socks5);
        assert_eq!(net.proxy_kind, ProxyKind::Socks5);
        assert_eq!(net.proxy_port, Some(1080));
        assert!(state.toggle_mitm().mitm_enabled);
        assert!(state.toggle_ssl_pinning_bypass().ssl_pinning_bypass);
        assert!(state.toggle_offline().offline);
        assert_eq!(state.set_latency_ms(350).latency_ms, 350);

        // GPS + GPX replay + Sensors
        let tokyo = state.set_gps(GpsPoint {
            latitude: 35.6762,
            longitude: 139.6503,
            ..Default::default()
        });
        assert!((tokyo.latitude - 35.6762).abs() < 1e-4);
        state.gpx_replay.load_demo_route();
        assert_eq!(state.gpx_replay.waypoints.len(), 4);
        let wp = state.step_gpx_replay().expect("waypoint");
        assert!((wp.latitude - 37.7955).abs() < 1e-4);
        assert_eq!(state.set_battery_level(42).battery_level, 42);
        assert!(!state.toggle_battery_charging().battery_charging);
        assert_eq!(state.cycle_orientation(), 90);

        // Identity presets
        let s24 = state.apply_identity_preset(DeviceIdentityPreset::GalaxyS24Ultra);
        assert_eq!(s24.model, "SM-S928B");
        assert_eq!(s24.screen_width, 1440);

        // Hooks & virtual su
        assert!(state.toggle_privileged_mode());
        let hook = state.add_preset_hook("okhttp3.CertificatePinner", "check", HookKind::SslPinningBypass);
        assert_eq!(state.hooks.len(), 1);
        assert_eq!(state.toggle_hook_enabled(&hook.id), Some(false));
        assert!(state.remove_hook(&hook.id));
        assert!(state.hooks.is_empty());

        // UI Tree flatten
        let tree = UiNode {
            index: 0,
            class_name: "android.widget.FrameLayout".into(),
            package: "com.demo".into(),
            resource_id: String::new(),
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
                package: "com.demo".into(),
                resource_id: "com.demo:id/pay".into(),
                text: "Pay Now".into(),
                content_desc: String::new(),
                bounds: Rect::new(100, 1000, 980, 1120),
                clickable: true,
                enabled: true,
                focused: false,
                scrollable: false,
                checked: false,
                children: vec![],
            }],
        };
        let rows = flatten_ui_tree(&tree);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].class_short, "Button");
        assert_eq!(rows[1].center(), (540.0, 1060.0));
    }

    #[test]
    fn theme_inspector_console_and_back_button_controls() {
        let mut state = PlayerState::new(sample_profile());
        // Native 3-pane defaults
        assert_eq!(state.theme, ResolvedTheme::Dark);
        assert!(state.inspector_open);
        assert!(!state.terminal_expanded);
        assert!(!state.show_back_button);
        assert_eq!(state.inspector_epoch, 0);
        assert_eq!(state.console_epoch, 0);

        // Theme switching between Warm-Obsidian Dark and Warm-Alabaster Light
        state.set_theme(ResolvedTheme::Light);
        assert_eq!(state.theme, ResolvedTheme::Light);
        assert!(!state.theme.palette().is_dark());
        state.set_theme(ResolvedTheme::Dark);
        assert_eq!(state.theme, ResolvedTheme::Dark);
        assert!(state.theme.palette().is_dark());

        // Inspector toggle bumps animation epoch only when opening from closed
        state.set_inspector_open(false);
        assert!(!state.inspector_open);
        assert_eq!(state.inspector_epoch, 0);
        state.set_inspector_open(true);
        assert!(state.inspector_open);
        assert_eq!(state.inspector_epoch, 1);
        state.set_inspector_open(true);
        assert_eq!(state.inspector_epoch, 1);

        // Console toggle maps cleanly to terminal_expanded and bumps epoch on open
        state.set_console_open(true);
        assert!(state.terminal_expanded);
        assert_eq!(state.console_epoch, 1);
        state.set_console_open(true);
        assert_eq!(state.console_epoch, 1);
        state.set_console_open(false);
        assert!(!state.terminal_expanded);
        assert_eq!(state.console_epoch, 1);

        // Pop-out back button control
        state.set_show_back_button(true);
        assert!(state.show_back_button);
        state.set_show_back_button(false);
        assert!(!state.show_back_button);

        // Virtual keyboard, shift, volume, and PNG frame deduplication
        assert!(!state.virtual_keyboard_open);
        assert!(state.toggle_virtual_keyboard());
        assert!(state.virtual_keyboard_open);
        assert!(!state.virtual_shift_active);
        assert!(state.toggle_virtual_shift());
        assert_eq!(state.volume_level, 70);
        assert_eq!(state.adjust_volume(50), 100);
        assert_eq!(state.adjust_volume(-120), 0);

        let sample_png = vec![137u8, 80, 78, 71, 13, 10, 26, 10];
        assert!(state.set_frame_png(sample_png.clone()));
        assert!(!state.set_frame_png(sample_png));
        assert!(state.set_frame_png(vec![137u8, 80, 78, 71, 0, 0, 0, 1]));
    }

    #[test]
    fn ram_history_tracks_rolling_samples_and_ratio() {
        let mut profile = sample_profile();
        profile.limits.max_ram_mb = 400;
        let mut state = PlayerState::new(profile);

        assert!(state.ram_history.is_empty());
        assert_eq!(state.sparkline_samples().len(), 2);
        assert_eq!(state.ram_usage_ratio(), 0.0);

        state.record_metrics(InstanceMetrics {
            rss_mb: 100.0,
            fps: 60.0,
            boot_ms: 420,
            ..Default::default()
        });
        assert_eq!(state.ram_history, vec![100.0]);
        assert!((state.ram_usage_ratio() - 0.25).abs() < 1e-4);
        assert_eq!(state.sparkline_samples(), vec![100.0, 100.0]);

        // Sanitize non-finite / negative values gracefully
        state.push_ram_sample(f32::NAN);
        state.push_ram_sample(-12.5);
        assert_eq!(state.ram_history, vec![100.0, 0.0, 0.0]);

        // Rolling history stays strictly bounded by RAM_HISTORY_MAX_SAMPLES
        for i in 0..(PlayerState::RAM_HISTORY_MAX_SAMPLES + 10) {
            state.record_metrics(InstanceMetrics {
                rss_mb: 120.0 + i as f64,
                ..Default::default()
            });
        }
        assert_eq!(state.ram_history.len(), PlayerState::RAM_HISTORY_MAX_SAMPLES);
        let expected_last = 120.0 + (PlayerState::RAM_HISTORY_MAX_SAMPLES + 9) as f32;
        assert_eq!(state.ram_history.last().copied(), Some(expected_last));
        assert_eq!(state.sparkline_samples().len(), PlayerState::RAM_HISTORY_MAX_SAMPLES);

        // Ratio clamps cleanly at 1.0 even if RSS exceeds soft limit
        state.record_metrics(InstanceMetrics {
            rss_mb: 600.0,
            ..Default::default()
        });
        assert_eq!(state.ram_usage_ratio(), 1.0);
    }

    #[test]
    fn adb_command_submission_and_apk_drop_filtering() {
        let mut state = PlayerState::new(sample_profile());
        assert_eq!(state.submit_adb_command("   "), None);
        assert_eq!(
            state.submit_adb_command("  wm size  "),
            Some("wm size".to_string())
        );
        assert!(state.adb_history.last().unwrap().is_command);
        assert_eq!(state.adb_history.last().unwrap().text, "wm size");

        let dropped = vec![
            PathBuf::from("/tmp/app.apk"),
            PathBuf::from("/tmp/readme.txt"),
            PathBuf::from("/tmp/bundle.XAPK"),
        ];
        let accepted = state.handle_dropped_apks(&dropped);
        assert_eq!(accepted.len(), 2);
        assert!(state.last_notice.as_deref().unwrap().contains("Installing 2 APK"));

        let rejected = state.handle_dropped_apks(&[PathBuf::from("/tmp/notes.md")]);
        assert!(rejected.is_empty());
        assert!(state.last_notice.as_deref().unwrap().contains("Ignored drop"));
    }

    #[test]
    fn set_locale_switches_across_all_six_locales() {
        // Compile-time check that FocusPlayerView exposes the exact `set_locale` signature.
        let _: fn(&mut FocusPlayerView, Locale, &mut gpui::Context<FocusPlayerView>) =
            FocusPlayerView::set_locale;

        let mut state = PlayerState::new(sample_profile());
        assert_eq!(state.locale, Locale::En);

        for loc in Locale::ALL {
            state.set_locale(loc);
            assert_eq!(state.locale, loc);

            let t = state.strings();
            assert!(!t.nav_fleet.is_empty());
            assert!(!t.btn_back.is_empty());
            assert!(!t.btn_home.is_empty());
            assert!(!t.btn_rotate.is_empty());
            assert!(!t.btn_screenshot.is_empty());
            assert!(!t.btn_record.is_empty());
            assert!(!t.btn_stop_rec.is_empty());
            assert!(!t.btn_headless.is_empty());
            assert!(!t.btn_attach_ui.is_empty());
            assert!(!t.btn_pop_out.is_empty());
            assert!(!t.status_console.is_empty());
            assert!(!t.btn_clear.is_empty());
            assert!(!t.btn_refresh.is_empty());
            assert!(!t.btn_delete.is_empty());
            assert!(!t.btn_close.is_empty());
            assert!(!t.adb_input_placeholder.is_empty());
            assert!(!t.stage_drop_apk_hint.is_empty());

            for tab in PlayerWidgetTab::ALL {
                assert!(!tab.localized_label(t).is_empty());
            }
            for tab in DeveloperTerminalTab::ALL {
                assert!(!tab.localized_label(t).is_empty());
            }

            let pc = player_copy(loc);
            for field in pc.all_fields() {
                assert!(!field.is_empty(), "empty PlayerCopy field for {loc:?}");
            }
        }

        // Verify distinct localized strings across all 6 languages
        state.set_locale(Locale::En);
        assert_eq!(PlayerWidgetTab::Network.localized_label(state.strings()), "Network");
        assert_eq!(state.strings().btn_screenshot, "Screenshot");

        state.set_locale(Locale::Vi);
        assert_eq!(PlayerWidgetTab::Network.localized_label(state.strings()), "Mạng");
        assert_eq!(state.strings().btn_screenshot, "Chụp ảnh");
        assert_eq!(state.strings().btn_refresh, "Làm mới");

        state.set_locale(Locale::ZhCn);
        assert_eq!(PlayerWidgetTab::Network.localized_label(state.strings()), "网络");
        assert_eq!(state.strings().btn_screenshot, "截屏");

        state.set_locale(Locale::Ja);
        assert_eq!(
            PlayerWidgetTab::Network.localized_label(state.strings()),
            "ネットワーク"
        );
        assert_eq!(state.strings().btn_screenshot, "スクショ");

        state.set_locale(Locale::Ko);
        assert_eq!(PlayerWidgetTab::Network.localized_label(state.strings()), "네트워크");
        assert_eq!(state.strings().btn_screenshot, "스크린샷");

        state.set_locale(Locale::Es);
        assert_eq!(PlayerWidgetTab::Network.localized_label(state.strings()), "Red");
        assert_eq!(state.strings().btn_screenshot, "Captura");
    }

    #[test]
    fn adb_input_keystroke_handles_typing_backspace_cmd_backspace_escape_and_enter() {
        let mut state = PlayerState::new(sample_profile());

        assert_eq!(
            state.apply_adb_input_keystroke("w", Some("w"), false, false),
            AdbKeyOutcome::Updated
        );
        assert_eq!(
            state.apply_adb_input_keystroke("m", Some("m"), false, false),
            AdbKeyOutcome::Updated
        );
        assert_eq!(
            state.apply_adb_input_keystroke("space", Some(" "), false, false),
            AdbKeyOutcome::Updated
        );
        assert_eq!(
            state.apply_adb_input_keystroke("s", Some("s"), false, false),
            AdbKeyOutcome::Updated
        );
        assert_eq!(state.adb_input, "wm s");

        // Regular Backspace deletes one character
        assert_eq!(
            state.apply_adb_input_keystroke("backspace", None, false, false),
            AdbKeyOutcome::Updated
        );
        assert_eq!(state.adb_input, "wm ");

        // Cmd+Backspace clears the entire line cleanly
        assert_eq!(
            state.apply_adb_input_keystroke("backspace", None, false, true),
            AdbKeyOutcome::Updated
        );
        assert!(state.adb_input.is_empty());

        // Backspace on empty line is a no-op
        assert_eq!(
            state.apply_adb_input_keystroke("backspace", None, false, true),
            AdbKeyOutcome::Ignored
        );

        // Cmd shortcuts like Cmd+C are ignored (not typed)
        assert_eq!(
            state.apply_adb_input_keystroke("c", Some("c"), false, true),
            AdbKeyOutcome::Ignored
        );
        assert!(state.adb_input.is_empty());

        // Type and clear with Escape
        state.apply_adb_input_keystroke("g", Some("g"), false, false);
        state.apply_adb_input_keystroke("p", Some("p"), false, false);
        assert_eq!(
            state.apply_adb_input_keystroke("escape", None, false, false),
            AdbKeyOutcome::Updated
        );
        assert!(state.adb_input.is_empty());

        // Type and submit with Enter
        for ch in ["p", "m", " ", "l", "s"] {
            state.apply_adb_input_keystroke(ch, Some(ch), false, false);
        }
        assert_eq!(
            state.apply_adb_input_keystroke("enter", None, false, false),
            AdbKeyOutcome::Submit("pm ls".to_string())
        );
        assert!(state.adb_input.is_empty());
        assert_eq!(state.adb_history.last().unwrap().text, "pm ls");
    }
}
