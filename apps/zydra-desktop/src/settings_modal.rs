//! Native macOS 5-Tab Split-Pane Settings Modal (`⌘,` / `⚙`) with live 6-language switching,
//! Warm-Alabaster / Warm-Obsidian theme control, Runtime & Budget defaults, Network & API config,
//! live APFS storage summary, and keyboard shortcuts cheat-sheet.

use gpui::{
    AnimationExt, AnyElement, ClickEvent, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::fs;
use std::path::{Path, PathBuf};
use zydra_device::DevicePreset;
use zydra_theme::{
    Locale, LocalePreference, ThemePreference, UiPreferences, ZydraColors, ZydraFonts,
    ZydraPalette, blinking_caret, command_palette_animation, desktop_badge, desktop_coral_badge,
    desktop_keycap, desktop_outlined_button, desktop_section_label, desktop_segmented_item,
    zydra_logo_badge,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Runtime,
    Network,
    Storage,
    Shortcuts,
}

impl SettingsTab {
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::Runtime,
        Self::Network,
        Self::Storage,
        Self::Shortcuts,
    ];

    pub fn icon(self) -> &'static str {
        match self {
            Self::General => "⚙",
            Self::Runtime => "⚡",
            Self::Network => "⇄",
            Self::Storage => "◫",
            Self::Shortcuts => "⌘",
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        let t = locale.strings();
        match self {
            Self::General => t.settings_tab_general,
            Self::Runtime => t.settings_tab_runtime,
            Self::Network => t.settings_tab_network,
            Self::Storage => t.settings_tab_storage,
            Self::Shortcuts => t.settings_tab_shortcuts,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsInputField {
    BearerToken,
    DefaultProxy,
}

/// Live filesystem telemetry snapshot displayed inside `Storage & Data`.
#[derive(Debug, Clone, Default)]
pub struct StorageSummary {
    pub home_dir: PathBuf,
    pub total_bytes: u64,
    pub instances_count: usize,
    pub screenshots_count: usize,
}

impl StorageSummary {
    pub fn scan(home_dir: PathBuf) -> Self {
        let instances_dir = home_dir.join("instances");
        let screenshots_dir = home_dir.join("screenshots");
        let instances_count = fs::read_dir(&instances_dir)
            .map(|rd| rd.filter_map(Result::ok).count())
            .unwrap_or(0);
        let screenshots_count = fs::read_dir(&screenshots_dir)
            .map(|rd| rd.filter_map(Result::ok).count())
            .unwrap_or(0);
        let total_bytes = dir_bytes_bounded(&home_dir, 4);
        Self {
            home_dir,
            total_bytes,
            instances_count,
            screenshots_count,
        }
    }

    pub fn formatted_size(&self) -> String {
        let mb = self.total_bytes as f64 / (1024.0 * 1024.0);
        if mb >= 1024.0 {
            format!("{:.2} GB", mb / 1024.0)
        } else {
            format!("{mb:.1} MB")
        }
    }
}

fn dir_bytes_bounded(dir: &Path, depth: usize) -> u64 {
    if depth == 0 {
        return 0;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                sum = sum.saturating_add(meta.len());
            } else if meta.is_dir() {
                sum = sum.saturating_add(dir_bytes_bounded(&entry.path(), depth - 1));
            }
        }
    }
    sum
}

/// Mutable state owned by `ZydraShellView` while the Settings modal is open.
#[derive(Debug, Clone)]
pub struct SettingsModalState {
    pub active_tab: SettingsTab,
    pub active_input: Option<SettingsInputField>,
    pub storage: StorageSummary,
}

impl SettingsModalState {
    pub fn new(home_dir: PathBuf) -> Self {
        Self {
            active_tab: SettingsTab::General,
            active_input: None,
            storage: StorageSummary::scan(home_dir),
        }
    }

    pub fn refresh_storage(&mut self) {
        self.storage = StorageSummary::scan(self.storage.home_dir.clone());
    }
}

/// All actions emitted from the Settings Modal into `ZydraShellView`.
#[derive(Debug, Clone)]
pub enum SettingsAction {
    SelectTab(SettingsTab),
    FocusInput(SettingsInputField),
    SetLocale(LocalePreference),
    SetTheme(ThemePreference),
    SetFleetTableMode(bool),
    ToggleSidebarDefault,
    ToggleInspectorDefault,
    ToggleConsoleDefault,
    SetDefaultRamCapMb(u32),
    SetDefaultGcHeapMb(u32),
    SetDefaultPreset(String),
    ToggleSeatbelt,
    ToggleLazyHeadless,
    RegenerateBearerToken,
    CopyBearerToken,
    ClearBearerToken,
    ToggleDefaultMitm,
    ToggleDefaultSslBypass,
    ClearPreviewCache,
    ResetUiPreferences,
    Close,
}

/// Handle keyboard edits inside Settings Modal (Escape closes; typing updates active text field).
pub fn handle_settings_key_down(
    state: &mut SettingsModalState,
    prefs: &mut UiPreferences,
    event: &KeyDownEvent,
) -> Option<SettingsKeyResult> {
    let key = event.keystroke.key.as_str();
    if key == "escape" {
        return Some(SettingsKeyResult::Close);
    }
    let field = state.active_input?;
    let target = match field {
        SettingsInputField::BearerToken => &mut prefs.api_bearer_token,
        SettingsInputField::DefaultProxy => &mut prefs.default_proxy_url,
    };

    match key {
        "backspace" => {
            if event.keystroke.modifiers.platform {
                target.clear();
            } else {
                target.pop();
            }
            Some(SettingsKeyResult::PrefsMutated)
        }
        "enter" | "return" => {
            state.active_input = None;
            Some(SettingsKeyResult::PrefsMutated)
        }
        _ => {
            if !event.keystroke.modifiers.control && !event.keystroke.modifiers.platform {
                if let Some(ch) = &event.keystroke.key_char {
                    if !ch.chars().all(|c| c.is_control()) && target.len() < 128 {
                        target.push_str(ch);
                        return Some(SettingsKeyResult::PrefsMutated);
                    }
                }
            }
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsKeyResult {
    Close,
    PrefsMutated,
}

/// Render the centered 680×500 native macOS split-pane Settings Modal.
#[allow(clippy::too_many_arguments)]
pub fn render_settings_modal<FAct, FKey>(
    modal: &SettingsModalState,
    prefs: &UiPreferences,
    locale: Locale,
    p: &ZydraPalette,
    focus_handle: &FocusHandle,
    window: &Window,
    on_action: FAct,
    on_key_down: FKey,
) -> AnyElement
where
    FAct: Fn(SettingsAction, &mut Window, &mut gpui::App) + Clone + 'static,
    FKey: Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static,
{
    let t = locale.strings();
    let hover_bg = p.surface_hover;
    let close_backdrop = on_action.clone();
    let close_btn = on_action.clone();
    let is_focused = focus_handle.is_focused(window);

    let sidebar = div()
        .w(px(184.0))
        .flex_shrink_0()
        .h_full()
        .bg(p.sidebar_bg)
        .border_r_1()
        .border_color(p.border)
        .p(px(10.0))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .px(px(8.0))
                        .pt(px(2.0))
                        .pb(px(8.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(zydra_logo_badge(px(20.0)))
                        .child(
                            div()
                                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                .text_size(px(13.5))
                                .text_color(p.text_primary)
                                .child(t.settings_title),
                        ),
                )
                .children(SettingsTab::ALL.into_iter().map(|tab| {
                    let selected = modal.active_tab == tab;
                    let cb = on_action.clone();
                    div()
                        .id(SharedString::from(format!("settings-tab-{tab:?}")))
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
                        .on_click(move |_, win, cx| cb(SettingsAction::SelectTab(tab), win, cx))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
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
                                .text_size(px(11.5))
                                .text_color(if selected { p.coral } else { p.text_muted })
                                .child(tab.icon()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden().whitespace_nowrap()
                                .font(ZydraFonts::ui_font(if selected {
                                    FontWeight::MEDIUM
                                } else {
                                    FontWeight::NORMAL
                                }))
                                .text_size(px(12.0))
                                .text_color(if selected {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                })
                                .child(tab.label(locale)),
                        )
                })),
        )
        .child(
            div()
                .px(px(8.0))
                .pt(px(8.0))
                .border_t_1()
                .border_color(p.border_subtle)
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(10.0))
                .text_color(p.text_muted)
                .child(t.settings_live_applied),
        );

    let body = match modal.active_tab {
        SettingsTab::General => render_general_tab(prefs, locale, p, on_action.clone()),
        SettingsTab::Runtime => render_runtime_tab(prefs, locale, p, on_action.clone()),
        SettingsTab::Network => render_network_tab(
            modal,
            prefs,
            locale,
            p,
            is_focused,
            on_action.clone(),
        ),
        SettingsTab::Storage => render_storage_tab(modal, locale, p, on_action.clone()),
        SettingsTab::Shortcuts => render_shortcuts_tab(locale, p),
    };

    div()
        .id("settings-modal-backdrop")
        .absolute()
        .inset_0()
        .bg(p.overlay_scrim)
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .on_click(move |_, win, cx| close_backdrop(SettingsAction::Close, win, cx))
        .child(
            div()
                .id("settings-modal-dialog")
                .track_focus(focus_handle)
                .on_key_down(on_key_down)
                .on_click(|_, _, cx| cx.stop_propagation())
                .w(px(700.0))
                .h(px(520.0))
                .rounded(px(12.0))
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.border_strong)
                .overflow_hidden()
                .flex()
                .flex_row()
                .child(sidebar)
                .child(
                    // Right panel: Header + Scrollable Content
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(44.0))
                                .flex_shrink_0()
                                .px(px(18.0))
                                .border_b_1()
                                .border_color(p.border)
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                        .text_size(px(14.0))
                                        .text_color(p.text_primary)
                                        .child(modal.active_tab.label(locale)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(desktop_keycap("ESC", p))
                                        .child(
                                            desktop_outlined_button(
                                                "settings-close-btn",
                                                t.btn_close,
                                                p,
                                            )
                                            .on_click(
                                                move |_, win, cx| {
                                                    close_btn(SettingsAction::Close, win, cx)
                                                },
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("settings-content-scroll")
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_y_scroll()
                                .p(px(18.0))
                                .flex()
                                .flex_col()
                                .gap(px(14.0))
                                .child(body),
                        ),
                )
                .with_animation(
                    "settings-modal-enter",
                    command_palette_animation(),
                    |el, d| el.opacity(0.3 + 0.7 * d).mt(px((1.0 - d) * 8.0)),
                ),
        )
        .into_any_element()
}

fn render_general_tab<F>(
    prefs: &UiPreferences,
    locale: Locale,
    p: &ZydraPalette,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut gpui::App) + Clone + 'static,
{
    let t = locale.strings();
    let cb_table = on_action.clone();
    let cb_grid = on_action.clone();
    let cb_sb = on_action.clone();
    let cb_ins = on_action.clone();
    let cb_con = on_action.clone();

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            settings_card(p)
                .child(settings_header(t.settings_language, Some(t.settings_language_desc), p))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(LocalePreference::ALL.into_iter().map(|lp| {
                            let active = prefs.locale == lp;
                            let cb = on_action.clone();
                            desktop_segmented_item(
                                SharedString::from(format!("set-lang-{}", lp.as_str())),
                                lp.native_label(),
                                active,
                                p,
                            )
                            .on_click(move |_, win, cx| {
                                cb(SettingsAction::SetLocale(lp), win, cx);
                            })
                        })),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_appearance, Some(t.settings_appearance_desc), p))
                .child(
                    div()
                        .p(px(3.0))
                        .rounded(px(8.0))
                        .bg(p.canvas_bg)
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .children(ThemePreference::ALL.into_iter().map(|tp| {
                            let active = prefs.theme == tp;
                            let cb = on_action.clone();
                            let label = match tp {
                                ThemePreference::System => format!("{} {}", tp.icon_glyph(), t.theme_auto),
                                ThemePreference::Light => format!("{} {}", tp.icon_glyph(), t.theme_light),
                                ThemePreference::Dark => format!("{} {}", tp.icon_glyph(), t.theme_dark),
                            };
                            desktop_segmented_item(
                                SharedString::from(format!("set-theme-{}", tp.as_str())),
                                label,
                                active,
                                p,
                            )
                            .flex_1()
                            .on_click(move |_, win, cx| {
                                cb(SettingsAction::SetTheme(tp), win, cx);
                            })
                        })),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_default_view, None, p))
                .child(
                    div()
                        .p(px(3.0))
                        .rounded(px(8.0))
                        .bg(p.canvas_bg)
                        .border_1()
                        .border_color(p.border)
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .child(
                            desktop_segmented_item(
                                "set-view-table",
                                t.view_table,
                                prefs.fleet_table_mode,
                                p,
                            )
                            .flex_1()
                            .on_click(move |_, win, cx| {
                                cb_table(SettingsAction::SetFleetTableMode(true), win, cx)
                            }),
                        )
                        .child(
                            desktop_segmented_item(
                                "set-view-grid",
                                t.view_grid,
                                !prefs.fleet_table_mode,
                                p,
                            )
                            .flex_1()
                            .on_click(move |_, win, cx| {
                                cb_grid(SettingsAction::SetFleetTableMode(false), win, cx)
                            }),
                        ),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_default_panes, None, p))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(settings_toggle_chip(
                            "set-pane-sidebar",
                            "Sidebar (⌘\\)",
                            prefs.sidebar_open,
                            p,
                            move |_, win, cx| cb_sb(SettingsAction::ToggleSidebarDefault, win, cx),
                        ))
                        .child(settings_toggle_chip(
                            "set-pane-inspector",
                            "Inspector (⌘I)",
                            prefs.inspector_open,
                            p,
                            move |_, win, cx| cb_ins(SettingsAction::ToggleInspectorDefault, win, cx),
                        ))
                        .child(settings_toggle_chip(
                            "set-pane-console",
                            "Console (⌘J)",
                            prefs.console_open,
                            p,
                            move |_, win, cx| cb_con(SettingsAction::ToggleConsoleDefault, win, cx),
                        )),
                ),
        )
        .into_any_element()
}

fn render_runtime_tab<F>(
    prefs: &UiPreferences,
    locale: Locale,
    p: &ZydraPalette,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut gpui::App) + Clone + 'static,
{
    let t = locale.strings();
    let cb_sb = on_action.clone();
    let cb_lazy = on_action.clone();

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            settings_card(p)
                .child(settings_header(t.settings_ram_cap, Some("< 500 MB budget target per simple APK"), p))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .children([256u32, 384, 512, 768].into_iter().map(|mb| {
                            let active = prefs.default_ram_cap_mb == mb;
                            let cb = on_action.clone();
                            desktop_segmented_item(
                                SharedString::from(format!("set-ram-{mb}")),
                                format!("{mb} MB"),
                                active,
                                p,
                            )
                            .flex_1()
                            .on_click(move |_, win, cx| {
                                cb(SettingsAction::SetDefaultRamCapMb(mb), win, cx)
                            })
                        })),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_gc_heap, None, p))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .children([128u32, 192, 256, 384].into_iter().map(|mb| {
                            let active = prefs.default_gc_heap_mb == mb;
                            let cb = on_action.clone();
                            desktop_segmented_item(
                                SharedString::from(format!("set-gc-{mb}")),
                                format!("{mb} MB"),
                                active,
                                p,
                            )
                            .flex_1()
                            .on_click(move |_, win, cx| {
                                cb(SettingsAction::SetDefaultGcHeapMb(mb), win, cx)
                            })
                        })),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_default_preset, None, p))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(DevicePreset::ALL.iter().copied().map(|preset| {
                            let name = preset.display_name();
                            let active = prefs.default_preset.eq_ignore_ascii_case(name);
                            let cb = on_action.clone();
                            desktop_segmented_item(
                                SharedString::from(format!("set-preset-{preset:?}")),
                                name,
                                active,
                                p,
                            )
                            .on_click(move |_, win, cx| {
                                cb(SettingsAction::SetDefaultPreset(name.to_string()), win, cx)
                            })
                        })),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_toggle_row(
                    "set-seatbelt",
                    t.settings_seatbelt,
                    t.settings_seatbelt_desc,
                    prefs.sandbox_seatbelt_enabled,
                    p,
                    move |_, win, cx| cb_sb(SettingsAction::ToggleSeatbelt, win, cx),
                ))
                .child(div().h(px(1.0)).w_full().bg(p.border_subtle))
                .child(settings_toggle_row(
                    "set-lazy-headless",
                    t.settings_lazy_headless,
                    t.settings_lazy_headless_desc,
                    prefs.lazy_headless_render,
                    p,
                    move |_, win, cx| cb_lazy(SettingsAction::ToggleLazyHeadless, win, cx),
                )),
        )
        .into_any_element()
}

fn render_network_tab<F>(
    modal: &SettingsModalState,
    prefs: &UiPreferences,
    locale: Locale,
    p: &ZydraPalette,
    modal_focused: bool,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut gpui::App) + Clone + 'static,
{
    let t = locale.strings();
    let token_focused = modal_focused && modal.active_input == Some(SettingsInputField::BearerToken);
    let proxy_focused = modal_focused && modal.active_input == Some(SettingsInputField::DefaultProxy);

    let cb_focus_tok = on_action.clone();
    let cb_regen = on_action.clone();
    let cb_copy = on_action.clone();
    let cb_clear_tok = on_action.clone();
    let cb_focus_proxy = on_action.clone();
    let cb_mitm = on_action.clone();
    let cb_ssl = on_action.clone();

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            settings_card(p)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                .text_size(px(12.5))
                                .text_color(p.text_primary)
                                .child(t.settings_api_port),
                        )
                        .child(desktop_coral_badge(
                            format!("127.0.0.1:{}", prefs.api_port),
                            p,
                        )),
                )
                .child(div().h(px(1.0)).w_full().bg(p.border_subtle))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                .text_size(px(12.5))
                                .text_color(p.text_primary)
                                .child(t.settings_adb_port),
                        )
                        .child(desktop_badge(format!("127.0.0.1:{}", prefs.adb_port), p)),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_bearer_token, None, p))
                .child(
                    div()
                        .id("settings-bearer-input")
                        .w_full()
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(p.input_bg)
                        .border_1()
                        .border_color(if token_focused { p.coral } else { p.border })
                        .cursor_text()
                        .on_click(move |_, win, cx| {
                            cb_focus_tok(
                                SettingsAction::FocusInput(SettingsInputField::BearerToken),
                                win,
                                cx,
                            )
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(11.5))
                                .text_color(if prefs.api_bearer_token.is_empty() {
                                    p.text_muted
                                } else {
                                    p.text_primary
                                })
                                .overflow_hidden().whitespace_nowrap()
                                .child(if prefs.api_bearer_token.is_empty() {
                                    t.settings_bearer_placeholder.to_string()
                                } else {
                                    prefs.api_bearer_token.clone()
                                }),
                        )
                        .children(token_focused.then(|| {
                            blinking_caret("settings-bearer-caret", px(13.0), p)
                        })),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(
                            desktop_outlined_button("set-regen-tok", t.settings_regenerate, p)
                                .on_click(move |_, win, cx| {
                                    cb_regen(SettingsAction::RegenerateBearerToken, win, cx)
                                }),
                        )
                        .child(
                            desktop_outlined_button("set-copy-tok", t.btn_copy, p).on_click(
                                move |_, win, cx| {
                                    cb_copy(SettingsAction::CopyBearerToken, win, cx)
                                },
                            ),
                        )
                        .child(
                            desktop_outlined_button("set-clear-tok", t.btn_clear, p).on_click(
                                move |_, win, cx| {
                                    cb_clear_tok(SettingsAction::ClearBearerToken, win, cx)
                                },
                            ),
                        ),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_default_proxy, None, p))
                .child(
                    div()
                        .id("settings-proxy-input")
                        .w_full()
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(7.0))
                        .bg(p.input_bg)
                        .border_1()
                        .border_color(if proxy_focused { p.coral } else { p.border })
                        .cursor_text()
                        .on_click(move |_, win, cx| {
                            cb_focus_proxy(
                                SettingsAction::FocusInput(SettingsInputField::DefaultProxy),
                                win,
                                cx,
                            )
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .overflow_hidden()
                        .child(
                            div()
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(11.5))
                                .text_color(if prefs.default_proxy_url.is_empty() {
                                    p.text_muted
                                } else {
                                    p.text_primary
                                })
                                .overflow_hidden().whitespace_nowrap()
                                .child(if prefs.default_proxy_url.is_empty() {
                                    "http://127.0.0.1:8080 or socks5://127.0.0.1:1080".to_string()
                                } else {
                                    prefs.default_proxy_url.clone()
                                }),
                        )
                        .children(proxy_focused.then(|| {
                            blinking_caret("settings-proxy-caret", px(13.0), p)
                        })),
                )
                .child(settings_toggle_row(
                    "set-default-mitm",
                    t.settings_default_mitm,
                    "Dynamic per-instance ECDSA P-256 MITM CA",
                    prefs.default_mitm_enabled,
                    p,
                    move |_, win, cx| cb_mitm(SettingsAction::ToggleDefaultMitm, win, cx),
                ))
                .child(settings_toggle_row(
                    "set-default-ssl",
                    t.settings_default_ssl_bypass,
                    "Injects HookKind::SslPinningBypass on launch",
                    prefs.default_ssl_bypass,
                    p,
                    move |_, win, cx| cb_ssl(SettingsAction::ToggleDefaultSslBypass, win, cx),
                )),
        )
        .into_any_element()
}

fn render_storage_tab<F>(
    modal: &SettingsModalState,
    locale: Locale,
    p: &ZydraPalette,
    on_action: F,
) -> AnyElement
where
    F: Fn(SettingsAction, &mut Window, &mut gpui::App) + Clone + 'static,
{
    let t = locale.strings();
    let cb_clear = on_action.clone();
    let cb_reset = on_action.clone();

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            settings_card(p)
                .child(settings_header(t.settings_home_dir, None, p))
                .child(
                    div()
                        .w_full()
                        .p(px(9.0))
                        .rounded(px(7.0))
                        .bg(p.console_bg)
                        .border_1()
                        .border_color(p.border_subtle)
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.0))
                        .text_color(p.text_primary)
                        .overflow_hidden().whitespace_nowrap()
                        .child(modal.storage.home_dir.display().to_string()),
                ),
        )
        .child(
            settings_card(p)
                .child(settings_header(t.settings_disk_usage, None, p))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
                        .child(storage_stat_box("TOTAL DISK", &modal.storage.formatted_size(), p))
                        .child(storage_stat_box(
                            "INSTANCES",
                            &modal.storage.instances_count.to_string(),
                            p,
                        ))
                        .child(storage_stat_box(
                            "SCREENSHOTS",
                            &modal.storage.screenshots_count.to_string(),
                            p,
                        )),
                ),
        )
        .child(
            settings_card(p).child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        desktop_outlined_button("set-clear-cache", t.settings_clear_cache, p)
                            .on_click(move |_, win, cx| {
                                cb_clear(SettingsAction::ClearPreviewCache, win, cx)
                            }),
                    )
                    .child(
                        desktop_outlined_button("set-reset-prefs", t.settings_reset_prefs, p)
                            .on_click(move |_, win, cx| {
                                cb_reset(SettingsAction::ResetUiPreferences, win, cx)
                            }),
                    ),
            ),
        )
        .into_any_element()
}

fn render_shortcuts_tab(locale: Locale, p: &ZydraPalette) -> AnyElement {
    let t = locale.strings();
    let shortcuts = [
        ("⌘K", "Command Palette"),
        ("⌘N", t.btn_new_instance),
        ("⌘,", t.settings_title),
        ("⌘\\", "Toggle Sidebar"),
        ("⌘I", "Toggle Inspector"),
        ("⌘J", t.status_console),
        ("⌘⇧T", "Cycle Theme (Auto / Light / Dark)"),
        ("⌘1–9", "Jump to Instance #1–#9"),
        ("ESC", "Close Modal / Palette"),
    ];

    div()
        .w_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(
            settings_card(p)
                .child(desktop_section_label(t.settings_shortcuts_heading, p))
                .children(shortcuts.into_iter().map(|(keys, desc)| {
                    div()
                        .w_full()
                        .py(px(3.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden().whitespace_nowrap()
                                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                .text_size(px(12.0))
                                .text_color(p.text_secondary)
                                .child(desc),
                        )
                        .child(desktop_keycap(keys, p))
                })),
        )
        .child(
            settings_card(p)
                .child(desktop_section_label(t.settings_about_heading, p))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(zydra_logo_badge(px(38.0)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                        .text_size(px(13.5))
                                        .text_color(p.text_primary)
                                        .child("Zydra v0.1.0 · Native Android 14 (API 34)"),
                                )
                                .child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.5))
                                        .text_color(p.text_muted)
                                        .child("Rust DEX VM + Cranelift ARM64 + Vello/wgpu + GPUI · Apache-2.0"),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

fn settings_card(p: &ZydraPalette) -> gpui::Div {
    div()
        .w_full()
        .flex_shrink_0()
        .p(px(14.0))
        .rounded(px(10.0))
        .bg(p.surface_bg)
        .border_1()
        .border_color(p.border)
        .overflow_hidden()
        .flex()
        .flex_col()
        .gap(px(10.0))
}

fn settings_header(title: &str, desc: Option<&str>, p: &ZydraPalette) -> gpui::Div {
    let mut box_div = div().w_full().min_w_0().flex().flex_col().gap(px(2.0)).child(
        div()
            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
            .text_size(px(12.5))
            .text_color(p.text_primary)
            .child(title.to_string()),
    );
    if let Some(d) = desc {
        box_div = box_div.child(
            div()
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(d.to_string()),
        );
    }
    box_div
}

fn settings_toggle_chip(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    p: &ZydraPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(7.0))
        .bg(if enabled { p.coral_soft } else { p.canvas_bg })
        .border_1()
        .border_color(if enabled { p.coral_border } else { p.border })
        .cursor_pointer()
        .on_click(on_click)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div()
                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                .text_size(px(11.5))
                .text_color(if enabled { p.coral } else { p.text_secondary })
                .child(label),
        )
        .child(
            div()
                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                .text_size(px(10.0))
                .text_color(if enabled { p.coral } else { p.text_muted })
                .child(if enabled { "ON" } else { "OFF" }),
        )
}

fn settings_toggle_row(
    id: &'static str,
    title: &str,
    desc: &str,
    enabled: bool,
    p: &ZydraPalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .cursor_pointer()
        .on_click(on_click)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                        .text_size(px(12.5))
                        .text_color(p.text_primary)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                        .text_size(px(11.0))
                        .text_color(p.text_muted)
                        .child(desc.to_string()),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .px(px(9.0))
                .py(px(3.0))
                .rounded(px(9999.0))
                .bg(if enabled { p.coral_soft } else { p.badge_bg })
                .border_1()
                .border_color(if enabled { p.coral_border } else { p.border })
                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                .text_size(px(10.5))
                .text_color(if enabled { p.coral } else { p.text_muted })
                .child(if enabled { "ON" } else { "OFF" }),
        )
}

fn storage_stat_box(label: &str, value: &str, p: &ZydraPalette) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(p.canvas_bg)
        .border_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(desktop_section_label(label.to_string(), p))
        .child(
            div()
                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                .text_size(px(14.0))
                .text_color(p.text_primary)
                .overflow_hidden().whitespace_nowrap()
                .child(value.to_string()),
        )
}
