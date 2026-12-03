//! Native macOS 3-Pane OrbStack/Linear Desktop Shell (`ZydraShellView`):
//! - Custom 42px Unified App Bar (transparent macOS titlebar + 78px traffic-light clearance)
//! - Left 236px Live Instances Sidebar (`⌘\`)
//! - Center Edge-to-Edge Stage (`FleetWorkspaceView` Table/Grid + VYRA Bento OR `FocusPlayerView`)
//! - Right 300px Collapsible Inspector (`⌘I`) & Bottom 220px Collapsible Console (`⌘J`)
//! - Bottom 26px Native Status Bar (`zydrad`, RAM gauge, ADB/REST/MCP, Theme switch)
//! - Centered `⌘K` Command Palette & Warm-Alabaster / Warm-Obsidian Light & Dark Theme Sync

use crate::bridge::{BridgeCommand, BridgeEvent, ControllerBridge, ToastKind};
use crate::command_palette::{
    CommandPaletteState, PaletteCommand, PaletteKeyOutcome, render_command_palette,
};
use crate::create_modal::{
    CreateInstanceModalState, CreateModalCallbacks, ModalKeyOutcome, render_create_instance_modal,
};
use crate::player_window::open_pop_out_player_window;
use crate::settings_modal::{
    SettingsAction, SettingsKeyResult, SettingsModalState, SettingsTab, handle_settings_key_down,
    render_settings_modal,
};
use crate::toast::{TOAST_AUTO_DISMISS_DURATION, ToastMessage, render_toast_banner};
use gpui::{
    AnimationExt, App, AppContext, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    PathPromptOptions, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    WindowControlArea, div, px,
};
use std::collections::HashSet;
use std::sync::Arc;
use zydra_device::DevicePreset;
use zydra_proto::default_home_dir;
use zydra_theme::{
    Locale, LocalePreference, ResolvedTheme, ThemePreference, UiPreferences, ZydraColors,
    ZydraFonts, ZydraPalette, apply_zydra_theme_mode, desktop_badge, desktop_coral_badge,
    desktop_keycap, desktop_outlined_button, desktop_panel_animation, desktop_primary_button,
    desktop_section_label, desktop_segmented_item, desktop_toolbar_button,
    radial_ring_gauge_canvas, spectrum_progress_bar_themed, status_dot_animated, zydra_logo_badge,
};
use zydra_types::{InstanceId, InstanceProfile, InstanceStatus};
use zydra_ui_fleet::{
    FleetAction, FleetNavTab, FleetState, FleetViewMode, FleetWorkspaceView,
    partition_dropped_apk_paths,
};
use zydra_ui_player::{FocusPlayerView, PlayerAction};

struct ActivePlayer {
    instance_id: InstanceId,
    view: Entity<FocusPlayerView>,
    logcat_cleared_after_ms: Option<i64>,
    http_cleared_after_ms: Option<i64>,
}

/// Root native macOS GPUI desktop shell.
pub struct ZydraShellView {
    bridge: Arc<ControllerBridge>,
    window_token: u64,
    prefs: UiPreferences,
    resolved_theme: ResolvedTheme,
    resolved_locale: Locale,
    fleet_view: Entity<FleetWorkspaceView>,
    active_player: Option<ActivePlayer>,
    create_modal: Option<CreateInstanceModalState>,
    command_palette: Option<CommandPaletteState>,
    settings_modal: Option<SettingsModalState>,
    modal_input_focus: FocusHandle,
    palette_focus: FocusHandle,
    settings_focus: FocusHandle,
    focus_handle: FocusHandle,
    toast: Option<ToastMessage>,
    toast_counter: u64,
    pending_initial_view: Option<String>,
}

impl ZydraShellView {
    pub fn new(
        bridge: Arc<ControllerBridge>,
        prefs: UiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let window_token = bridge.alloc_window_token();
        let resolved_theme = prefs.theme.resolve(window.appearance());
        let resolved_locale = prefs.locale.resolve();
        let initial_view_mode = if prefs.fleet_table_mode {
            FleetViewMode::Table
        } else {
            FleetViewMode::Grid
        };
        let self_weak = cx.weak_entity();

        let fleet_view = cx.new(|cx| {
            let mut state = FleetState::new();
            state.theme = resolved_theme;
            state.locale = resolved_locale;
            state.view_mode = initial_view_mode;
            FleetWorkspaceView::new(state, cx).on_action(move |action, window, cx| {
                // Defer out of FleetWorkspaceView's click listener lease to prevent GPUI re-entrancy.
                let self_weak = self_weak.clone();
                window.defer(cx, move |window, cx| {
                    let _ = self_weak.update(cx, |this, cx| {
                        this.handle_fleet_action(action, window, cx);
                    });
                });
            })
        });

        // Observe macOS System Light/Dark transitions dynamically when in `ThemePreference::System`.
        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_resolved_theme(window, cx);
        })
        .detach();

        let mut rx = bridge.subscribe();
        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.recv().await {
                let alive = this
                    .update(cx, |view, cx| {
                        view.handle_bridge_event(event, cx);
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        let startup_summary = bridge.backend_mode().summary_label();
        bridge.dispatch(BridgeCommand::RefreshAll);

        let mut shell = Self {
            bridge,
            window_token,
            prefs,
            resolved_theme,
            resolved_locale,
            fleet_view,
            active_player: None,
            create_modal: None,
            command_palette: None,
            settings_modal: None,
            modal_input_focus: cx.focus_handle(),
            palette_focus: cx.focus_handle(),
            settings_focus: cx.focus_handle(),
            focus_handle: cx.focus_handle(),
            toast: None,
            toast_counter: 0,
            pending_initial_view: std::env::var("ZYDRA_INITIAL_VIEW").ok(),
        };
        shell.show_toast(ToastKind::Info, startup_summary, None, cx);
        shell
    }

    fn sync_resolved_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        let next = self.prefs.theme.resolve(window.appearance());
        if next != self.resolved_theme {
            self.resolved_theme = next;
            apply_zydra_theme_mode(cx, next);
            self.fleet_view.update(cx, |v, cx| v.set_theme(next, cx));
            if let Some(active) = &self.active_player {
                active.view.update(cx, |v, cx| v.set_theme(next, cx));
            }
            cx.notify();
        }
    }

    fn set_theme_preference(
        &mut self,
        pref: ThemePreference,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.prefs.theme = pref;
        self.prefs.save_default();
        let next = pref.resolve(window.appearance());
        self.resolved_theme = next;
        apply_zydra_theme_mode(cx, next);
        self.fleet_view.update(cx, |v, cx| v.set_theme(next, cx));
        if let Some(active) = &self.active_player {
            active.view.update(cx, |v, cx| v.set_theme(next, cx));
        }
        self.show_toast(
            ToastKind::Info,
            format!("Theme: {} ({})", pref.label(), if next.is_dark() { "Dark" } else { "Light" }),
            None,
            cx,
        );
        cx.notify();
    }

    fn set_locale_preference(&mut self, pref: LocalePreference, cx: &mut Context<Self>) {
        self.prefs.locale = pref;
        self.prefs.save_default();
        let next = pref.resolve();
        self.resolved_locale = next;
        self.fleet_view.update(cx, |v, cx| v.set_locale(next, cx));
        if let Some(active) = &self.active_player {
            active.view.update(cx, |v, cx| v.set_locale(next, cx));
        }
        let t = next.strings();
        self.show_toast(
            ToastKind::Info,
            format!("{}: {}", t.settings_language, next.native_name()),
            None,
            cx,
        );
        cx.notify();
    }

    fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_modal.is_some() {
            self.settings_modal = None;
            window.focus(&self.focus_handle);
        } else {
            self.command_palette = None;
            self.create_modal = None;
            self.settings_modal = Some(SettingsModalState::new(default_home_dir()));
            window.focus(&self.settings_focus);
        }
        cx.notify();
    }

    fn handle_settings_action(
        &mut self,
        action: SettingsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            SettingsAction::SelectTab(tab) => {
                if let Some(modal) = &mut self.settings_modal {
                    modal.active_tab = tab;
                    modal.active_input = None;
                    if tab == SettingsTab::Storage {
                        modal.refresh_storage();
                    }
                }
                cx.notify();
            }
            SettingsAction::FocusInput(field) => {
                if let Some(modal) = &mut self.settings_modal {
                    modal.active_input = Some(field);
                }
                window.focus(&self.settings_focus);
                cx.notify();
            }
            SettingsAction::SetLocale(lp) => {
                self.set_locale_preference(lp, cx);
            }
            SettingsAction::SetTheme(tp) => {
                self.set_theme_preference(tp, window, cx);
            }
            SettingsAction::SetFleetTableMode(table) => {
                self.set_fleet_table_mode(table, cx);
            }
            SettingsAction::ToggleSidebarDefault => {
                self.toggle_sidebar(cx);
            }
            SettingsAction::ToggleInspectorDefault => {
                self.toggle_inspector(cx);
            }
            SettingsAction::ToggleConsoleDefault => {
                self.toggle_console(cx);
            }
            SettingsAction::SetDefaultRamCapMb(mb) => {
                self.prefs.default_ram_cap_mb = mb;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::SetDefaultGcHeapMb(mb) => {
                self.prefs.default_gc_heap_mb = mb;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::SetDefaultPreset(name) => {
                self.prefs.default_preset = name;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::ToggleSeatbelt => {
                self.prefs.sandbox_seatbelt_enabled = !self.prefs.sandbox_seatbelt_enabled;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::ToggleLazyHeadless => {
                self.prefs.lazy_headless_render = !self.prefs.lazy_headless_render;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::RegenerateBearerToken => {
                self.prefs.api_bearer_token = generate_bearer_token();
                self.prefs.save_default();
                self.show_toast(
                    ToastKind::Success,
                    "Generated new API Bearer token".to_string(),
                    None,
                    cx,
                );
                cx.notify();
            }
            SettingsAction::CopyBearerToken => {
                if self.prefs.api_bearer_token.is_empty() {
                    self.show_toast(
                        ToastKind::Info,
                        "Bearer token is empty (open localhost mode)".to_string(),
                        None,
                        cx,
                    );
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.prefs.api_bearer_token.clone(),
                    ));
                    self.show_toast(
                        ToastKind::Success,
                        self.resolved_locale.strings().btn_copied.to_string(),
                        None,
                        cx,
                    );
                }
            }
            SettingsAction::ClearBearerToken => {
                self.prefs.api_bearer_token.clear();
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::ToggleDefaultMitm => {
                self.prefs.default_mitm_enabled = !self.prefs.default_mitm_enabled;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::ToggleDefaultSslBypass => {
                self.prefs.default_ssl_bypass = !self.prefs.default_ssl_bypass;
                self.prefs.save_default();
                cx.notify();
            }
            SettingsAction::ClearPreviewCache => {
                self.fleet_view.update(cx, |v, cx| {
                    for item in &mut v.state_mut().instances {
                        item.frame_image = None;
                    }
                    cx.notify();
                });
                if let Some(active) = &self.active_player {
                    active.view.update(cx, |v, cx| {
                        v.state_mut().frame_image = None;
                        cx.notify();
                    });
                }
                let cache_dir = default_home_dir().join("cache");
                if cache_dir.exists() {
                    let _ = std::fs::remove_dir_all(&cache_dir);
                }
                if let Some(modal) = &mut self.settings_modal {
                    modal.refresh_storage();
                }
                self.show_toast(
                    ToastKind::Success,
                    self.resolved_locale.strings().settings_clear_cache.to_string(),
                    None,
                    cx,
                );
                cx.notify();
            }
            SettingsAction::ResetUiPreferences => {
                self.prefs = UiPreferences::default();
                self.prefs.save_default();
                let next_theme = self.prefs.theme.resolve(window.appearance());
                let next_locale = self.prefs.locale.resolve();
                self.resolved_theme = next_theme;
                self.resolved_locale = next_locale;
                apply_zydra_theme_mode(cx, next_theme);
                let mode = if self.prefs.fleet_table_mode {
                    FleetViewMode::Table
                } else {
                    FleetViewMode::Grid
                };
                self.fleet_view.update(cx, |v, cx| {
                    v.set_theme(next_theme, cx);
                    v.set_locale(next_locale, cx);
                    v.set_view_mode(mode, cx);
                });
                if let Some(active) = &self.active_player {
                    active.view.update(cx, |v, cx| {
                        v.set_theme(next_theme, cx);
                        v.set_locale(next_locale, cx);
                    });
                }
                self.show_toast(
                    ToastKind::Info,
                    next_locale.strings().settings_reset_prefs.to_string(),
                    None,
                    cx,
                );
                cx.notify();
            }
            SettingsAction::Close => {
                self.settings_modal = None;
                window.focus(&self.focus_handle);
                cx.notify();
            }
        }
    }

    fn set_fleet_table_mode(&mut self, table: bool, cx: &mut Context<Self>) {
        self.prefs.fleet_table_mode = table;
        self.prefs.save_default();
        let mode = if table {
            FleetViewMode::Table
        } else {
            FleetViewMode::Grid
        };
        self.fleet_view.update(cx, |v, cx| v.set_view_mode(mode, cx));
        cx.notify();
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.prefs.sidebar_open = !self.prefs.sidebar_open;
        self.prefs.save_default();
        cx.notify();
    }

    fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        self.prefs.inspector_open = !self.prefs.inspector_open;
        self.prefs.save_default();
        let open = self.prefs.inspector_open;
        if let Some(active) = &self.active_player {
            active
                .view
                .update(cx, |v, cx| v.set_inspector_open(open, cx));
        }
        cx.notify();
    }

    fn toggle_console(&mut self, cx: &mut Context<Self>) {
        self.prefs.console_open = !self.prefs.console_open;
        self.prefs.save_default();
        let open = self.prefs.console_open;
        if let Some(active) = &self.active_player {
            active
                .view
                .update(cx, |v, cx| v.set_console_open(open, cx));
        } else if open {
            // If user hits ⌘J while on Fleet and an instance exists, focus the first running/available instance with console open.
            let candidate = self
                .fleet_view
                .read(cx)
                .state()
                .instances
                .iter()
                .find(|i| {
                    matches!(
                        i.profile.status,
                        InstanceStatus::Running | InstanceStatus::Headless
                    )
                })
                .or_else(|| self.fleet_view.read(cx).state().instances.first())
                .cloned();
            if let Some(item) = candidate {
                self.open_player_for_profile(
                    item.profile,
                    Some(item.metrics),
                    item.frame_image,
                    cx,
                );
            } else {
                self.show_toast(
                    ToastKind::Info,
                    "Create or select an instance to open the Developer Console".to_string(),
                    None,
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_palette.is_some() {
            self.command_palette = None;
            window.focus(&self.focus_handle);
        } else {
            self.create_modal = None;
            self.settings_modal = None;
            self.command_palette = Some(CommandPaletteState::new());
            window.focus(&self.palette_focus);
        }
        cx.notify();
    }

    fn open_create_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let existing_names: Vec<String> = self
            .fleet_view
            .read(cx)
            .state()
            .instances
            .iter()
            .map(|i| i.profile.name.clone())
            .collect();
        self.command_palette = None;
        self.settings_modal = None;
        let mut modal = CreateInstanceModalState::new(existing_names);
        if let Some(preset) = DevicePreset::from_name(&self.prefs.default_preset) {
            modal.select_preset(preset);
        }
        self.create_modal = Some(modal);
        window.focus(&self.modal_input_focus);
        cx.notify();
    }

    fn open_nav_tab(&mut self, tab: FleetNavTab, cx: &mut Context<Self>) {
        self.close_active_player(cx);
        self.fleet_view.update(cx, |v, cx| v.set_tab(tab, cx));
        cx.notify();
    }

    fn execute_palette_command(
        &mut self,
        cmd: PaletteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.command_palette = None;
        window.focus(&self.focus_handle);
        match cmd {
            PaletteCommand::OpenInstance(id) => {
                self.handle_fleet_action(FleetAction::OpenPlayer(id), window, cx);
            }
            PaletteCommand::StartOrStopInstance {
                id,
                currently_running,
            } => {
                let action = if currently_running {
                    FleetAction::StopInstance(id)
                } else {
                    FleetAction::StartInstance {
                        id,
                        headless: false,
                    }
                };
                self.bridge.dispatch_fleet_action(action);
            }
            PaletteCommand::CreateNewInstance => {
                self.open_create_modal(window, cx);
            }
            PaletteCommand::OpenSettings => {
                self.open_settings_modal(window, cx);
            }
            PaletteCommand::InstallApkDialog => {
                self.handle_fleet_action(FleetAction::OpenInstallApkDialog, window, cx);
            }
            PaletteCommand::SwitchToFleet => self.open_nav_tab(FleetNavTab::Instances, cx),
            PaletteCommand::SwitchToApps => self.open_nav_tab(FleetNavTab::Apps, cx),
            PaletteCommand::SwitchToApiMcp => self.open_nav_tab(FleetNavTab::ApiAndMcp, cx),
            PaletteCommand::SetFleetTableMode(table) => {
                self.open_nav_tab(FleetNavTab::Instances, cx);
                self.set_fleet_table_mode(table, cx);
            }
            PaletteCommand::SetTheme(pref) => {
                self.set_theme_preference(pref, window, cx);
            }
            PaletteCommand::SetLocale(pref) => {
                self.set_locale_preference(pref, cx);
            }
            PaletteCommand::ToggleSidebar => self.toggle_sidebar(cx),
            PaletteCommand::ToggleInspector => self.toggle_inspector(cx),
            PaletteCommand::ToggleConsole => self.toggle_console(cx),
            PaletteCommand::RefreshAll => {
                self.bridge.dispatch(BridgeCommand::RefreshAll);
            }
        }
    }

    fn handle_global_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();

        // Command-key desktop shortcuts (⌘ on macOS)
        if m.platform {
            match key {
                "k" => {
                    self.open_command_palette(window, cx);
                    return;
                }
                "n" => {
                    self.open_create_modal(window, cx);
                    return;
                }
                "," => {
                    self.open_settings_modal(window, cx);
                    return;
                }
                "\\" => {
                    self.toggle_sidebar(cx);
                    return;
                }
                "i" => {
                    self.toggle_inspector(cx);
                    return;
                }
                "j" => {
                    self.toggle_console(cx);
                    return;
                }
                "t" if m.shift => {
                    let next = self.prefs.theme.cycle();
                    self.set_theme_preference(next, window, cx);
                    return;
                }
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                    if let Ok(idx) = key.parse::<usize>() {
                        let target = self
                            .fleet_view
                            .read(cx)
                            .state()
                            .instances
                            .get(idx - 1)
                            .map(|item| item.profile.id.clone());
                        if let Some(id) = target {
                            self.handle_fleet_action(FleetAction::OpenPlayer(id), window, cx);
                        }
                    }
                    return;
                }
                _ => {}
            }
        }

        if key == "escape" {
            if self.settings_modal.is_some() {
                self.settings_modal = None;
                window.focus(&self.focus_handle);
                cx.notify();
            } else if self.command_palette.is_some() {
                self.command_palette = None;
                window.focus(&self.focus_handle);
                cx.notify();
            } else if self.create_modal.is_some() {
                self.create_modal = None;
                window.focus(&self.focus_handle);
                cx.notify();
            }
        }
    }

    fn show_toast(
        &mut self,
        kind: ToastKind,
        title: String,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.toast_counter = self.toast_counter.wrapping_add(1);
        let id = self.toast_counter;
        self.toast = Some(ToastMessage {
            id,
            kind,
            title,
            detail,
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(TOAST_AUTO_DISMISS_DURATION)
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.toast.as_ref().map(|t| t.id) == Some(id) {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_fleet_action(
        &mut self,
        action: FleetAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            FleetAction::CreateInstance { name: None } => {
                self.open_create_modal(window, cx);
            }
            FleetAction::OpenPlayer(id) => {
                let cached = self
                    .fleet_view
                    .read(cx)
                    .state()
                    .instances
                    .iter()
                    .find(|i| i.profile.id == id)
                    .cloned();
                if let Some(item) = cached {
                    self.open_player_for_profile(
                        item.profile,
                        Some(item.metrics),
                        item.frame_image,
                        cx,
                    );
                } else {
                    self.bridge.dispatch_fleet_action(FleetAction::OpenPlayer(id));
                }
            }
            FleetAction::OpenInstallApkDialog => {
                let rx = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: Some("Select Android package (.apk, .apks, .xapk, .apkm)".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = rx.await {
                        let _ = this.update(cx, |shell, cx| {
                            let (accepted, rejected) = partition_dropped_apk_paths(&paths);
                            if !rejected.is_empty() && accepted.is_empty() {
                                shell.show_toast(
                                    ToastKind::Error,
                                    "Unsupported package extension".to_string(),
                                    Some(
                                        "Choose .apk, .apks, .xapk, or .apkm packages".to_string(),
                                    ),
                                    cx,
                                );
                                return;
                            }
                            if !accepted.is_empty() {
                                let target_instance = shell
                                    .active_player
                                    .as_ref()
                                    .map(|a| a.instance_id.clone())
                                    .or_else(|| {
                                        shell
                                            .fleet_view
                                            .read(cx)
                                            .state()
                                            .selected_ids
                                            .iter()
                                            .next()
                                            .cloned()
                                    });
                                shell.bridge.dispatch_fleet_action(FleetAction::InstallApk {
                                    target_instance,
                                    paths: accepted,
                                });
                            }
                        });
                    }
                })
                .detach();
            }
            FleetAction::BatchClone(ids) => {
                let existing_names: Vec<(InstanceId, String)> = self
                    .fleet_view
                    .read(cx)
                    .state()
                    .instances
                    .iter()
                    .map(|i| (i.profile.id.clone(), i.profile.name.clone()))
                    .collect();
                let mut taken: HashSet<String> = existing_names
                    .iter()
                    .map(|(_, n)| n.to_ascii_lowercase())
                    .collect();
                for id in ids {
                    let base = existing_names
                        .iter()
                        .find(|(eid, _)| eid == &id)
                        .map(|(_, n)| n.as_str())
                        .unwrap_or("Instance");
                    let new_name = next_clone_name(base, &mut taken);
                    self.bridge
                        .dispatch_fleet_action(FleetAction::CloneInstance { id, new_name });
                }
            }
            other => {
                self.bridge.dispatch_fleet_action(other);
            }
        }
    }

    fn open_player_for_profile(
        &mut self,
        profile: InstanceProfile,
        cached_metrics: Option<zydra_types::InstanceMetrics>,
        cached_frame: Option<Arc<gpui::Image>>,
        cx: &mut Context<Self>,
    ) {
        let instance_id = profile.id.clone();
        let self_weak = cx.weak_entity();
        let bridge_for_actions = Arc::clone(&self.bridge);
        let theme = self.resolved_theme;
        let locale = self.resolved_locale;
        let inspector_open = self.prefs.inspector_open;
        let console_open = self.prefs.console_open;

        let player_view = cx.new(|cx| {
            let mut view = FocusPlayerView::new(profile, cx);
            view.set_theme(theme, cx);
            view.set_locale(locale, cx);
            view.set_inspector_open(inspector_open, cx);
            view.set_console_open(console_open, cx);
            view.set_show_back_button(false, cx);
            if let Some(m) = cached_metrics {
                view.state_mut().metrics = m;
            }
            if let Some(img) = cached_frame {
                view.state_mut().frame_image = Some(img);
            }
            view.on_action(move |action, window, cx| {
                let self_weak = self_weak.clone();
                let bridge_for_actions = Arc::clone(&bridge_for_actions);
                window.defer(cx, move |_window, cx| match action {
                    PlayerAction::BackToFleet => {
                        let _ = self_weak.update(cx, |shell, cx| {
                            shell.close_active_player(cx);
                        });
                    }
                    PlayerAction::PopOutWindow(id) => {
                        let _ = self_weak.update(cx, |shell, cx| {
                            shell.pop_out_player(&id, cx);
                        });
                    }
                    PlayerAction::ClearLogcat(_) => {
                        let _ = self_weak.update(cx, |shell, cx| {
                            if let Some(active) = &mut shell.active_player {
                                let max_ts = active
                                    .view
                                    .read(cx)
                                    .state()
                                    .logcat
                                    .iter()
                                    .map(|e| e.timestamp_ms)
                                    .max()
                                    .unwrap_or_else(current_epoch_ms);
                                active.logcat_cleared_after_ms = Some(max_ts);
                            }
                        });
                    }
                    PlayerAction::ClearHttpTraffic(_) => {
                        let _ = self_weak.update(cx, |shell, cx| {
                            if let Some(active) = &mut shell.active_player {
                                let max_ts = active
                                    .view
                                    .read(cx)
                                    .state()
                                    .http_traffic
                                    .iter()
                                    .map(|e| e.timestamp_ms)
                                    .max()
                                    .unwrap_or_else(current_epoch_ms);
                                active.http_cleared_after_ms = Some(max_ts);
                            }
                        });
                    }
                    other => {
                        bridge_for_actions.dispatch_player_action(other);
                    }
                });
            })
        });

        self.bridge
            .set_focused_player(self.window_token, Some(instance_id.clone()));
        self.bridge
            .dispatch(BridgeCommand::RefreshPlayerState(instance_id.clone()));
        self.bridge
            .dispatch(BridgeCommand::RefreshLogs(instance_id.clone()));
        self.bridge
            .dispatch(BridgeCommand::RefreshHttp(instance_id.clone()));

        self.active_player = Some(ActivePlayer {
            instance_id,
            view: player_view,
            logcat_cleared_after_ms: None,
            http_cleared_after_ms: None,
        });
        cx.notify();
    }

    fn close_active_player(&mut self, cx: &mut Context<Self>) {
        if self.active_player.take().is_some() {
            self.bridge.set_focused_player(self.window_token, None);
            cx.notify();
        }
    }

    fn pop_out_player(&mut self, id: &InstanceId, cx: &mut Context<Self>) {
        let profile = self
            .active_player
            .as_ref()
            .filter(|a| &a.instance_id == id)
            .map(|a| a.view.read(cx).state().profile.clone())
            .or_else(|| {
                self.fleet_view
                    .read(cx)
                    .state()
                    .instances
                    .iter()
                    .find(|i| &i.profile.id == id)
                    .map(|i| i.profile.clone())
            });

        let Some(profile) = profile else {
            self.show_toast(
                ToastKind::Error,
                "Cannot pop out window".to_string(),
                Some(format!("Instance '{}' not found", id.as_str())),
                cx,
            );
            return;
        };

        let label = profile.name.clone();
        open_pop_out_player_window(
            profile,
            self.prefs.theme,
            self.resolved_locale,
            Arc::clone(&self.bridge),
            cx,
        );
        self.show_toast(
            ToastKind::Info,
            format!("Opened pop-out window for '{label}'"),
            None,
            cx,
        );
    }

    fn submit_create_modal(&mut self, cx: &mut Context<Self>) {
        let Some(modal) = self.create_modal.take() else {
            return;
        };
        let (name, identity, auto_start, headless) = modal.build_payload();
        self.bridge.dispatch(BridgeCommand::CreateInstanceWithOptions {
            name,
            identity,
            auto_start,
            headless,
        });
        cx.notify();
    }

    fn handle_bridge_event(&mut self, event: BridgeEvent, cx: &mut Context<Self>) {
        match event {
            BridgeEvent::FleetSnapshot {
                profiles,
                ram_budget,
                daemon_status,
                metrics,
            } => {
                self.fleet_view.update(cx, |v, cx| {
                    v.sync_profiles(profiles.clone(), cx);
                    v.set_ram_budget(ram_budget, cx);
                    v.set_daemon_status(daemon_status, cx);
                    for (id, m) in &metrics {
                        v.update_metrics(id, *m, cx);
                    }
                });
                if let Some(active) = &self.active_player {
                    let active_id = active.instance_id.clone();
                    if let Some(updated) = profiles.into_iter().find(|p| p.id == active_id) {
                        active.view.update(cx, |v, cx| {
                            v.update_profile(updated, cx);
                            if let Some((_, m)) = metrics.iter().find(|(id, _)| id == &active_id) {
                                v.update_metrics(*m, cx);
                            }
                        });
                    } else {
                        self.close_active_player(cx);
                    }
                }
                if self.pending_initial_view.is_some()
                    && !self.fleet_view.read(cx).state().instances.is_empty()
                {
                    if let Some(spec) = self.pending_initial_view.take() {
                        let instances = self.fleet_view.read(cx).state().instances.clone();
                        if spec == "settings" {
                            self.settings_modal =
                                Some(SettingsModalState::new(default_home_dir()));
                        } else if spec == "apps" {
                            self.fleet_view
                                .update(cx, |v, cx| v.set_tab(FleetNavTab::Apps, cx));
                        } else if spec == "api-mcp" {
                            self.fleet_view
                                .update(cx, |v, cx| v.set_tab(FleetNavTab::ApiAndMcp, cx));
                        } else if let Some(idx_str) = spec
                            .strip_prefix("player:")
                            .or_else(|| spec.strip_prefix("player-kb:"))
                        {
                            let open_kb = spec.starts_with("player-kb:");
                            let idx = idx_str.parse::<usize>().unwrap_or(0);
                            if let Some(item) = instances.get(idx).cloned() {
                                self.open_player_for_profile(
                                    item.profile,
                                    Some(item.metrics),
                                    item.frame_image,
                                    cx,
                                );
                                if open_kb {
                                    if let Some(active) = &self.active_player {
                                        active.view.update(cx, |v, cx| {
                                            v.state_mut().virtual_keyboard_open = true;
                                            cx.notify();
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                cx.notify();
            }
            BridgeEvent::InstanceUpdated { profile, metrics } => {
                self.fleet_view.update(cx, |v, cx| {
                    v.state_mut()
                        .upsert_instance(profile.clone(), metrics.unwrap_or_default());
                    cx.notify();
                });
                if let Some(active) = &self.active_player {
                    if active.instance_id == profile.id {
                        active.view.update(cx, |v, cx| {
                            v.update_profile(profile, cx);
                            if let Some(m) = metrics {
                                v.update_metrics(m, cx);
                            }
                        });
                    }
                }
                cx.notify();
            }
            BridgeEvent::InstanceDeleted { id } => {
                self.fleet_view.update(cx, |v, cx| {
                    v.state_mut().instances.retain(|i| i.profile.id != id);
                    v.state_mut().selected_ids.remove(&id);
                    cx.notify();
                });
                if self
                    .active_player
                    .as_ref()
                    .is_some_and(|a| a.instance_id == id)
                {
                    self.close_active_player(cx);
                }
                cx.notify();
            }
            BridgeEvent::FrameCaptured { id, png_bytes } => {
                self.fleet_view
                    .update(cx, |v, cx| v.update_frame_png(&id, png_bytes.clone(), cx));
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        active
                            .view
                            .update(cx, |v, cx| v.update_frame_png(png_bytes, cx));
                    }
                }
            }
            BridgeEvent::OpenPlayerRequested { profile } => {
                let cached = self
                    .fleet_view
                    .read(cx)
                    .state()
                    .instances
                    .iter()
                    .find(|i| i.profile.id == profile.id)
                    .map(|i| (i.metrics, i.frame_image.clone()));
                let (metrics, frame) = match cached {
                    Some((m, f)) => (Some(m), f),
                    None => (None, None),
                };
                self.open_player_for_profile(profile, metrics, frame, cx);
            }
            BridgeEvent::SnapshotsUpdated { id, snapshots } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        active
                            .view
                            .update(cx, |v, cx| v.set_snapshots(snapshots, cx));
                    }
                }
            }
            BridgeEvent::UiTreeUpdated { id, tree } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        active
                            .view
                            .update(cx, |v, cx| v.set_ui_tree(Some(tree), cx));
                    }
                }
            }
            BridgeEvent::HooksUpdated { id, hooks } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        active.view.update(cx, |v, cx| v.set_hooks(hooks, cx));
                    }
                }
            }
            BridgeEvent::LogcatUpdated { id, entries } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        let watermark = active.logcat_cleared_after_ms;
                        active.view.update(cx, |v, cx| {
                            v.state_mut().logcat.clear();
                            for entry in entries {
                                if watermark.is_none_or(|w| entry.timestamp_ms > w) {
                                    v.push_log(entry, cx);
                                }
                            }
                            cx.notify();
                        });
                    }
                }
            }
            BridgeEvent::HttpTrafficUpdated { id, entries } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        let watermark = active.http_cleared_after_ms;
                        active.view.update(cx, |v, cx| {
                            v.state_mut().http_traffic.clear();
                            for entry in entries {
                                if watermark.is_none_or(|w| entry.timestamp_ms > w) {
                                    v.push_http_traffic(entry, cx);
                                }
                            }
                            cx.notify();
                        });
                    }
                }
            }
            BridgeEvent::AdbShellOutput { id, output } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        active
                            .view
                            .update(cx, |v, cx| v.push_adb_output(output, cx));
                    }
                }
            }
            BridgeEvent::RecordingStateChanged { id, recording } => {
                if let Some(active) = &self.active_player {
                    if active.instance_id == id {
                        active.view.update(cx, |v, cx| {
                            v.state_mut().recording = recording;
                            cx.notify();
                        });
                    }
                }
            }
            BridgeEvent::Toast {
                kind,
                title,
                detail,
            } => {
                self.show_toast(kind, title, detail, cx);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Custom 42px Unified macOS App Bar (Replaces Default System Titlebar)
    // -----------------------------------------------------------------------

    fn render_app_bar(&self, p: &ZydraPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.resolved_locale.strings();
        let fleet_state = self.fleet_view.read(cx).state();
        let active_tab = fleet_state.active_tab;
        let is_table = fleet_state.view_mode == FleetViewMode::Table;
        let focused_player_name = self.active_player.as_ref().map(|a| {
            let s = a.view.read(cx).state();
            (s.profile.name.clone(), s.profile.status)
        });

        let breadcrumb = match &focused_player_name {
            Some((name, _)) => name.clone(),
            None => match active_tab {
                FleetNavTab::Instances => t.nav_fleet.to_string(),
                FleetNavTab::Apps => t.nav_apps.to_string(),
                FleetNavTab::ApiAndMcp => t.nav_api_mcp.to_string(),
            },
        };

        let left_zone = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                desktop_toolbar_button("appbar-toggle-sidebar", "◧", self.prefs.sidebar_open, p)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(
                div()
                    .id("appbar-brand-home")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_nav_tab(FleetNavTab::Instances, cx);
                    }))
                    .child(zydra_logo_badge(px(20.0)))
                    .child(
                        div()
                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                            .text_size(px(13.0))
                            .text_color(p.text_primary)
                            .child("Zydra"),
                    ),
            )
            .child(
                div()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(12.0))
                    .text_color(p.text_muted)
                    .child("/"),
            )
            .child(
                div()
                    .max_w(px(140.0))
                    .overflow_hidden()
                    .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                    .text_size(px(12.5))
                    .text_color(p.text_secondary)
                    .overflow_hidden().whitespace_nowrap()
                    .child(breadcrumb),
            );

        // Centered Raycast/Linear Command Palette search pill (`⌘K`), responsive on 1080px windows
        let hover_border = p.border_strong;
        let hover_bg = p.surface_hover;
        let center_pill = div()
            .id("appbar-command-palette-trigger")
            .flex_1()
            .min_w(px(140.0))
            .max_w(px(260.0))
            .h(px(26.0))
            .px(px(10.0))
            .rounded(px(7.0))
            .bg(p.input_bg)
            .border_1()
            .border_color(p.border)
            .cursor_pointer()
            .hover(move |s| s.border_color(hover_border).bg(hover_bg))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_command_palette(window, cx);
            }))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                            .text_size(px(11.0))
                            .text_color(p.coral)
                            .child("⌕"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .overflow_hidden().whitespace_nowrap()
                            .child(t.search_commands_placeholder),
                    ),
            )
            .child(desktop_keycap("⌘K", p));

        // Right native action cluster (compact & crisp down to 1080px window width)
        let mut right_zone = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0));

        // Segmented Table | Grid switch when viewing Fleet Instances
        if focused_player_name.is_none() && active_tab == FleetNavTab::Instances {
            right_zone = right_zone.child(
                div()
                    .p(px(2.0))
                    .rounded(px(7.0))
                    .bg(p.surface_bg)
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .child(
                        desktop_segmented_item("appbar-view-table", t.view_table, is_table, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_fleet_table_mode(true, cx);
                            })),
                    )
                    .child(
                        desktop_segmented_item("appbar-view-grid", t.view_grid, !is_table, p)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_fleet_table_mode(false, cx);
                            })),
                    ),
            );
        }

        let theme_pill_label = match self.prefs.theme {
            ThemePreference::System => format!("{} {}", self.prefs.theme.icon_glyph(), t.theme_auto),
            ThemePreference::Light => format!("{} {}", self.prefs.theme.icon_glyph(), t.theme_light),
            ThemePreference::Dark => format!("{} {}", self.prefs.theme.icon_glyph(), t.theme_dark),
        };

        right_zone = right_zone
            .child(
                desktop_toolbar_button("appbar-theme-cycle", theme_pill_label, false, p).on_click(
                    cx.listener(|this, _, window, cx| {
                        let next = this.prefs.theme.cycle();
                        this.set_theme_preference(next, window, cx);
                    }),
                ),
            )
            .child(
                desktop_toolbar_button("appbar-toggle-console", "⌘J", self.prefs.console_open, p)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_console(cx))),
            )
            .child(
                desktop_toolbar_button(
                    "appbar-toggle-inspector",
                    "◨",
                    self.prefs.inspector_open,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_inspector(cx))),
            )
            .child(
                desktop_toolbar_button(
                    "appbar-open-settings",
                    "⚙",
                    self.settings_modal.is_some(),
                    p,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_settings_modal(window, cx);
                })),
            )
            .child(
                desktop_outlined_button("appbar-install-apk", t.btn_install_apk, p).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.handle_fleet_action(FleetAction::OpenInstallApkDialog, window, cx);
                    }),
                ),
            )
            .child(
                desktop_primary_button("appbar-new-instance", t.btn_new, p).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.open_create_modal(window, cx);
                    },
                )),
            );

        div()
            .id("zydra-custom-appbar")
            .h(px(42.0))
            .flex_shrink_0()
            .w_full()
            .overflow_hidden()
            .pl(px(78.0)) // Native macOS traffic-lights safe clearance
            .pr(px(12.0))
            .bg(p.titlebar_bg)
            .border_b_1()
            .border_color(p.border)
            .window_control_area(WindowControlArea::Drag)
            .on_mouse_down(MouseButton::Left, |ev, window, _| {
                if ev.click_count == 2 {
                    window.zoom_window();
                }
            })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(left_zone)
            .child(center_pill)
            .child(right_zone)
    }

    // -----------------------------------------------------------------------
    // Left 236px Native macOS Sidebar (Workspace Nav + Live Instances Rail)
    // -----------------------------------------------------------------------

    fn render_sidebar(&self, p: &ZydraPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.resolved_locale.strings();
        let fleet_state = self.fleet_view.read(cx).state();
        let active_tab = fleet_state.active_tab;
        let active_player_id = self.active_player.as_ref().map(|a| a.instance_id.clone());
        let total_instances = fleet_state.instances.len();
        let total_apps: usize = fleet_state
            .instances
            .iter()
            .map(|i| i.profile.installed_packages.len())
            .sum();

        let instances_snapshot: Vec<_> = fleet_state
            .instances
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                (
                    idx,
                    item.profile.id.clone(),
                    item.profile.name.clone(),
                    item.profile.identity.model.clone(),
                    item.profile.status,
                    item.metrics.rss_mb,
                    item.profile.adb_port,
                )
            })
            .collect();

        let nav_items: [(FleetNavTab, &'static str, &'static str, Option<String>); 3] = [
            (
                FleetNavTab::Instances,
                "⊞",
                t.nav_fleet,
                Some(total_instances.to_string()),
            ),
            (
                FleetNavTab::Apps,
                "◫",
                t.nav_apps,
                Some(total_apps.to_string()),
            ),
            (
                FleetNavTab::ApiAndMcp,
                "⌘",
                t.nav_api_mcp,
                Some("22".into()),
            ),
        ];

        let hover_bg = p.surface_hover;

        div()
            .id("zydra-left-sidebar")
            .w(px(236.0))
            .flex_shrink_0()
            .h_full()
            .bg(p.sidebar_bg)
            .border_r_1()
            .border_color(p.border)
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .p(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        // Workspace section
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .px(px(8.0))
                                    .pb(px(3.0))
                                    .child(desktop_section_label(t.nav_workspace, p)),
                            )
                            .children(nav_items.into_iter().map(|(tab, icon, label, badge)| {
                                let selected = active_player_id.is_none() && active_tab == tab;
                                div()
                                    .id(SharedString::from(format!("sidebar-nav-{tab:?}")))
                                    .h(px(30.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if selected {
                                        p.surface_active
                                    } else {
                                        ZydraColors::transparent()
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.open_nav_tab(tab, cx);
                                    }))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .min_w_0()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .w(px(2.5))
                                                    .h(px(14.0))
                                                    .rounded(px(2.0))
                                                    .bg(if selected {
                                                        p.coral
                                                    } else {
                                                        ZydraColors::transparent()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                                    .text_size(px(12.0))
                                                    .text_color(if selected {
                                                        p.coral
                                                    } else {
                                                        p.text_muted
                                                    })
                                                    .child(icon),
                                            )
                                            .child(
                                                div()
                                                    .font(ZydraFonts::ui_font(if selected {
                                                        FontWeight::MEDIUM
                                                    } else {
                                                        FontWeight::NORMAL
                                                    }))
                                                    .text_size(px(12.5))
                                                    .text_color(if selected {
                                                        p.text_primary
                                                    } else {
                                                        p.text_secondary
                                                    })
                                                    .overflow_hidden().whitespace_nowrap()
                                                    .child(label),
                                            ),
                                    )
                                    .children(badge.map(|b| desktop_badge(b, p)))
                            })),
                    )
                    .child(
                        // Live Instances Tree section
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(8.0))
                                    .pb(px(3.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(desktop_section_label(
                                        format!("{} · {total_instances}", t.nav_instances),
                                        p,
                                    ))
                                    .child(
                                        div()
                                            .id("sidebar-add-instance")
                                            .w(px(18.0))
                                            .h(px(18.0))
                                            .rounded(px(4.0))
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover_bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                            .text_size(px(13.0))
                                            .text_color(p.text_secondary)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_create_modal(window, cx);
                                            }))
                                            .child("+"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sidebar-instances-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .children(if instances_snapshot.is_empty() {
                                        vec![
                                            div()
                                                .flex_shrink_0()
                                                .mx(px(4.0))
                                                .mt(px(4.0))
                                                .p(px(12.0))
                                                .rounded(px(8.0))
                                                .bg(p.surface_bg)
                                                .border_1()
                                                .border_color(p.border_subtle)
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .font(ZydraFonts::ui_font(
                                                            FontWeight::MEDIUM,
                                                        ))
                                                        .text_size(px(12.0))
                                                        .text_color(p.text_secondary)
                                                        .child(t.status_no_instances),
                                                )
                                                .child(
                                                    div()
                                                        .font(ZydraFonts::mono_font(
                                                            FontWeight::NORMAL,
                                                        ))
                                                        .text_size(px(10.5))
                                                        .text_color(p.text_muted)
                                                        .child(t.status_press_cmd_n),
                                                )
                                                .into_any_element(),
                                        ]
                                    } else {
                                        instances_snapshot
                                            .into_iter()
                                            .map(
                                                |(idx, id, name, model, status, rss_mb, adb_port)| {
                                                    let selected =
                                                        active_player_id.as_ref() == Some(&id);
                                                    let (dot_color, pulse) = match status {
                                                        InstanceStatus::Running
                                                        | InstanceStatus::Headless => {
                                                            (p.sprout, true)
                                                        }
                                                        InstanceStatus::Starting => {
                                                            (p.sunbeam, true)
                                                        }
                                                        InstanceStatus::Error => (p.ember, false),
                                                        _ => (p.text_muted, false),
                                                    };
                                                    let id_click = id.clone();
                                                    let sub = match adb_port {
                                                        Some(port) => format!("{model} · :{port}"),
                                                        None => model,
                                                    };
                                                    let right_label = if rss_mb > 0.1 {
                                                        format!("{rss_mb:.0}M")
                                                    } else if idx < 9 {
                                                        format!("⌘{}", idx + 1)
                                                    } else {
                                                        String::new()
                                                    };

                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "sidebar-inst-{}",
                                                            id.as_str()
                                                        )))
                                                        .flex_shrink_0()
                                                        .px(px(8.0))
                                                        .py(px(6.0))
                                                        .rounded(px(7.0))
                                                        .bg(if selected {
                                                            p.surface_active
                                                        } else {
                                                            ZydraColors::transparent()
                                                        })
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(hover_bg))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.handle_fleet_action(
                                                                    FleetAction::OpenPlayer(
                                                                        id_click.clone(),
                                                                    ),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .flex()
                                                        .flex_row()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .flex_row()
                                                                .items_center()
                                                                .gap(px(7.0))
                                                                .flex_1()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .w(px(2.5))
                                                                        .h(px(22.0))
                                                                        .rounded(px(2.0))
                                                                        .bg(if selected {
                                                                            p.coral
                                                                        } else {
                                                                            ZydraColors::transparent(
                                                                            )
                                                                        }),
                                                                )
                                                                .child(status_dot_animated(
                                                                    SharedString::from(format!(
                                                                        "sb-dot-{}",
                                                                        id.as_str()
                                                                    )),
                                                                    dot_color,
                                                                    pulse,
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .flex()
                                                                        .flex_col()
                                                                        .overflow_hidden()
                                                                        .child(
                                                                            div()
                                                                                .font(ZydraFonts::ui_font(
                                                                                    FontWeight::MEDIUM,
                                                                                ))
                                                                                .text_size(px(12.0))
                                                                                .text_color(
                                                                                    if selected {
                                                                                        p.text_primary
                                                                                    } else {
                                                                                        p.text_secondary
                                                                                    },
                                                                                )
                                                                                .overflow_hidden().whitespace_nowrap()
                                                                                .child(name),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .font(ZydraFonts::mono_font(
                                                                                    FontWeight::NORMAL,
                                                                                ))
                                                                                .text_size(px(10.0))
                                                                                .text_color(
                                                                                    p.text_muted,
                                                                                )
                                                                                .overflow_hidden().whitespace_nowrap()
                                                                                .child(sub),
                                                                        ),
                                                                ),
                                                        )
                                                        .children(if right_label.is_empty() {
                                                            None
                                                        } else {
                                                            Some(desktop_badge(right_label, p))
                                                        })
                                                        .into_any_element()
                                                },
                                            )
                                            .collect()
                                    }),
                            ),
                    ),
            )
            .child(
                // Sidebar Footer: Settings trigger (`⌘,`) + Hardware badge
                div()
                    .flex_shrink_0()
                    .p(px(10.0))
                    .border_t_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("sidebar-open-settings")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(if self.settings_modal.is_some() {
                                p.surface_active
                            } else {
                                ZydraColors::transparent()
                            })
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings_modal(window, cx);
                            }))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(7.0))
                                    .child(
                                        div()
                                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                            .text_size(px(12.0))
                                            .text_color(if self.settings_modal.is_some() {
                                                p.coral
                                            } else {
                                                p.text_muted
                                            })
                                            .child("⚙"),
                                    )
                                    .child(
                                        div()
                                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                            .text_size(px(12.0))
                                            .text_color(p.text_secondary)
                                            .child(t.nav_settings),
                                    ),
                            )
                            .child(desktop_keycap("⌘,", p)),
                    )
                    .child(
                        div()
                            .px(px(4.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                    .text_size(px(10.5))
                                    .text_color(p.text_muted)
                                    .child("Apple Silicon · arm64"),
                            )
                            .child(desktop_coral_badge("API 34", p)),
                    ),
            )
            .with_animation("sidebar-reveal", desktop_panel_animation(), |el, d| {
                el.opacity(0.4 + 0.6 * d)
            })
    }

    // -----------------------------------------------------------------------
    // Contextual Right Fleet Inspector (`288px`, when on Fleet & `⌘I` open)
    // -----------------------------------------------------------------------

    fn render_fleet_inspector(&self, p: &ZydraPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.resolved_locale.strings();
        let fleet = self.fleet_view.read(cx).state();
        let budget = &fleet.ram_budget;
        let ratio = if budget.budget_mb > 0 {
            (budget.used_mb as f32 / budget.budget_mb as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let running = fleet.active_instance_count();
        let total = fleet.instances.len();
        let api_bind = fleet
            .daemon_status
            .as_ref()
            .map(|d| d.api_bind.clone())
            .unwrap_or_else(|| "127.0.0.1:7777".to_string());
        let adb_label = fleet
            .daemon_status
            .as_ref()
            .and_then(|d| d.adb_server_port)
            .map(|port| format!("127.0.0.1:{port}"))
            .unwrap_or_else(|| "per-instance :5555+".to_string());

        let mcp_cmd = "claude mcp add zydra -- zydra mcp".to_string();
        let copied_label = t.btn_copied.to_string();
        let hover_bg = p.surface_hover;

        div()
            .id("zydra-fleet-inspector")
            .w(px(288.0))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .bg(p.sidebar_bg)
            .border_l_1()
            .border_color(p.border)
            .p(px(14.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex_shrink_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(desktop_section_label(t.host_inspector_heading, p))
                    .child(desktop_badge("APFS CoW", p)),
            )
            .child(
                // Radial Ring Host Capacity Card (VYRA-inspired)
                div()
                    .flex_shrink_0()
                    .w_full()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(p.surface_bg)
                    .border_1()
                    .border_color(p.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .relative()
                            .w(px(116.0))
                            .h(px(116.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(radial_ring_gauge_canvas(
                                ratio.max(0.03),
                                p.coral,
                                p.border,
                                px(116.0),
                            ))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                            .text_size(px(22.0))
                                            .text_color(p.text_primary)
                                            .child(format!("{:.0}%", ratio * 100.0)),
                                    )
                                    .child(
                                        div()
                                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                            .text_size(px(9.5))
                                            .text_color(p.text_muted)
                                            .child(t.ram_budget_label),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(11.0))
                            .text_color(p.text_secondary)
                            .child(format!(
                                "{} / {} MB · {} {}",
                                budget.used_mb, budget.budget_mb, running, t.status_running
                            )),
                    ),
            )
            .child(
                // Control Plane Endpoints Card
                div()
                    .flex_shrink_0()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(p.surface_bg)
                    .border_1()
                    .border_color(p.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(desktop_section_label(t.api_control_plane_heading, p))
                    .child(inspector_kv_row("REST / WS", &api_bind, p))
                    .child(inspector_kv_row("MCP HTTP", &format!("{api_bind}/mcp"), p))
                    .child(inspector_kv_row("ADB Bridge", &adb_label, p))
                    .child(inspector_kv_row(
                        "Sandbox",
                        "Seatbelt SBPL + VFS",
                        p,
                    ))
                    .child(inspector_kv_row(
                        "Fleet Slots",
                        &format!("{total} / {} max", budget.max_recommended_instances),
                        p,
                    )),
            )
            .child(
                // One-Click Copy MCP Snippet
                div()
                    .flex_shrink_0()
                    .w_full()
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(p.surface_bg)
                    .border_1()
                    .border_color(p.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(desktop_section_label("AI AGENT MCP", p))
                            .child(
                                div()
                                    .id("inspector-copy-mcp")
                                    .flex_shrink_0()
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(p.badge_bg)
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                    .text_size(px(10.0))
                                    .text_color(p.text_primary)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            mcp_cmd.clone(),
                                        ));
                                        this.show_toast(
                                            ToastKind::Success,
                                            format!("{copied_label}: Claude MCP"),
                                            None,
                                            cx,
                                        );
                                    }))
                                    .child(t.btn_copy),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(px(6.0))
                            .bg(p.console_bg)
                            .border_1()
                            .border_color(p.border_subtle)
                            .overflow_hidden()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(p.code_string)
                            .overflow_hidden().whitespace_nowrap()
                            .child("$ claude mcp add zydra -- zydra mcp"),
                    ),
            )
            .with_animation("fleet-inspector-enter", desktop_panel_animation(), |el, d| {
                el.opacity(0.4 + 0.6 * d)
            })
    }

    // -----------------------------------------------------------------------
    // Bottom 26px Native macOS Status Bar
    // -----------------------------------------------------------------------

    fn render_status_bar(&self, p: &ZydraPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.resolved_locale.strings();
        let fleet = self.fleet_view.read(cx).state();
        let daemon_live = fleet.daemon_status.is_some();
        let running = fleet.active_instance_count();
        let total = fleet.instances.len();
        let budget = &fleet.ram_budget;
        let ratio = if budget.budget_mb > 0 {
            (budget.used_mb as f32 / budget.budget_mb as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let api_port = fleet
            .daemon_status
            .as_ref()
            .map(|d| d.api_bind.as_str())
            .unwrap_or("127.0.0.1:7777")
            .to_string();
        let hover_bg = p.surface_hover;
        let theme_label = match self.prefs.theme {
            ThemePreference::System => format!("{} {}", self.prefs.theme.icon_glyph(), t.theme_auto),
            ThemePreference::Light => format!("{} {}", self.prefs.theme.icon_glyph(), t.theme_light),
            ThemePreference::Dark => format!("{} {}", self.prefs.theme.icon_glyph(), t.theme_dark),
        };

        div()
            .id("zydra-status-bar")
            .h(px(26.0))
            .flex_shrink_0()
            .w_full()
            .px(px(12.0))
            .bg(p.status_bar_bg)
            .border_t_1()
            .border_color(p.border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(
                // Left: daemon status + running count + Console quick toggle
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(status_dot_animated(
                                "statusbar-daemon-dot",
                                if daemon_live { p.sprout } else { p.text_muted },
                                daemon_live,
                            ))
                            .child(
                                div()
                                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                    .text_size(px(10.5))
                                    .text_color(p.text_secondary)
                                    .child(if daemon_live {
                                        t.status_daemon_live
                                    } else {
                                        t.status_daemon_offline
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(p.text_muted)
                            .child(format!(
                                "{running} {} · {total} {}",
                                t.status_running, t.status_total
                            )),
                    )
                    .child(
                        div()
                            .id("statusbar-console-btn")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(if self.prefs.console_open {
                                p.surface_active
                            } else {
                                ZydraColors::transparent()
                            })
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(if self.prefs.console_open {
                                p.text_primary
                            } else {
                                p.text_secondary
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_console(cx)))
                            .child(format!("{} ⌘J", t.status_console)),
                    ),
            )
            .child(
                // Right: RAM spectrum bar + REST/MCP + Locale badge + Theme cycle
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(68.0))
                                    .child(spectrum_progress_bar_themed(
                                        "statusbar-ram-bar",
                                        ratio.max(0.02),
                                        px(3.0),
                                        p,
                                    )),
                            )
                            .child(
                                div()
                                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                    .text_size(px(10.5))
                                    .text_color(p.text_secondary)
                                    .child(format!("{} / {} MB", budget.used_mb, budget.budget_mb)),
                            ),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(p.text_muted)
                            .child(format!("API/MCP {api_port}")),
                    )
                    .child(
                        div()
                            .id("statusbar-locale-btn")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                            .text_size(px(10.5))
                            .text_color(p.text_secondary)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings_modal(window, cx);
                            }))
                            .child(self.resolved_locale.short_code()),
                    )
                    .child(
                        div()
                            .id("statusbar-theme-cycle")
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(p.text_secondary)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let next = this.prefs.theme.cycle();
                                this.set_theme_preference(next, window, cx);
                            }))
                            .child(theme_label),
                    ),
            )
    }
}

fn inspector_kv_row(label: &str, value: &str, p: &ZydraPalette) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_shrink_0()
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(px(11.5))
                .text_color(p.text_muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .min_w_0()
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(11.0))
                .text_color(p.text_primary)
                .overflow_hidden().whitespace_nowrap()
                .child(value.to_string()),
        )
}

impl Drop for ZydraShellView {
    fn drop(&mut self) {
        self.bridge.set_focused_player(self.window_token, None);
    }
}

impl Focusable for ZydraShellView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ZydraShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.resolved_theme.palette();

        let mut body = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_row();

        if self.prefs.sidebar_open {
            body = body.child(self.render_sidebar(&p, cx));
        }

        if let Some(active) = &self.active_player {
            body = body.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .overflow_hidden()
                    .child(active.view.clone()),
            );
        } else {
            body = body.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .overflow_hidden()
                    .child(self.fleet_view.clone()),
            );
            if self.prefs.inspector_open {
                body = body.child(self.render_fleet_inspector(&p, cx));
            }
        }

        let mut root = div()
            .id("zydra-desktop-root")
            .relative()
            .size_full()
            .bg(p.canvas_bg)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_global_key_down(event, window, cx);
            }))
            .flex()
            .flex_col()
            .child(self.render_app_bar(&p, cx))
            .child(body)
            .child(self.render_status_bar(&p, cx));

        // `+ New Instance` Modal
        if let Some(modal) = &self.create_modal {
            let weak_preset = cx.weak_entity();
            let cb = CreateModalCallbacks {
                on_select_preset: move |preset: zydra_device::DevicePreset, _window: &mut Window, cx: &mut App| {
                    let _ = weak_preset.update(cx, |this, cx| {
                        if let Some(m) = &mut this.create_modal {
                            m.select_preset(preset);
                            cx.notify();
                        }
                    });
                },
                on_toggle_auto_start: cx.listener(|this, _, _, cx| {
                    if let Some(m) = &mut this.create_modal {
                        m.auto_start = !m.auto_start;
                        cx.notify();
                    }
                }),
                on_toggle_headless: cx.listener(|this, _, _, cx| {
                    if let Some(m) = &mut this.create_modal {
                        m.headless = !m.headless;
                        cx.notify();
                    }
                }),
                on_key_down: cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    let outcome = this
                        .create_modal
                        .as_mut()
                        .map(|m| m.handle_key_input(event))
                        .unwrap_or(ModalKeyOutcome::None);
                    match outcome {
                        ModalKeyOutcome::Updated => cx.notify(),
                        ModalKeyOutcome::Cancel => {
                            this.create_modal = None;
                            cx.notify();
                        }
                        ModalKeyOutcome::Submit => this.submit_create_modal(cx),
                        ModalKeyOutcome::None => {}
                    }
                }),
                on_cancel: {
                    let weak_cancel = cx.weak_entity();
                    move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                        let _ = weak_cancel.update(cx, |this, cx| {
                            this.create_modal = None;
                            cx.notify();
                        });
                    }
                },
                on_submit: cx.listener(|this, _, _, cx| {
                    this.submit_create_modal(cx);
                }),
            };
            root = root.child(render_create_instance_modal(
                modal,
                &self.modal_input_focus,
                window,
                self.resolved_locale,
                &p,
                cb,
            ));
        }

        // `⌘K` Command Palette Modal
        if let Some(palette_state) = &self.command_palette {
            let profiles: Vec<InstanceProfile> = self
                .fleet_view
                .read(cx)
                .state()
                .instances
                .iter()
                .map(|i| i.profile.clone())
                .collect();
            let profiles_for_key = profiles.clone();
            let weak_exec = cx.weak_entity();
            root = root.child(render_command_palette(
                palette_state,
                &profiles,
                &self.palette_focus,
                self.resolved_locale,
                &p,
                cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let outcome = this
                        .command_palette
                        .as_mut()
                        .map(|st| st.handle_key_down(event, &profiles_for_key))
                        .unwrap_or(PaletteKeyOutcome::None);
                    match outcome {
                        PaletteKeyOutcome::Updated => cx.notify(),
                        PaletteKeyOutcome::Close => {
                            this.command_palette = None;
                            window.focus(&this.focus_handle);
                            cx.notify();
                        }
                        PaletteKeyOutcome::Execute(cmd) => {
                            this.execute_palette_command(cmd, window, cx);
                        }
                        PaletteKeyOutcome::None => {}
                    }
                }),
                {
                    let weak_close = cx.weak_entity();
                    move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ = weak_close.update(cx, |this, cx| {
                            this.command_palette = None;
                            window.focus(&this.focus_handle);
                            cx.notify();
                        });
                    }
                },
                move |cmd: PaletteCommand, window: &mut Window, cx: &mut App| {
                    let _ = weak_exec.update(cx, |this, cx| {
                        this.execute_palette_command(cmd, window, cx);
                    });
                },
            ));
        }

        // `⌘,` 5-Tab Native Settings Modal
        if let Some(settings_state) = &self.settings_modal {
            let weak_act = cx.weak_entity();
            root = root.child(render_settings_modal(
                settings_state,
                &self.prefs,
                self.resolved_locale,
                &p,
                &self.settings_focus,
                window,
                move |action: SettingsAction, window: &mut Window, cx: &mut App| {
                    let _ = weak_act.update(cx, |this, cx| {
                        this.handle_settings_action(action, window, cx);
                    });
                },
                cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let result = this.settings_modal.as_mut().and_then(|st| {
                        handle_settings_key_down(st, &mut this.prefs, event)
                    });
                    match result {
                        Some(SettingsKeyResult::Close) => {
                            this.settings_modal = None;
                            window.focus(&this.focus_handle);
                            cx.notify();
                        }
                        Some(SettingsKeyResult::PrefsMutated) => {
                            this.prefs.save_default();
                            cx.notify();
                        }
                        None => {}
                    }
                }),
            ));
        }

        // Bottom-right Toast Banner
        if let Some(toast) = &self.toast {
            root = root.child(render_toast_banner(
                toast,
                &p,
                cx.listener(|this, _, _, cx| {
                    this.toast = None;
                    cx.notify();
                }),
            ));
        }

        root
    }
}

fn generate_bearer_token() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 24];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !ok {
        let mut seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15);
        for chunk in bytes.chunks_mut(8) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            chunk.copy_from_slice(&seed.to_le_bytes()[..chunk.len()]);
        }
    }
    let mut hex = String::with_capacity(52);
    hex.push_str("zyd_");
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn next_clone_name(base: &str, taken_lower: &mut HashSet<String>) -> String {
    let first = format!("{base} Copy");
    if taken_lower.insert(first.to_ascii_lowercase()) {
        return first;
    }
    for n in 2..10_000 {
        let candidate = format!("{base} Copy {n}");
        if taken_lower.insert(candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    format!("{base} Clone")
}

fn current_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
