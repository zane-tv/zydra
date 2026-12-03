//! Raycast / Linear-style `⌘K` Command Palette for keyboard-first macOS desktop control.

use gpui::{
    AnimationExt, AnyElement, ClickEvent, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use zydra_theme::{
    Locale, LocalePreference, ThemePreference, ZydraColors, ZydraFonts, ZydraPalette,
    blinking_caret, command_palette_animation, desktop_badge, desktop_keycap,
    desktop_section_label, status_dot_animated,
};
use zydra_types::{InstanceId, InstanceProfile, InstanceStatus};

/// Action executed when selecting an item from the `⌘K` Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteCommand {
    OpenInstance(InstanceId),
    StartOrStopInstance { id: InstanceId, currently_running: bool },
    CreateNewInstance,
    OpenSettings,
    InstallApkDialog,
    SwitchToFleet,
    SwitchToApps,
    SwitchToApiMcp,
    SetFleetTableMode(bool),
    SetTheme(ThemePreference),
    SetLocale(LocalePreference),
    ToggleSidebar,
    ToggleInspector,
    ToggleConsole,
    RefreshAll,
}

#[derive(Debug, Clone)]
pub struct PaletteItem {
    pub id: String,
    pub group: &'static str,
    pub title: String,
    pub subtitle: String,
    pub shortcut: Option<&'static str>,
    pub status_dot: Option<InstanceStatus>,
    pub command: PaletteCommand,
}

/// Interactive state for the `⌘K` Command Palette modal.
#[derive(Debug, Clone, Default)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteKeyOutcome {
    None,
    Updated,
    Execute(PaletteCommand),
    Close,
}

impl CommandPaletteState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the filtered command catalog combining live instances and global desktop commands.
    pub fn filtered_items(&self, instances: &[InstanceProfile]) -> Vec<PaletteItem> {
        let mut items = Vec::with_capacity(instances.len() + 14);

        for (idx, prof) in instances.iter().enumerate() {
            let running = matches!(
                prof.status,
                InstanceStatus::Running | InstanceStatus::Headless | InstanceStatus::Starting
            );
            let shortcut = match idx {
                0 => Some("⌘1"),
                1 => Some("⌘2"),
                2 => Some("⌘3"),
                3 => Some("⌘4"),
                4 => Some("⌘5"),
                5 => Some("⌘6"),
                6 => Some("⌘7"),
                7 => Some("⌘8"),
                8 => Some("⌘9"),
                _ => None,
            };
            items.push(PaletteItem {
                id: format!("open-{}", prof.id.as_str()),
                group: "INSTANCES",
                title: prof.name.clone(),
                subtitle: format!(
                    "{} · API {} · {}",
                    prof.identity.model,
                    prof.identity.sdk_int,
                    prof.id.as_str()
                ),
                shortcut,
                status_dot: Some(prof.status),
                command: PaletteCommand::OpenInstance(prof.id.clone()),
            });
            items.push(PaletteItem {
                id: format!("power-{}", prof.id.as_str()),
                group: "INSTANCE ACTIONS",
                title: if running {
                    format!("Stop {}", prof.name)
                } else {
                    format!("Start {}", prof.name)
                },
                subtitle: format!("Instance {}", prof.id.as_str()),
                shortcut: None,
                status_dot: Some(prof.status),
                command: PaletteCommand::StartOrStopInstance {
                    id: prof.id.clone(),
                    currently_running: running,
                },
            });
        }

        let builtins = [
            PaletteItem {
                id: "cmd-new-instance".into(),
                group: "ACTIONS",
                title: "New Android 14 Instance".into(),
                subtitle: "Create isolated arm64-v8a profile with preset".into(),
                shortcut: Some("⌘N"),
                status_dot: None,
                command: PaletteCommand::CreateNewInstance,
            },
            PaletteItem {
                id: "cmd-open-settings".into(),
                group: "ACTIONS",
                title: "Open Settings (Language, Theme, Budgets, API)".into(),
                subtitle: "Configure 6 languages, RAM caps, Seatbelt & Bearer token".into(),
                shortcut: Some("⌘,"),
                status_dot: None,
                command: PaletteCommand::OpenSettings,
            },
            PaletteItem {
                id: "cmd-lang-vi".into(),
                group: "LANGUAGE",
                title: "Language: Tiếng Việt".into(),
                subtitle: "Chuyển giao diện sang Tiếng Việt".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SetLocale(LocalePreference::Vi),
            },
            PaletteItem {
                id: "cmd-lang-en".into(),
                group: "LANGUAGE",
                title: "Language: English".into(),
                subtitle: "Switch desktop UI to English".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SetLocale(LocalePreference::En),
            },
            PaletteItem {
                id: "cmd-install-apk".into(),
                group: "ACTIONS",
                title: "Install APK / Split Bundle…".into(),
                subtitle: "Open picker for .apk, .apks, .xapk, .apkm".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::InstallApkDialog,
            },
            PaletteItem {
                id: "cmd-view-table".into(),
                group: "VIEW",
                title: "Fleet View: Dense Table".into(),
                subtitle: "OrbStack-style compact 20-instance table".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SetFleetTableMode(true),
            },
            PaletteItem {
                id: "cmd-view-grid".into(),
                group: "VIEW",
                title: "Fleet View: Live Preview Grid".into(),
                subtitle: "Compact device cards with sparklines & previews".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SetFleetTableMode(false),
            },
            PaletteItem {
                id: "cmd-nav-fleet".into(),
                group: "NAVIGATION",
                title: "Go to Fleet Overview".into(),
                subtitle: "Telemetry bento & all virtual devices".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SwitchToFleet,
            },
            PaletteItem {
                id: "cmd-nav-apps".into(),
                group: "NAVIGATION",
                title: "Go to Apps Library".into(),
                subtitle: "Installed packages across all instances".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SwitchToApps,
            },
            PaletteItem {
                id: "cmd-nav-api".into(),
                group: "NAVIGATION",
                title: "Go to API, ADB & MCP".into(),
                subtitle: "Claude MCP stdio/HTTP, REST :7777, ADB :5037".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SwitchToApiMcp,
            },
            PaletteItem {
                id: "cmd-theme-system".into(),
                group: "APPEARANCE",
                title: "Theme: Follow macOS System (Auto)".into(),
                subtitle: "Sync Warm-Alabaster / Warm-Obsidian automatically".into(),
                shortcut: Some("⌘⇧T"),
                status_dot: None,
                command: PaletteCommand::SetTheme(ThemePreference::System),
            },
            PaletteItem {
                id: "cmd-theme-dark".into(),
                group: "APPEARANCE",
                title: "Theme: Warm-Obsidian Dark".into(),
                subtitle: "Anodized dark charcoal & ivory ink".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SetTheme(ThemePreference::Dark),
            },
            PaletteItem {
                id: "cmd-theme-light".into(),
                group: "APPEARANCE",
                title: "Theme: Warm-Alabaster Light".into(),
                subtitle: "Warm macOS paper & crisp hairlines".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::SetTheme(ThemePreference::Light),
            },
            PaletteItem {
                id: "cmd-toggle-sidebar".into(),
                group: "LAYOUT",
                title: "Toggle Left Sidebar".into(),
                subtitle: "Show or hide live instances rail".into(),
                shortcut: Some("⌘\\"),
                status_dot: None,
                command: PaletteCommand::ToggleSidebar,
            },
            PaletteItem {
                id: "cmd-toggle-inspector".into(),
                group: "LAYOUT",
                title: "Toggle Right Inspector".into(),
                subtitle: "Network, GPS, Identity, Snapshots, UI Tree, Hooks".into(),
                shortcut: Some("⌘I"),
                status_dot: None,
                command: PaletteCommand::ToggleInspector,
            },
            PaletteItem {
                id: "cmd-toggle-console".into(),
                group: "LAYOUT",
                title: "Toggle Bottom Developer Console".into(),
                subtitle: "Logcat, ADB Shell & HTTP Inspector".into(),
                shortcut: Some("⌘J"),
                status_dot: None,
                command: PaletteCommand::ToggleConsole,
            },
            PaletteItem {
                id: "cmd-refresh".into(),
                group: "ACTIONS",
                title: "Refresh Fleet & Daemon Telemetry".into(),
                subtitle: "Re-sync instance profiles, RAM budget and frames".into(),
                shortcut: None,
                status_dot: None,
                command: PaletteCommand::RefreshAll,
            },
        ];
        items.extend(builtins);

        let q = self.query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return items;
        }

        items
            .into_iter()
            .filter(|item| {
                item.title.to_ascii_lowercase().contains(&q)
                    || item.subtitle.to_ascii_lowercase().contains(&q)
                    || item.group.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        instances: &[InstanceProfile],
    ) -> PaletteKeyOutcome {
        let items = self.filtered_items(instances);
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => PaletteKeyOutcome::Close,
            "down" => {
                if !items.is_empty() {
                    self.selected_index = (self.selected_index + 1) % items.len();
                }
                PaletteKeyOutcome::Updated
            }
            "up" => {
                if !items.is_empty() {
                    self.selected_index = if self.selected_index == 0 {
                        items.len() - 1
                    } else {
                        self.selected_index - 1
                    };
                }
                PaletteKeyOutcome::Updated
            }
            "enter" | "return" => {
                let idx = self.selected_index.min(items.len().saturating_sub(1));
                if let Some(item) = items.get(idx) {
                    PaletteKeyOutcome::Execute(item.command.clone())
                } else {
                    PaletteKeyOutcome::Close
                }
            }
            "backspace" => {
                if event.keystroke.modifiers.platform {
                    self.query.clear();
                } else {
                    self.query.pop();
                }
                self.selected_index = 0;
                PaletteKeyOutcome::Updated
            }
            _ => {
                if !event.keystroke.modifiers.control && !event.keystroke.modifiers.platform {
                    if let Some(ch) = &event.keystroke.key_char {
                        if !ch.chars().all(|c| c.is_control()) && self.query.len() < 80 {
                            self.query.push_str(ch);
                            self.selected_index = 0;
                            return PaletteKeyOutcome::Updated;
                        }
                    }
                }
                PaletteKeyOutcome::None
            }
        }
    }
}

/// Render the centered `⌘K` Command Palette overlay styled natively for Light & Dark modes.
#[allow(clippy::too_many_arguments)]
pub fn render_command_palette<FKey, FClose, FExec>(
    palette_state: &CommandPaletteState,
    instances: &[InstanceProfile],
    focus_handle: &FocusHandle,
    locale: Locale,
    p: &ZydraPalette,
    on_key_down: FKey,
    on_close: FClose,
    on_execute: FExec,
) -> AnyElement
where
    FKey: Fn(&KeyDownEvent, &mut Window, &mut gpui::App) + 'static,
    FClose: Fn(&ClickEvent, &mut Window, &mut gpui::App) + Clone + 'static,
    FExec: Fn(PaletteCommand, &mut Window, &mut gpui::App) + Clone + 'static,
{
    let t = locale.strings();
    let items = palette_state.filtered_items(instances);
    let clamped_idx = if items.is_empty() {
        0
    } else {
        palette_state.selected_index.min(items.len() - 1)
    };
    let close_backdrop = on_close.clone();

    let query_text = if palette_state.query.is_empty() {
        t.palette_placeholder.to_string()
    } else {
        palette_state.query.clone()
    };
    let query_color = if palette_state.query.is_empty() {
        p.text_muted
    } else {
        p.text_primary
    };

    let visible_items: Vec<(usize, PaletteItem)> = items.into_iter().enumerate().take(10).collect();

    div()
        .id("command-palette-backdrop")
        .absolute()
        .inset_0()
        .bg(p.overlay_scrim)
        .flex()
        .flex_col()
        .items_center()
        .pt(px(88.0))
        .px(px(24.0))
        .on_click(move |ev, win, cx| close_backdrop(ev, win, cx))
        .child(
            div()
                .id("command-palette-dialog")
                .track_focus(focus_handle)
                .on_key_down(on_key_down)
                .on_click(|_, _, cx| cx.stop_propagation())
                .w(px(580.0))
                .rounded(px(12.0))
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.border_strong)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    // Search header row
                    div()
                        .h(px(46.0))
                        .px(px(14.0))
                        .border_b_1()
                        .border_color(p.border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .flex_1()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                        .text_size(px(13.0))
                                        .text_color(p.coral)
                                        .child("⌘"),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(2.0))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                                .text_size(px(13.5))
                                                .text_color(query_color)
                                                .overflow_hidden().whitespace_nowrap()
                                                .child(query_text),
                                        )
                                        .child(blinking_caret(
                                            "command-palette-caret",
                                            px(15.0),
                                            p,
                                        )),
                                ),
                        )
                        .child(desktop_keycap("ESC", p)),
                )
                .child(
                    // Results list
                    div()
                        .p(px(6.0))
                        .max_h(px(360.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(if visible_items.is_empty() {
                            vec![
                                div()
                                    .px(px(12.0))
                                    .py(px(20.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                    .text_size(px(12.5))
                                    .text_color(p.text_muted)
                                    .child(t.palette_empty)
                                    .into_any_element(),
                            ]
                        } else {
                            let mut rendered = Vec::new();
                            let mut last_group: Option<&str> = None;
                            for (idx, item) in visible_items {
                                if last_group != Some(item.group) {
                                    last_group = Some(item.group);
                                    rendered.push(
                                        div()
                                            .px(px(10.0))
                                            .pt(px(6.0))
                                            .pb(px(3.0))
                                            .child(desktop_section_label(item.group, p))
                                            .into_any_element(),
                                    );
                                }
                                let selected = idx == clamped_idx;
                                let hover_bg = p.surface_hover;
                                let cmd = item.command.clone();
                                let exec_cb = on_execute.clone();

                                let dot_el = item.status_dot.map(|st| {
                                    let (color, pulse) = match st {
                                        InstanceStatus::Running | InstanceStatus::Headless => {
                                            (p.sprout, true)
                                        }
                                        InstanceStatus::Starting => (p.sunbeam, true),
                                        InstanceStatus::Error => (p.ember, false),
                                        _ => (p.text_muted, false),
                                    };
                                    status_dot_animated(
                                        SharedString::from(format!("pal-dot-{}", item.id)),
                                        color,
                                        pulse,
                                    )
                                });

                                let mut row = div()
                                    .id(SharedString::from(format!("pal-row-{}", item.id)))
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(7.0))
                                    .bg(if selected {
                                        p.surface_active
                                    } else {
                                        ZydraColors::transparent()
                                    })
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_click(move |_, win, cx| exec_cb(cmd.clone(), win, cx))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0));

                                let mut left = div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_1()
                                    .overflow_hidden();

                                if let Some(d) = dot_el {
                                    left = left.child(d);
                                }

                                left = left.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(1.0))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                                .text_size(px(12.5))
                                                .text_color(p.text_primary)
                                                .overflow_hidden().whitespace_nowrap()
                                                .child(item.title),
                                        )
                                        .child(
                                            div()
                                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                                .text_size(px(10.5))
                                                .text_color(p.text_muted)
                                                .overflow_hidden().whitespace_nowrap()
                                                .child(item.subtitle),
                                        ),
                                );

                                row = row.child(left);
                                if let Some(sc) = item.shortcut {
                                    row = row.child(desktop_keycap(sc, p));
                                } else if selected {
                                    row = row.child(desktop_badge("↵", p));
                                }
                                rendered.push(row.into_any_element());
                            }
                            rendered
                        }),
                )
                .child(
                    // Crisp desktop footer hint strip
                    div()
                        .h(px(30.0))
                        .px(px(12.0))
                        .bg(p.sidebar_bg)
                        .border_t_1()
                        .border_color(p.border)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(desktop_keycap("↑↓", p))
                                .child(
                                    div()
                                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                        .text_size(px(11.0))
                                        .text_color(p.text_muted)
                                        .child(t.palette_navigate),
                                )
                                .child(desktop_keycap("↵", p))
                                .child(
                                    div()
                                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                        .text_size(px(11.0))
                                        .text_color(p.text_muted)
                                        .child(t.palette_run),
                                ),
                        )
                        .child(
                            div()
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(10.5))
                                .text_color(p.text_muted)
                                .child("Zydra Command Palette"),
                        ),
                )
                .with_animation(
                    "command-palette-enter",
                    command_palette_animation(),
                    |el, d| el.opacity(0.3 + 0.7 * d).mt(px((1.0 - d) * -8.0)),
                ),
        )
        .into_any_element()
}
