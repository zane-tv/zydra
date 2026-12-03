//! Bottom Collapsible Developer Console (`220px`) for [`crate::FocusPlayerView`].
//!
//! Flush bottom pane under the interactive device stage (`p.console_bg`, `1px` top border
//! `p.border`, `32px` header bar on `p.console_header_bg`), adapting cleanly to both:
//! - Warm-Obsidian Dark mode (`#0d0d10` console with crisp light syntax tokens)
//! - Warm-Alabaster Light mode (`#f5f4f0` console with crisp dark-ink syntax tokens)
//!
//! Includes:
//! - `Logcat` (level filter pills `V/D/I/W/E`, `Clear`, color-coded stream)
//! - `ADB Shell` (quick command strip, live command stream, interactive keyboard prompt)
//! - `HTTP Inspector` (captured MITM requests + expandable response header pane)

use crate::i18n::player_copy;
use crate::state::{AdbKeyOutcome, DeveloperTerminalTab, PlayerAction, PlayerState};
use crate::view::FocusPlayerView;
use gpui::{
    AnimationExt, AnyElement, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use zydra_theme::{
    ZydraColors, ZydraFonts, ZydraPalette, blinking_caret, desktop_badge, desktop_coral_badge,
    desktop_panel_animation, desktop_segmented_item, desktop_toolbar_button,
};
use zydra_types::LogLevel;

/// Fixed height of the flush Bottom Collapsible Developer Console.
pub const CONSOLE_HEIGHT_PX: f32 = 220.0;

/// Render the flush bottom Developer Console (`220px`, shown when `state.terminal_expanded == true`).
pub fn render_developer_terminal(
    state: &PlayerState,
    adb_focus_handle: &FocusHandle,
    p: &ZydraPalette,
    window: &Window,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let tab = state.active_terminal_tab;
    let epoch = state.terminal_tab_epoch;
    let panel_epoch = state.console_epoch;

    let body: AnyElement = match tab {
        DeveloperTerminalTab::Logcat => render_logcat_tab(state, p).into_any_element(),
        DeveloperTerminalTab::AdbShell => {
            render_adb_shell_tab(state, adb_focus_handle, p, window, cx).into_any_element()
        }
        DeveloperTerminalTab::HttpInspector => render_http_tab(state, p, cx).into_any_element(),
    };

    div()
        .w_full()
        .min_w_0()
        .h(px(CONSOLE_HEIGHT_PX))
        .flex_shrink_0()
        .bg(p.console_bg)
        .border_t_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(render_console_header(state, p, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(body)
                        .with_animation(
                            SharedString::from(format!("dev-body-{tab:?}-{epoch}")),
                            desktop_panel_animation(),
                            |el, d| el.opacity(0.35 + 0.65 * d),
                        ),
                ),
        )
        .with_animation(
            SharedString::from(format!("console-panel-{panel_epoch}")),
            desktop_panel_animation(),
            |el, d| el.opacity(0.25 + 0.75 * d),
        )
}

/// Crisp `32px` flush header bar (`p.console_header_bg`, `1px` bottom border `p.border`).
fn render_console_header(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let t = state.strings();
    let pc = player_copy(state.locale);
    let tab = state.active_terminal_tab;
    let min_level = state.logcat_min_level;
    let adb_endpoint = state
        .profile
        .adb_port
        .map(|port| format!("127.0.0.1:{port}"))
        .unwrap_or_else(|| state.profile.id.as_str().to_string());

    let right_controls: AnyElement = match tab {
        DeveloperTerminalTab::Logcat => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(
                // Compact V / D / I / W / E level filter pills
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(1.5))
                    .bg(p.console_bg)
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(p.border)
                    .p(px(1.5))
                    .children(
                        [
                            LogLevel::Verbose,
                            LogLevel::Debug,
                            LogLevel::Info,
                            LogLevel::Warn,
                            LogLevel::Error,
                        ]
                        .into_iter()
                        .map(|lvl| {
                            desktop_segmented_item(
                                SharedString::from(format!("log-lvl-{lvl:?}")),
                                lvl.short_char().to_string(),
                                min_level == lvl,
                                p,
                            )
                            .h(px(19.0))
                            .px(px(6.0))
                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                            .text_size(px(10.5))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state_mut().logcat_min_level = lvl;
                                cx.notify();
                            }))
                        }),
                    ),
            )
            .child(
                desktop_toolbar_button("logcat-clear", t.btn_clear, false, p)
                    .h(px(22.0))
                    .px(px(7.0))
                    .text_size(px(11.0))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state_mut().logcat.clear();
                        let id = this.state().profile.id.clone();
                        this.emit_action(PlayerAction::ClearLogcat(id), window, cx);
                        cx.notify();
                    })),
            )
            .into_any_element(),
        DeveloperTerminalTab::AdbShell => div()
            .max_w(px(160.0))
            .min_w_0()
            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
            .text_size(px(10.5))
            .text_color(p.text_muted)
            .overflow_hidden().whitespace_nowrap()
            .child(adb_endpoint.clone())
            .into_any_element(),
        DeveloperTerminalTab::HttpInspector => div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(if state.profile.network.mitm_enabled {
                desktop_coral_badge(pc.console_mitm_active, p).flex_shrink_0()
            } else {
                desktop_badge(pc.console_mitm_off, p).flex_shrink_0()
            })
            .child(
                desktop_toolbar_button("http-clear", t.btn_clear, false, p)
                    .h(px(22.0))
                    .px(px(7.0))
                    .text_size(px(11.0))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.state_mut().http_traffic.clear();
                        this.state_mut().selected_http_id = None;
                        let id = this.state().profile.id.clone();
                        this.emit_action(PlayerAction::ClearHttpTraffic(id), window, cx);
                        cx.notify();
                    })),
            )
            .into_any_element(),
    };

    div()
        .w_full()
        .min_w_0()
        .h(px(32.0))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(p.console_header_bg)
        .border_b_1()
        .border_color(p.border)
        .px(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            // Left: compact segmented console tabs
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .children(DeveloperTerminalTab::ALL.into_iter().map(|console_tab| {
                    let active = tab == console_tab;
                    let suffix = match console_tab {
                        DeveloperTerminalTab::Logcat => {
                            format!(" ({})", state.filtered_logcat().len())
                        }
                        DeveloperTerminalTab::AdbShell => String::new(),
                        DeveloperTerminalTab::HttpInspector => {
                            format!(" ({})", state.http_traffic.len())
                        }
                    };
                    desktop_segmented_item(
                        SharedString::from(format!("dev-tab-{console_tab:?}")),
                        format!("{}{suffix}", console_tab.localized_label(t)),
                        active,
                        p,
                    )
                    .px(px(7.0))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state_mut().select_terminal_tab(console_tab);
                        cx.notify();
                    }))
                })),
        )
        .child(
            // Right: context controls + localized Close button
            div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(right_controls)
                .child(div().w(px(1.0)).h(px(14.0)).flex_shrink_0().bg(p.border))
                .child(
                    desktop_toolbar_button("dev-terminal-toggle", t.btn_close, false, p)
                        .h(px(22.0))
                        .px(px(7.0))
                        .text_size(px(11.0))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_console_open(false, cx);
                        })),
                ),
        )
}

fn render_logcat_tab(state: &PlayerState, p: &ZydraPalette) -> impl IntoElement {
    let pc = player_copy(state.locale);
    let entries = state.filtered_logcat();

    div()
        .id("logcat-scroll")
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .overflow_y_scroll()
        .px(px(12.0))
        .py(px(6.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children(if entries.is_empty() {
            vec![
                div()
                    .w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(11.5))
                    .text_color(p.text_muted)
                    .child(pc.console_logcat_empty)
                    .into_any_element(),
            ]
        } else {
            entries
                .into_iter()
                .rev()
                .take(80)
                .rev()
                .map(|entry| {
                    let lvl_color = match entry.level {
                        LogLevel::Error | LogLevel::Assert => p.code_error,
                        LogLevel::Warn => p.sunbeam,
                        LogLevel::Info => p.code_string,
                        LogLevel::Debug => p.code_key,
                        LogLevel::Verbose => p.text_muted,
                    };
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .gap(px(8.0))
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .child(
                            div()
                                .w(px(14.0))
                                .flex_shrink_0()
                                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                .text_color(lvl_color)
                                .child(entry.level.short_char().to_string()),
                        )
                        .child(
                            div()
                                .w(px(124.0))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .text_color(p.text_secondary)
                                .overflow_hidden().whitespace_nowrap()
                                .child(entry.tag.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(p.text_primary)
                                .child(entry.message.clone()),
                        )
                        .into_any_element()
                })
                .collect()
        })
}

fn render_adb_shell_tab(
    state: &PlayerState,
    adb_focus_handle: &FocusHandle,
    p: &ZydraPalette,
    window: &Window,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let t = state.strings();
    let focused = adb_focus_handle.is_focused(window);
    let quick_cmds = [
        "getprop ro.build.model",
        "pm list packages",
        "wm size",
        "dumpsys window",
    ];
    let has_input = !state.adb_input.is_empty();
    let typed_cmd = state.adb_input.clone();

    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            // Slim quick-command strip
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .px(px(10.0))
                .py(px(4.0))
                .border_b_1()
                .border_color(p.border_subtle)
                .flex()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap(px(4.0))
                .children(quick_cmds.into_iter().enumerate().map(|(ix, cmd)| {
                    desktop_toolbar_button(
                        SharedString::from(format!("adb-quick-{ix}")),
                        cmd,
                        false,
                        p,
                    )
                    .h(px(21.0))
                    .px(px(7.0))
                    .flex_shrink_0()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(10.5))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(command) = this.state_mut().submit_adb_command(cmd) {
                            let id = this.state().profile.id.clone();
                            this.emit_action(
                                PlayerAction::RunAdbShell { id, command },
                                window,
                                cx,
                            );
                            cx.notify();
                        }
                    }))
                })),
        )
        .child(
            div()
                .id("adb-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_y_scroll()
                .px(px(12.0))
                .py(px(6.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(state.adb_history.iter().map(|line| {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.5))
                        .line_height(px(17.0))
                        .text_color(if line.is_command {
                            p.code_string
                        } else {
                            p.text_primary
                        })
                        .child(if line.is_command {
                            format!("$ {}", line.text)
                        } else {
                            line.text.clone()
                        })
                })),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .px(px(8.0))
                .py(px(4.0))
                .border_t_1()
                .border_color(p.border)
                .bg(p.console_header_bg)
                .child(
                    div()
                        .id("adb-shell-prompt")
                        .track_focus(adb_focus_handle)
                        .w_full()
                        .min_w_0()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(if focused { p.coral } else { p.border })
                        .bg(p.input_bg)
                        .px(px(9.0))
                        .py(px(4.5))
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.focus_adb_prompt(window);
                                cx.notify();
                            }),
                        )
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            let outcome = this.state_mut().apply_adb_input_keystroke(
                                event.keystroke.key.as_str(),
                                event.keystroke.key_char.as_deref(),
                                event.keystroke.modifiers.control,
                                event.keystroke.modifiers.platform,
                            );
                            match outcome {
                                AdbKeyOutcome::Submit(command) => {
                                    let id = this.state().profile.id.clone();
                                    this.emit_action(
                                        PlayerAction::RunAdbShell { id, command },
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                }
                                AdbKeyOutcome::Updated => {
                                    cx.notify();
                                }
                                AdbKeyOutcome::Ignored => {}
                            }
                        }))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.5))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                .text_color(p.code_string)
                                .child("adb $"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(1.5))
                                .children(if has_input {
                                    let mut parts: Vec<AnyElement> = vec![
                                        div()
                                            .min_w_0()
                                            .max_w_full()
                                            .text_color(p.text_primary)
                                            .overflow_hidden().whitespace_nowrap()
                                            .child(typed_cmd)
                                            .into_any_element(),
                                    ];
                                    if focused {
                                        parts.push(
                                            div()
                                                .flex_shrink_0()
                                                .child(blinking_caret(
                                                    "adb-input-caret",
                                                    px(12.0),
                                                    p,
                                                ))
                                                .into_any_element(),
                                        );
                                    }
                                    parts
                                } else {
                                    let mut parts: Vec<AnyElement> = Vec::new();
                                    if focused {
                                        parts.push(
                                            div()
                                                .flex_shrink_0()
                                                .child(blinking_caret(
                                                    "adb-input-caret",
                                                    px(12.0),
                                                    p,
                                                ))
                                                .into_any_element(),
                                        );
                                    }
                                    parts.push(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(p.text_muted)
                                            .overflow_hidden().whitespace_nowrap()
                                            .child(t.adb_input_placeholder)
                                            .into_any_element(),
                                    );
                                    parts
                                }),
                        ),
                ),
        )
}

fn render_http_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let pc = player_copy(state.locale);
    let entries = &state.http_traffic;
    let selected = state
        .selected_http_id
        .as_deref()
        .and_then(|id| entries.iter().find(|e| e.id == id));
    let hover_bg = p.surface_hover;

    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .flex()
        .flex_row()
        .overflow_hidden()
        .child(
            div()
                .id("http-list-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_y_scroll()
                .px(px(10.0))
                .py(px(6.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(if entries.is_empty() {
                    vec![
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_shrink_0()
                            .px(px(4.0))
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(11.5))
                            .text_color(p.text_muted)
                            .child(if state.profile.network.mitm_enabled {
                                pc.console_http_empty_mitm_on
                            } else {
                                pc.console_http_empty_mitm_off
                            })
                            .into_any_element(),
                    ]
                } else {
                    entries
                        .iter()
                        .enumerate()
                        .map(|(ix, entry)| {
                            let status_col = if entry.status_code >= 400 {
                                p.code_error
                            } else if entry.status_code >= 300 {
                                p.sunbeam
                            } else {
                                p.code_string
                            };
                            let is_sel =
                                state.selected_http_id.as_deref() == Some(entry.id.as_str());
                            let entry_id = entry.id.clone();
                            div()
                                .id(SharedString::from(format!("http-row-{ix}")))
                                .w_full()
                                .min_w_0()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .rounded(px(5.0))
                                .px(px(6.0))
                                .py(px(3.0))
                                .bg(if is_sel {
                                    p.surface_active
                                } else {
                                    ZydraColors::transparent()
                                })
                                .cursor_pointer()
                                .hover(move |s| if is_sel { s } else { s.bg(hover_bg) })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state_mut().selected_http_id = Some(entry_id.clone());
                                    cx.notify();
                                }))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(11.5))
                                .child(
                                    div()
                                        .w(px(44.0))
                                        .flex_shrink_0()
                                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                        .text_color(p.code_key)
                                        .child(entry.method.clone()),
                                )
                                .child(
                                    div()
                                        .w(px(32.0))
                                        .flex_shrink_0()
                                        .text_color(status_col)
                                        .child(entry.status_code.to_string()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_color(p.text_primary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(entry.url.clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(p.text_muted)
                                        .child(format!("{}ms", entry.duration_ms)),
                                )
                                .into_any_element()
                        })
                        .collect()
                }),
        )
        .children(selected.map(|entry| {
            div()
                .id("http-detail-scroll")
                .w(px(260.0))
                .h_full()
                .min_h_0()
                .flex_shrink_0()
                .overflow_y_scroll()
                .bg(p.console_header_bg)
                .border_l_1()
                .border_color(p.border)
                .px(px(10.0))
                .py(px(7.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(10.5))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                        .text_color(p.code_string)
                        .overflow_hidden().whitespace_nowrap()
                        .child(format!(
                            "{} {} · {}B → {}B{}",
                            entry.method,
                            entry.status_code,
                            entry.request_size,
                            entry.response_size,
                            if entry.tls_intercepted { " · TLS" } else { "" }
                        )),
                )
                .children(entry.response_headers.iter().take(12).map(|(k, v)| {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .child(
                            div()
                                .max_w(px(110.0))
                                .text_color(p.code_key)
                                .flex_shrink_0()
                                .overflow_hidden().whitespace_nowrap()
                                .child(format!("{k}:")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(p.text_secondary)
                                .overflow_hidden().whitespace_nowrap()
                                .child(v.clone()),
                        )
                }))
        }))
}
