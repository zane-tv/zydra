//! `zydra-ui-fleet` — Native macOS desktop Fleet Workspace (OrbStack + Linear + VYRA Telemetry
//! Bento) supporting both Warm-Alabaster Light and Warm-Obsidian Dark modes for managing 10–20
//! concurrent native ARM64 Android instances on Apple Silicon.

pub mod canvas_widgets;
pub mod state;
pub mod view;

pub use canvas_widgets::{
    device_card_preview, device_card_preview_themed, sparkline_canvas, sparkline_canvas_themed,
    status_accent_color, status_accent_color_themed,
};
pub use state::{
    EVENT_TIMELINE_BUCKETS, FleetAction, FleetFilter, FleetInstanceItem, FleetNavTab, FleetState,
    FleetViewMode, MAX_EVENT_BUCKET_LEVEL, RamBudgetSeverity, SUPPORTED_APK_EXTENSIONS,
    SnippetLanguage, is_supported_apk_path, partition_dropped_apk_paths,
};
pub use view::{FleetActionHandler, FleetWorkspaceView};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zydra_theme::{Locale, ResolvedTheme};
    use zydra_types::{InstanceId, InstanceMetrics, InstanceProfile, InstanceStatus};

    fn make_instance(
        id: &str,
        name: &str,
        status: InstanceStatus,
        rss_mb: f64,
        boot_ms: u64,
        adb_port: Option<u16>,
    ) -> (InstanceProfile, InstanceMetrics) {
        let mut p = InstanceProfile::new(name, PathBuf::from(format!("/tmp/{id}")));
        p.id = InstanceId::from(id);
        p.status = status;
        p.adb_port = adb_port;
        let m = InstanceMetrics {
            rss_mb,
            boot_ms,
            fps: if matches!(status, InstanceStatus::Running) {
                60.0
            } else {
                0.0
            },
            ..Default::default()
        };
        (p, m)
    }

    #[test]
    fn fleet_state_filters_by_status_and_search_query() {
        let mut state = FleetState::new();
        let (p1, m1) = make_instance(
            "zyd-01",
            "Checkout QA",
            InstanceStatus::Running,
            240.0,
            420,
            Some(5555),
        );
        let (p2, m2) = make_instance(
            "zyd-02",
            "Headless CI Worker",
            InstanceStatus::Headless,
            155.0,
            310,
            Some(5557),
        );
        let (p3, m3) =
            make_instance("zyd-03", "Payments Staging", InstanceStatus::Stopped, 0.0, 0, None);

        state.upsert_instance(p1, m1);
        state.upsert_instance(p2, m2);
        state.upsert_instance(p3, m3);

        assert_eq!(state.filtered_instances().len(), 3);
        assert_eq!(state.active_instance_count(), 2);
        assert_eq!(state.avg_boot_time_ms(), 365);

        state.set_filter(FleetFilter::Running);
        assert_eq!(state.filtered_instances().len(), 1);
        assert_eq!(state.filtered_instances()[0].profile.id.as_str(), "zyd-01");

        state.set_filter(FleetFilter::Headless);
        assert_eq!(state.filtered_instances().len(), 1);
        assert_eq!(state.filtered_instances()[0].profile.id.as_str(), "zyd-02");

        state.set_filter(FleetFilter::Stopped);
        assert_eq!(state.filtered_instances().len(), 1);
        assert_eq!(state.filtered_instances()[0].profile.id.as_str(), "zyd-03");

        // Search by port or name across All
        state.set_filter(FleetFilter::All);
        state.set_search_query("5557");
        assert_eq!(state.filtered_instances().len(), 1);
        assert_eq!(state.filtered_instances()[0].profile.name, "Headless CI Worker");

        state.set_search_query("checkout");
        assert_eq!(state.filtered_instances().len(), 1);
        assert_eq!(state.filtered_instances()[0].profile.id.as_str(), "zyd-01");
    }

    #[test]
    fn batch_selection_overrides_visible_fallback() {
        let mut state = FleetState::new();
        for (id, name) in [("zyd-a", "Alpha"), ("zyd-b", "Beta"), ("zyd-c", "Gamma")] {
            let (p, m) = make_instance(id, name, InstanceStatus::Running, 200.0, 400, Some(5555));
            state.upsert_instance(p, m);
        }

        // With empty selection, batch targets all visible filtered instances
        assert_eq!(state.batch_target_ids().len(), 3);

        // Selecting specific instances scopes batch actions strictly to selection
        state.toggle_select(&InstanceId::from("zyd-b"));
        assert_eq!(state.batch_target_ids(), vec![InstanceId::from("zyd-b")]);

        state.select_all_visible();
        assert_eq!(state.selected_ids.len(), 3);

        state.clear_selection();
        assert!(state.selected_ids.is_empty());
    }

    #[test]
    fn ram_budget_warnings_trigger_at_75_and_90_percent() {
        let mut state = FleetState::new();
        state.ram_budget.budget_mb = 10_000;

        state.ram_budget.used_mb = 5_000;
        assert_eq!(state.ram_budget_severity(), RamBudgetSeverity::Normal);
        assert!(state.ram_budget_warning().is_none());

        state.ram_budget.used_mb = 7_600;
        assert_eq!(state.ram_budget_severity(), RamBudgetSeverity::Elevated);
        let warn = state.ram_budget_warning().expect("expected elevated warning");
        assert!(warn.contains("76%"));

        state.ram_budget.used_mb = 9_200;
        assert_eq!(state.ram_budget_severity(), RamBudgetSeverity::Critical);
        let crit = state.ram_budget_warning().expect("expected critical warning");
        assert!(crit.contains("critical"));
    }

    #[test]
    fn apk_drag_and_drop_extension_validation() {
        assert!(is_supported_apk_path(std::path::Path::new("demo.apk")));
        assert!(is_supported_apk_path(std::path::Path::new("bundle.APKS")));
        assert!(is_supported_apk_path(std::path::Path::new("/tmp/game.xapk")));
        assert!(is_supported_apk_path(std::path::Path::new("/tmp/split.ApKm")));
        assert!(!is_supported_apk_path(std::path::Path::new("notes.txt")));
        assert!(!is_supported_apk_path(std::path::Path::new("archive.zip")));
        assert!(!is_supported_apk_path(std::path::Path::new("no_extension")));

        let mut state = FleetState::new();
        let accepted = state.handle_dropped_paths(&[
            PathBuf::from("/Downloads/app.apk"),
            PathBuf::from("/Downloads/readme.md"),
            PathBuf::from("/Downloads/split.xapk"),
        ]);
        assert_eq!(accepted.len(), 2);
        assert!(
            state
                .last_drop_feedback
                .as_deref()
                .unwrap_or_default()
                .contains("Queued 2 package(s); skipped 1")
        );
    }

    #[test]
    fn api_mcp_snippets_include_required_commands() {
        let state = FleetState::new();
        let (_, mcp) = state.snippet_for(SnippetLanguage::ClaudeMcp);
        assert!(mcp.contains("claude mcp add zydra -- zydra mcp"));

        let (_, adb) = state.snippet_for(SnippetLanguage::Adb);
        assert!(adb.contains("adb connect 127.0.0.1:5555"));

        let (_, curl) = state.snippet_for(SnippetLanguage::Curl);
        assert!(curl.contains("curl http://127.0.0.1:7777/v1/instances"));
    }

    #[test]
    fn view_mode_toggles_between_table_and_grid() {
        let mut state = FleetState::new();
        assert_eq!(state.view_mode, FleetViewMode::Table);
        let initial_epoch = state.transition_epoch;

        state.set_view_mode(FleetViewMode::Table);
        assert_eq!(state.transition_epoch, initial_epoch);

        state.set_view_mode(FleetViewMode::Grid);
        assert_eq!(state.view_mode, FleetViewMode::Grid);
        assert_eq!(state.transition_epoch, initial_epoch + 1);

        state.set_view_mode(FleetViewMode::Table);
        assert_eq!(state.view_mode, FleetViewMode::Table);
        assert_eq!(state.transition_epoch, initial_epoch + 2);
    }

    #[test]
    fn theme_defaults_to_dark_and_switches_cleanly() {
        let mut state = FleetState::new();
        assert_eq!(state.theme, ResolvedTheme::Dark);
        assert!(state.theme.palette().is_dark());

        state.set_theme(ResolvedTheme::Light);
        assert_eq!(state.theme, ResolvedTheme::Light);
        assert!(!state.theme.palette().is_dark());

        state.set_theme(ResolvedTheme::Dark);
        assert_eq!(state.theme, ResolvedTheme::Dark);
    }

    #[test]
    fn event_buckets_maintain_28_columns_and_record_telemetry() {
        let mut state = FleetState::new();
        assert_eq!(state.event_buckets.len(), EVENT_TIMELINE_BUCKETS);
        assert!(state.event_buckets.iter().all(|&b| b == 0));

        // Clamping beyond MAX_EVENT_BUCKET_LEVEL (5)
        state.record_activity_level(99);
        assert_eq!(state.event_buckets.len(), EVENT_TIMELINE_BUCKETS);
        assert_eq!(*state.event_buckets.last().unwrap(), MAX_EVENT_BUCKET_LEVEL);

        // Profile sync and telemetry updates push rolling pulses & wave samples
        let (p1, m1) = make_instance(
            "zyd-10",
            "Pixel Live",
            InstanceStatus::Running,
            320.0,
            640,
            Some(5555),
        );
        let (p2, m2) = make_instance(
            "zyd-11",
            "Headless Worker",
            InstanceStatus::Headless,
            180.0,
            410,
            Some(5557),
        );
        state.sync_profiles(vec![p1.clone(), p2.clone()]);
        assert_eq!(state.event_buckets.len(), EVENT_TIMELINE_BUCKETS);
        assert!(*state.event_buckets.last().unwrap() >= 1);

        state.update_metrics(&p1.id, m1);
        state.update_metrics(&p2.id, m2);
        assert_eq!(state.event_buckets.len(), EVENT_TIMELINE_BUCKETS);
        assert!(state.event_buckets.iter().all(|&v| v <= MAX_EVENT_BUCKET_LEVEL));
        assert!(*state.event_buckets.last().unwrap() >= 1);

        assert!((state.avg_ram_mb() - 250.0).abs() < 0.01);

        let (bars, active_slots) = state.active_capsule_bars();
        assert_eq!(bars.len(), 16);
        assert_eq!(active_slots, 2);
        assert!(bars.iter().all(|&h| (0.18..=1.0).contains(&h)));

        let wave = state.fleet_ram_wave_samples();
        assert!(wave.len() >= 3);
    }

    #[test]
    fn locale_defaults_to_english_and_switches_across_all_6_languages() {
        let mut state = FleetState::new();
        assert_eq!(state.locale, Locale::En);

        assert_eq!(Locale::ALL.len(), 6);

        let mut seen_fleet_titles = std::collections::HashSet::new();
        let mut seen_mcp_checks = std::collections::HashSet::new();

        for loc in Locale::ALL {
            state.set_locale(loc);
            assert_eq!(state.locale, loc);

            let t = state.locale.strings();
            assert!(!t.bento_active_fleet.is_empty());
            assert!(!t.bento_active_sub.is_empty());
            assert!(!t.bento_avg_mem_boot.is_empty());
            assert!(!t.bento_budget_sub.is_empty());
            assert!(!t.bento_host_ram.is_empty());
            assert!(!t.bento_max_slots.is_empty());
            assert!(!t.bento_quick_launch.is_empty());
            assert!(!t.bento_drop_apk_title.is_empty());
            assert!(!t.bento_fleet_pulse.is_empty());
            assert!(!t.search_instances_placeholder.is_empty());
            assert!(!t.batch_start_all.is_empty());
            assert!(!t.batch_stop_all.is_empty());
            assert!(!t.col_instance.is_empty());
            assert!(!t.col_status.is_empty());
            assert!(!t.col_device_api.is_empty());
            assert!(!t.col_memory.is_empty());
            assert!(!t.col_boot.is_empty());
            assert!(!t.col_adb.is_empty());
            assert!(!t.col_actions.is_empty());
            assert!(!t.empty_fleet_title.is_empty());
            assert!(!t.empty_fleet_desc.is_empty());
            assert!(!t.apps_title.is_empty());
            assert!(!t.apps_empty.is_empty());
            assert!(!t.apps_drop_hint.is_empty());
            assert!(!t.api_endpoints_heading.is_empty());
            assert!(!t.api_control_plane_heading.is_empty());
            assert!(!t.api_check_mcp.is_empty());
            assert!(!t.api_check_adb.is_empty());
            assert!(!t.api_check_leases.is_empty());
            assert!(!t.api_check_uiautomator.is_empty());
            assert!(!t.api_snippets_heading.is_empty());
            assert!(!t.btn_copy.is_empty());
            assert!(!t.btn_copied.is_empty());

            for filter in FleetFilter::ALL {
                assert!(!filter.localized_label(t).is_empty());
            }
            for mode in FleetViewMode::ALL {
                assert!(!mode.localized_label(t).is_empty());
            }
            for tab in FleetNavTab::ALL {
                assert!(!tab.localized_label(t).is_empty());
            }

            seen_fleet_titles.insert(t.bento_active_fleet);
            seen_mcp_checks.insert(t.api_check_mcp);
        }

        // Every one of the 6 languages provides distinct localized Fleet & Control Plane copy
        assert_eq!(seen_fleet_titles.len(), 6);
        assert_eq!(seen_mcp_checks.len(), 6);
    }
}
