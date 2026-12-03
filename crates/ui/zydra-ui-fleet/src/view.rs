//! `FleetWorkspaceView` — Native macOS desktop Fleet center pane (OrbStack + Linear + VYRA
//! Telemetry Bento) supporting both Warm-Alabaster Light and Warm-Obsidian Dark modes.
//!
//! Designed to mount edge-to-edge inside `apps/zydra-desktop`'s native chrome (Custom 42px
//! App Bar, Live Sidebar, Inspector, Bottom Status Bar):
//! - Compact 4-card VYRA Telemetry Bento Strip (Active Fleet Capsule Histogram, Avg RAM & Cold
//!   Boot Wave Sparkline, Host RAM Radial Ring Gauge, Luminous Coral APK Spotlight Action Card)
//! - Slim 38px Dot-Matrix Activity Pulse Strip
//! - Inline 36px Desktop Action Toolbar with Filter Segmented Pills, Search, Batch Pills, and
//!   `Table | Grid` Segmented Switch
//! - Dense OrbStack-grade `Table` view & sleek VYRA-inspired `Grid` device cards
//! - Theme-harmonized `Apps` Library table & `API & MCP` control-plane console

use crate::canvas_widgets::{device_card_preview_themed, status_accent_color_themed};
use crate::state::{
    FleetAction, FleetFilter, FleetInstanceItem, FleetNavTab, FleetState, FleetViewMode,
    RamBudgetSeverity, SnippetLanguage,
};
use gpui::{
    AnyElement, App, ClipboardItem, Context, ExternalPaths, FocusHandle, Focusable, FontWeight,
    Hsla, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, hsla, linear_color_stop,
    linear_gradient, px, relative, rgb,
};
use std::sync::Arc;
use zydra_proto::DaemonStatus;
use zydra_theme::{
    Locale, ResolvedTheme, ZydraColors, ZydraFonts, ZydraPalette, ZydraRadii, blinking_caret,
    capsule_histogram_canvas, circular_arrow_button, desktop_badge, desktop_coral_badge,
    desktop_danger_button, desktop_outlined_button, desktop_primary_button, desktop_section_label,
    desktop_segmented_item, desktop_toolbar_button, dot_matrix_timeline_canvas,
    radial_ring_gauge_canvas, status_dot_animated, wave_sparkline_canvas,
};
use zydra_types::{InstanceId, InstanceMetrics, InstanceProfile, InstanceStatus, RamBudgetStatus};

/// Action callback invoked whenever the user interacts with [`FleetWorkspaceView`].
pub type FleetActionHandler = Arc<dyn Fn(FleetAction, &mut Window, &mut App) + Send + Sync>;

/// Main GPUI Fleet Workspace view mounted edge-to-edge in the desktop shell's center pane.
pub struct FleetWorkspaceView {
    state: FleetState,
    on_action: Option<FleetActionHandler>,
    focus_handle: FocusHandle,
    search_focus_handle: FocusHandle,
    scroll_handle: ScrollHandle,
}

impl FleetWorkspaceView {
    pub fn new(state: FleetState, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            on_action: None,
            focus_handle: cx.focus_handle(),
            search_focus_handle: cx.focus_handle(),
            scroll_handle: ScrollHandle::new(),
        }
    }

    /// Register a callback invoked for every [`FleetAction`] emitted by the workspace.
    pub fn on_action(
        mut self,
        handler: impl Fn(FleetAction, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.on_action = Some(Arc::new(handler));
        self
    }

    /// Replace the action handler after view creation.
    pub fn set_action_handler(&mut self, handler: FleetActionHandler) {
        self.on_action = Some(handler);
    }

    pub fn state(&self) -> &FleetState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut FleetState {
        &mut self.state
    }

    /// Switch the Instances presentation mode (`Table` | `Grid`) from the desktop shell or toolbar.
    pub fn set_view_mode(&mut self, mode: FleetViewMode, cx: &mut Context<Self>) {
        if self.state.view_mode != mode {
            self.state.set_view_mode(mode);
            cx.notify();
        }
    }

    /// Synchronize Light (`Warm-Alabaster`) or Dark (`Warm-Obsidian`) mode from the outer shell.
    pub fn set_theme(&mut self, mode: ResolvedTheme, cx: &mut Context<Self>) {
        if self.state.theme != mode {
            self.state.set_theme(mode);
            cx.notify();
        }
    }

    /// Synchronize the active 6-language Desktop UI locale from the outer shell.
    pub fn set_locale(&mut self, locale: Locale, cx: &mut Context<Self>) {
        if self.state.locale != locale {
            self.state.set_locale(locale);
            cx.notify();
        }
    }

    /// Switch the active workspace tab (`Instances` | `Apps` | `API & MCP`) from the outer shell.
    pub fn set_tab(&mut self, tab: FleetNavTab, cx: &mut Context<Self>) {
        if self.state.active_tab != tab {
            self.state.set_tab(tab);
            cx.notify();
        }
    }

    pub fn sync_profiles(&mut self, profiles: Vec<InstanceProfile>, cx: &mut Context<Self>) {
        self.state.sync_profiles(profiles);
        cx.notify();
    }

    pub fn set_ram_budget(&mut self, ram_budget: RamBudgetStatus, cx: &mut Context<Self>) {
        self.state.ram_budget = ram_budget;
        cx.notify();
    }

    pub fn set_daemon_status(&mut self, status: Option<DaemonStatus>, cx: &mut Context<Self>) {
        self.state.daemon_status = status;
        cx.notify();
    }

    pub fn update_metrics(
        &mut self,
        id: &InstanceId,
        metrics: InstanceMetrics,
        cx: &mut Context<Self>,
    ) {
        self.state.update_metrics(id, metrics);
        cx.notify();
    }

    pub fn update_frame_png(
        &mut self,
        id: &InstanceId,
        png_bytes: Vec<u8>,
        cx: &mut Context<Self>,
    ) {
        if self.state.update_frame_png(id, png_bytes) {
            cx.notify();
        }
    }

    fn sync_double_buffered_frames(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for item in &mut self.state.instances {
            let Some(pending) = item.frame_image.clone() else {
                item.displayed_render_image = None;
                if let Some(old) = item.decoded_source_image.take() {
                    old.remove_asset(cx);
                }
                continue;
            };
            if item
                .decoded_source_image
                .as_ref()
                .is_some_and(|d| d.id() == pending.id())
                && item.displayed_render_image.is_some()
            {
                continue;
            }
            if let Some(decoded) = pending.clone().use_render_image(window, cx) {
                let next_id = pending.id();
                item.displayed_render_image = Some(decoded);
                if let Some(old) = item.decoded_source_image.replace(pending) {
                    if old.id() != next_id {
                        old.remove_asset(cx);
                    }
                }
            }
        }
    }

    fn emit(&self, action: FleetAction, window: &mut Window, cx: &mut App) {
        tracing::debug!(?action, "FleetWorkspaceView emitting action");
        if let Some(handler) = &self.on_action {
            handler(action, window, cx);
        }
    }

    fn handle_search_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "backspace" {
            if event.keystroke.modifiers.platform {
                self.state.search_query.clear();
            } else {
                self.state.search_query.pop();
            }
            cx.notify();
        } else if key == "escape" {
            self.state.search_query.clear();
            cx.notify();
        } else if event.keystroke.modifiers.platform && key == "v" {
            if let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let single_line = pasted.replace(['\r', '\n'], " ");
                self.state.search_query.push_str(single_line.trim());
                cx.notify();
            }
        } else if !event.keystroke.modifiers.control && !event.keystroke.modifiers.platform {
            if let Some(ch) = &event.keystroke.key_char {
                if !ch.chars().all(|c| c.is_control()) {
                    self.state.search_query.push_str(ch);
                    cx.notify();
                }
            }
        }
    }

    /// Native macOS search box with `p.coral` active border, animated `blinking_caret`,
    /// click-to-focus, `⌘Backspace` clear, and inline clear glyph.
    #[allow(clippy::too_many_arguments)]
    fn render_search_input(
        &self,
        box_id: &'static str,
        caret_id: &'static str,
        clear_id: &'static str,
        width: gpui::Pixels,
        placeholder: &str,
        window: &Window,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let search_focused = self.search_focus_handle.is_focused(window);
        let search_empty = self.state.search_query.is_empty();
        let search_display = if search_empty {
            placeholder.to_string()
        } else {
            self.state.search_query.clone()
        };
        let clear_hover_fg = p.text_primary;

        div()
            .id(box_id)
            .track_focus(&self.search_focus_handle)
            .h(px(28.0))
            .w(width)
            .flex_shrink_0()
            .px(px(9.0))
            .rounded(px(6.0))
            .bg(p.input_bg)
            .border_1()
            .border_color(if search_focused { p.coral } else { p.border })
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.search_focus_handle);
                cx.notify();
            }))
            .on_key_down(cx.listener(Self::handle_search_key_down))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(1.5))
                    .when(search_empty && search_focused, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .child(blinking_caret(caret_id, px(13.0), p)),
                        )
                    })
                    .child(
                        div()
                            .min_w_0()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(11.5))
                            .text_color(if search_empty {
                                p.text_muted
                            } else {
                                p.text_primary
                            })
                            .overflow_hidden().whitespace_nowrap()
                            .child(search_display),
                    )
                    .when(!search_empty && search_focused, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .child(blinking_caret(caret_id, px(13.0), p)),
                        )
                    }),
            )
            .when(!search_empty, |el| {
                el.child(
                    div()
                        .id(clear_id)
                        .flex_shrink_0()
                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                        .text_size(px(11.5))
                        .text_color(p.text_muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(clear_hover_fg))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.state.search_query.clear();
                            cx.notify();
                        }))
                        .child("×"),
                )
            })
    }

    /// Compact desktop RAM budget guardrail banner rendered only at >= 75% utilization.
    fn render_ram_warning_banner(&self, p: &ZydraPalette) -> Option<AnyElement> {
        let warning_text = self.state.ram_budget_warning()?;
        let severity = self.state.ram_budget_severity();
        let accent = match severity {
            RamBudgetSeverity::Critical => p.ember,
            RamBudgetSeverity::Elevated => p.sunbeam,
            RamBudgetSeverity::Normal => p.sprout,
        };

        Some(
            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .overflow_hidden()
                .rounded(px(8.0))
                .bg(accent.opacity(if p.is_dark() { 0.14 } else { 0.12 }))
                .border_1()
                .border_color(accent.opacity(0.42))
                .px(px(12.0))
                .py(px(7.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .child(status_dot_animated("ram-warn-dot", accent, true)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                        .text_size(px(12.0))
                        .text_color(p.text_primary)
                        .child(warning_text),
                )
                .into_any_element(),
        )
    }

    /// VYRA-inspired 4-card compact desktop Telemetry Bento row (~136px tall).
    fn render_telemetry_bento(
        &self,
        window: &Window,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.state.locale.strings();
        let viewport_w = f32::from(window.viewport_size().width);
        let two_by_two = viewport_w < 1080.0;

        let active_count = self.state.active_instance_count();
        let total_count = self.state.instances.len();
        let fleet_denom = if total_count > 0 { total_count } else { 20 };
        let headless_count = self.state.count_for_filter(FleetFilter::Headless);
        let (capsule_bars, active_slots) = self.state.active_capsule_bars();
        let muted_capsule = if p.is_dark() {
            p.border_strong
        } else {
            p.border
        };

        let avg_ram = self.state.avg_ram_mb();
        let avg_boot = self.state.avg_boot_time_ms();
        let boot_display = if avg_boot == 0 {
            "< 2.0 s".to_string()
        } else {
            format!("{avg_boot} ms")
        };
        let wave_samples = self.state.fleet_ram_wave_samples();
        let wave_color = if active_count > 0 {
            p.sprout
        } else {
            p.text_primary.opacity(0.42)
        };

        let ram_ratio = self.state.ram_usage_fraction();
        let ram_pct = ram_ratio * 100.0;
        let used_gb = self.state.ram_budget.used_mb as f64 / 1024.0;
        let budget_gb = self.state.ram_budget.budget_mb as f64 / 1024.0;
        let host_gb = (self.state.ram_budget.host_total_mb as f64 / 1024.0).round() as u64;
        let max_rec = self.state.ram_budget.max_recommended_instances;
        let ring_color = match self.state.ram_budget_severity() {
            RamBudgetSeverity::Critical => p.ember,
            RamBudgetSeverity::Elevated => p.sunbeam,
            RamBudgetSeverity::Normal => p.coral,
        };

        let drag_active = self.state.apk_drag_active;
        let drop_feedback = self.state.last_drop_feedback.clone();
        let spotlight_ink: Hsla = rgb(0x111113).into();
        let spotlight_grad_start: Hsla = rgb(0xff8868).into();
        let spotlight_grad_end: Hsla = rgb(0xff6b4a).into();
        let spotlight_border: Hsla = if drag_active {
            rgb(0xffffff).into()
        } else {
            hsla(0.0, 0.0, 1.0, 0.22)
        };
        let spotlight_hover_border: Hsla = hsla(0.0, 0.0, 1.0, 0.45);

        // Tile 1 — Active Fleet (Capsule Bar Histogram)
        let tile_active = div()
            .flex_1()
            .min_w_0()
            .h(px(136.0))
            .rounded(px(12.0))
            .bg(p.surface_bg)
            .border_1()
            .border_color(p.border)
            .p(px(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(desktop_section_label(t.bento_active_fleet, p).min_w_0().overflow_hidden().whitespace_nowrap())
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(status_dot_animated(
                                "bento-active-dot",
                                if active_count > 0 {
                                    p.sprout
                                } else {
                                    p.text_muted
                                },
                                active_count > 0,
                            ))
                            .when(headless_count > 0, |el| {
                                el.child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.0))
                                        .text_color(p.coral)
                                        .child(format!("{headless_count} hdls")),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(px(5.0))
                    .child(
                        div()
                            .font(ZydraFonts::display_font(FontWeight::SEMIBOLD))
                            .text_size(px(22.0))
                            .line_height(px(24.0))
                            .text_color(p.text_primary)
                            .child(format!("{active_count}")),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(12.5))
                            .line_height(px(16.0))
                            .text_color(p.text_muted)
                            .overflow_hidden().whitespace_nowrap()
                            .child(format!("/ {fleet_denom}")),
                    ),
            )
            .child(capsule_histogram_canvas(
                capsule_bars,
                active_slots,
                p.coral,
                muted_capsule,
                px(32.0),
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                    .text_size(px(10.5))
                    .line_height(px(13.0))
                    .text_color(p.text_muted)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(t.bento_active_sub),
            );

        // Tile 2 — Avg RAM & Cold Boot (Wave Sparkline)
        let tile_memory_boot = div()
            .flex_1()
            .min_w_0()
            .h(px(136.0))
            .rounded(px(12.0))
            .bg(p.surface_bg)
            .border_1()
            .border_color(p.border)
            .p(px(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        desktop_section_label(t.bento_avg_mem_boot, p)
                            .min_w_0()
                            .overflow_hidden().whitespace_nowrap(),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                            .text_size(px(10.5))
                            .text_color(if avg_boot > 0 && avg_boot < 2000 {
                                p.sprout
                            } else {
                                p.text_secondary
                            })
                            .child(boot_display),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(px(4.0))
                    .child(
                        div()
                            .font(ZydraFonts::display_font(FontWeight::SEMIBOLD))
                            .text_size(px(22.0))
                            .line_height(px(24.0))
                            .text_color(p.text_primary)
                            .child(format!("{avg_ram:.0}")),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(11.5))
                            .line_height(px(15.0))
                            .text_color(p.text_muted)
                            .child("MB"),
                    ),
            )
            .child(wave_sparkline_canvas(wave_samples, wave_color, px(32.0)))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(10.0))
                    .line_height(px(13.0))
                    .text_color(p.text_muted)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(t.bento_budget_sub),
            );

        // Tile 3 — Host RAM Budget (Radial Ring Gauge)
        let tile_ram_budget = div()
            .flex_1()
            .min_w_0()
            .h(px(136.0))
            .rounded(px(12.0))
            .bg(p.surface_bg)
            .border_1()
            .border_color(p.border)
            .p(px(11.0))
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .relative()
                    .w(px(70.0))
                    .h(px(70.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(radial_ring_gauge_canvas(
                        ram_ratio,
                        ring_color,
                        p.border,
                        px(70.0),
                    ))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .font(ZydraFonts::mono_font(FontWeight::SEMIBOLD))
                                    .text_size(px(13.0))
                                    .line_height(px(16.0))
                                    .text_color(p.text_primary)
                                    .child(format!("{ram_pct:.0}%")),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .py(px(2.0))
                    .child(
                        desktop_section_label(t.bento_host_ram, p)
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap(),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .font(ZydraFonts::mono_font(FontWeight::SEMIBOLD))
                                    .text_size(px(13.0))
                                    .line_height(px(17.0))
                                    .text_color(p.text_primary)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(format!("{used_gb:.1} / {budget_gb:.1} GB")),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                    .text_size(px(10.0))
                                    .text_color(p.text_muted)
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(format!("{host_gb} GB unified")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(
                                desktop_badge(format!("{max_rec} {}", t.bento_max_slots), p)
                                    .max_w_full()
                                    .overflow_hidden().whitespace_nowrap(),
                            ),
                    ),
            );

        // Tile 4 — Luminous Coral Spotlight Action Card (Interactive APK Drop + Circular `↗`)
        let tile_spotlight = div()
            .id("bento-spotlight-dropzone")
            .flex_1()
            .min_w_0()
            .h(px(136.0))
            .rounded(px(12.0))
            .bg(linear_gradient(
                135.0,
                linear_color_stop(spotlight_grad_start, 0.0),
                linear_color_stop(spotlight_grad_end, 1.0),
            ))
            .border_1()
            .border_color(spotlight_border)
            .p(px(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_between()
            .hover(move |s| s.border_color(spotlight_hover_border))
            .drag_over::<ExternalPaths>(|style, _, _, _| {
                style.border_2().border_color(rgb(0xffffff))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let accepted = this.state.handle_dropped_paths(paths.paths());
                if !accepted.is_empty() {
                    let target = this.state.selected_ids.iter().next().cloned();
                    this.emit(
                        FleetAction::InstallApk {
                            target_instance: target,
                            paths: accepted,
                        },
                        window,
                        cx,
                    );
                }
                cx.notify();
            }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .min_w_0()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(ZydraRadii::pill())
                            .bg(spotlight_ink.opacity(0.14))
                            .font(ZydraFonts::mono_font(FontWeight::SEMIBOLD))
                            .text_size(px(9.5))
                            .line_height(px(12.0))
                            .text_color(spotlight_ink)
                            .overflow_hidden().whitespace_nowrap()
                            .child(t.bento_quick_launch),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                            .text_size(px(9.5))
                            .text_color(spotlight_ink.opacity(0.75))
                            .child("ARM64"),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.5))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .font(ZydraFonts::ui_font(FontWeight::SEMIBOLD))
                            .text_size(px(13.5))
                            .line_height(px(17.0))
                            .text_color(spotlight_ink)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(t.bento_drop_apk_title),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(9.5))
                            .line_height(px(13.0))
                            .text_color(spotlight_ink.opacity(0.80))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(
                                drop_feedback
                                    .unwrap_or_else(|| ".apk · .apks · .xapk · .apkm".to_string()),
                            ),
                    ),
            )
            .child(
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
                            .flex_1()
                            .min_w_0()
                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                            .text_size(px(10.5))
                            .text_color(spotlight_ink.opacity(0.80))
                            .overflow_hidden().whitespace_nowrap()
                            .child(t.btn_install_apk),
                    )
                    .child(
                        circular_arrow_button("bento-install-apk", true, p)
                            .flex_shrink_0()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.emit(FleetAction::OpenInstallApkDialog, window, cx);
                            })),
                    ),
            );

        if two_by_two {
            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
                        .child(tile_active)
                        .child(tile_memory_boot),
                )
                .child(
                    div()
                        .w_full()
                        .flex_shrink_0()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .gap(px(10.0))
                        .child(tile_ram_budget)
                        .child(tile_spotlight),
                )
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .flex()
                .flex_row()
                .gap(px(10.0))
                .child(tile_active)
                .child(tile_memory_boot)
                .child(tile_ram_budget)
                .child(tile_spotlight)
                .into_any_element()
        }
    }

    /// Slim 38px VYRA dot-matrix activity strip showing live fleet pulse across ADB / MCP / HTTP.
    fn render_pulse_strip(&self, p: &ZydraPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.state.locale.strings();
        let active_count = self.state.active_instance_count();
        let daemon_live = self.state.daemon_status.is_some() || active_count > 0;
        let api_port = self
            .state
            .api_endpoint()
            .rsplit(':')
            .next()
            .unwrap_or("7777")
            .to_string();
        let adb_port = self.state.adb_server_port();

        div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .h(px(38.0))
            .rounded(px(10.0))
            .bg(p.surface_bg)
            .border_1()
            .border_color(p.border)
            .px(px(12.0))
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .child(status_dot_animated(
                        "fleet-pulse-dot",
                        if daemon_live { p.sprout } else { p.text_muted },
                        daemon_live,
                    ))
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::SEMIBOLD))
                            .text_size(px(10.0))
                            .text_color(p.text_primary)
                            .child(t.bento_fleet_pulse),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.0))
                            .text_color(p.text_muted)
                            .child("ADB · MCP · HTTP"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(60.0))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .child(dot_matrix_timeline_canvas(
                        self.state.event_buckets.clone(),
                        p.coral,
                        p.text_muted,
                        px(20.0),
                    )),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(p.text_secondary)
                            .child(format!(
                                "{active_count} {} · :{api_port} · :{adb_port}",
                                t.status_running
                            )),
                    )
                    .child(
                        desktop_toolbar_button("pulse-refresh", t.btn_refresh, false, p)
                            .h(px(22.0))
                            .px(px(7.0))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.emit(FleetAction::Refresh, window, cx);
                            })),
                    ),
            )
    }

    /// Compact 36px inline desktop toolbar: filter segmented pills, search input, contextual
    /// batch pills when items are selected, and right-aligned `Table | Grid` segmented switch.
    fn render_desktop_toolbar(
        &self,
        window: &Window,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.state.locale.strings();
        let selected_count = self.state.selected_ids.len();

        div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .min_h(px(36.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                // Left: Filter segmented pills + compact search box
                div()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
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
                            .children(FleetFilter::ALL.into_iter().map(|filter| {
                                let count = self.state.count_for_filter(filter);
                                let active = self.state.filter == filter;
                                desktop_segmented_item(
                                    SharedString::from(format!("fleet-filter-{filter:?}")),
                                    format!("{} {count}", filter.localized_label(t)),
                                    active,
                                    p,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.set_filter(filter);
                                    cx.notify();
                                }))
                            })),
                    )
                    .child(self.render_search_input(
                        "fleet-search-box",
                        "fleet-search-caret",
                        "fleet-search-clear",
                        px(216.0),
                        t.search_instances_placeholder,
                        window,
                        p,
                        cx,
                    )),
            )
            .child(
                // Right: Contextual Batch Pills (when items selected) + Table | Grid Segmented Switch
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .when(selected_count > 0, |el| {
                        el.child(
                            div()
                                .id("fleet-clear-selection")
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.clear_selection();
                                    cx.notify();
                                }))
                                .child(desktop_coral_badge(format!("{selected_count} ×"), p)),
                        )
                        .child(
                            desktop_outlined_button("batch-start-all", t.batch_start_all, p)
                                .h(px(26.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let ids = this.state.batch_target_ids();
                                    this.emit(FleetAction::BatchStart(ids), window, cx);
                                })),
                        )
                        .child(
                            desktop_outlined_button("batch-stop-all", t.batch_stop_all, p)
                                .h(px(26.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let ids = this.state.batch_target_ids();
                                    this.emit(FleetAction::BatchStop(ids), window, cx);
                                })),
                        )
                        .child(
                            desktop_outlined_button("batch-clone", t.btn_clone, p)
                                .h(px(26.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let ids = this.state.batch_target_ids();
                                    this.emit(FleetAction::BatchClone(ids), window, cx);
                                })),
                        )
                        .child(
                            desktop_toolbar_button("batch-headless", t.btn_headless, false, p)
                                .h(px(26.0))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let ids = this.state.batch_target_ids();
                                    this.emit(FleetAction::BatchToggleHeadless(ids), window, cx);
                                })),
                        )
                    })
                    .child(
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
                            .children(FleetViewMode::ALL.into_iter().map(|mode| {
                                let active = self.state.view_mode == mode;
                                desktop_segmented_item(
                                    SharedString::from(format!("fleet-view-{mode:?}")),
                                    mode.localized_label(t),
                                    active,
                                    p,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_view_mode(mode, cx);
                                }))
                            })),
                    ),
            )
    }

    /// OrbStack-grade dense desktop Table view (42px compact rows fitting 15–20 instances cleanly).
    fn render_instances_table(
        &self,
        visible: &[&FleetInstanceItem],
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.state.locale.strings();
        let locale = self.state.locale;
        let all_visible_selected = !visible.is_empty()
            && visible
                .iter()
                .all(|item| self.state.selected_ids.contains(&item.profile.id));

        let header = div()
            .w_full()
            .min_w_0()
            .h(px(30.0))
            .flex_shrink_0()
            .bg(p.surface_bg)
            .border_b_1()
            .border_color(p.border)
            .px(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(18.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("table-select-all")
                            .w(px(14.0))
                            .h(px(14.0))
                            .rounded(px(3.5))
                            .border_1()
                            .border_color(if all_visible_selected {
                                p.coral
                            } else {
                                p.border_strong
                            })
                            .bg(if all_visible_selected {
                                p.coral
                            } else {
                                ZydraColors::transparent()
                            })
                            .text_color(rgb(0x111113))
                            .flex()
                            .items_center()
                            .justify_center()
                            .font(ZydraFonts::ui_font(FontWeight::BOLD))
                            .text_size(px(9.5))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if all_visible_selected {
                                    this.state.clear_selection();
                                } else {
                                    this.state.select_all_visible();
                                }
                                cx.notify();
                            }))
                            .child(if all_visible_selected { "✓" } else { "" }),
                    ),
            )
            .child(table_header_cell(t.col_instance, p).flex_1().min_w_0().overflow_hidden().whitespace_nowrap())
            .child(
                table_header_cell(t.col_status, p)
                    .w(px(82.0))
                    .flex_shrink_0()
                    .overflow_hidden().whitespace_nowrap(),
            )
            .child(
                table_header_cell(t.col_device_api, p)
                    .w(px(128.0))
                    .flex_shrink_0()
                    .overflow_hidden().whitespace_nowrap(),
            )
            .child(
                table_header_cell(t.col_memory, p)
                    .w(px(102.0))
                    .flex_shrink_0()
                    .overflow_hidden().whitespace_nowrap(),
            )
            .child(
                table_header_cell(t.col_boot, p)
                    .w(px(54.0))
                    .flex_shrink_0()
                    .overflow_hidden().whitespace_nowrap(),
            )
            .child(
                table_header_cell(t.col_adb, p)
                    .w(px(50.0))
                    .flex_shrink_0()
                    .overflow_hidden().whitespace_nowrap(),
            )
            .child(
                table_header_cell(t.col_actions, p)
                    .w(px(216.0))
                    .flex_shrink_0()
                    .flex()
                    .justify_end(),
            );

        let total_rows = visible.len();
        let rows = visible.iter().enumerate().map(|(idx, item)| {
            let id = item.profile.id.clone();
            let name = item.profile.name.clone();
            let status = item.profile.status;
            let is_active = item.is_active();
            let is_selected = self.state.selected_ids.contains(&id);
            let accent = status_accent_color_themed(status, p);
            let status_pulsing =
                matches!(status, InstanceStatus::Running | InstanceStatus::Starting);
            let status_label = status_short_label(status, locale);
            let device_label = format!(
                "{} · API {}",
                item.profile.identity.model, item.profile.identity.sdk_int
            );
            let max_ram = item.profile.limits.max_ram_mb.max(1);
            let ram_frac = (item.metrics.rss_mb as f32 / max_ram as f32).clamp(0.0, 1.0);
            let ram_fill_color = if ram_frac >= 0.90 {
                p.ember
            } else if ram_frac >= 0.75 {
                p.sunbeam
            } else if matches!(status, InstanceStatus::Headless) {
                p.coral
            } else {
                p.sprout
            };
            let boot_str = if item.metrics.boot_ms > 0 {
                format!("{} ms", item.metrics.boot_ms)
            } else {
                "—".to_string()
            };
            let adb_str = item
                .profile
                .adb_port
                .map(|port| format!(":{port}"))
                .unwrap_or_else(|| "—".to_string());

            let row_bg = if is_selected {
                p.coral_soft
            } else if idx % 2 == 1 {
                p.surface_bg.opacity(0.4)
            } else {
                p.canvas_bg
            };
            let hover_bg = p.surface_hover;
            let drop_bg = p.coral_soft;
            let drop_border = p.coral;

            let id_select = id.clone();
            let id_open_title = id.clone();
            let id_open_btn = id.clone();
            let id_power = id.clone();
            let id_clone = id.clone();
            let clone_name = format!("{name} Copy");
            let id_delete = id.clone();
            let id_drop = id.clone();
            let is_last = idx + 1 == total_rows;

            div()
                .id(SharedString::from(format!("table-row-{}", id.as_str())))
                .w_full()
                .min_w_0()
                .h(px(42.0))
                .flex_shrink_0()
                .px(px(10.0))
                .bg(row_bg)
                .when(!is_last, |el| {
                    el.border_b_1().border_color(p.border_subtle)
                })
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .hover(move |s| s.bg(hover_bg))
                .drag_over::<ExternalPaths>(move |style, _, _, _| {
                    style.bg(drop_bg).border_color(drop_border)
                })
                .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                    let accepted = this.state.handle_dropped_paths(paths.paths());
                    if !accepted.is_empty() {
                        this.emit(
                            FleetAction::InstallApk {
                                target_instance: Some(id_drop.clone()),
                                paths: accepted,
                            },
                            window,
                            cx,
                        );
                    }
                    cx.notify();
                }))
                // 1. Select checkbox
                .child(
                    div()
                        .w(px(18.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id(SharedString::from(format!("tbl-chk-{}", id.as_str())))
                                .w(px(14.0))
                                .h(px(14.0))
                                .rounded(px(3.5))
                                .border_1()
                                .border_color(if is_selected {
                                    p.coral
                                } else {
                                    p.border_strong
                                })
                                .bg(if is_selected {
                                    p.coral
                                } else {
                                    ZydraColors::transparent()
                                })
                                .text_color(rgb(0x111113))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font(ZydraFonts::ui_font(FontWeight::BOLD))
                                .text_size(px(9.5))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.state.toggle_select(&id_select);
                                    cx.notify();
                                }))
                                .child(if is_selected { "✓" } else { "" }),
                        ),
                )
                // 2. Instance (pulsing status dot + name + short mono ID)
                .child(
                    div()
                        .id(SharedString::from(format!("tbl-name-{}", id.as_str())))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(7.0))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.emit(FleetAction::OpenPlayer(id_open_title.clone()), window, cx);
                        }))
                        .child(
                            div()
                                .flex_shrink_0()
                                .child(status_dot_animated(
                                    SharedString::from(format!("tbl-dot-{}", id.as_str())),
                                    accent,
                                    status_pulsing,
                                )),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                        .text_size(px(12.5))
                                        .line_height(px(15.0))
                                        .text_color(p.text_primary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.0))
                                        .line_height(px(12.0))
                                        .text_color(p.text_muted)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(id.as_str().to_string()),
                                ),
                        ),
                )
                // 3. Status pill
                .child(
                    div()
                        .w(px(82.0))
                        .flex_shrink_0()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .max_w_full()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(ZydraRadii::pill())
                                .bg(accent.opacity(if p.is_dark() { 0.16 } else { 0.13 }))
                                .border_1()
                                .border_color(accent.opacity(0.32))
                                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                .text_size(px(9.5))
                                .line_height(px(12.0))
                                .text_color(accent)
                                .overflow_hidden().whitespace_nowrap()
                                .child(status_label),
                        ),
                )
                // 4. Device / API
                .child(
                    div()
                        .w(px(128.0))
                        .flex_shrink_0()
                        .min_w_0()
                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                        .text_size(px(11.5))
                        .text_color(p.text_secondary)
                        .overflow_hidden().whitespace_nowrap()
                        .child(device_label),
                )
                // 5. Memory + inline fill bar
                .child(
                    div()
                        .w(px(102.0))
                        .flex_shrink_0()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap(px(3.5))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(10.0))
                                .line_height(px(12.0))
                                .text_color(if is_active {
                                    p.text_primary
                                } else {
                                    p.text_muted
                                })
                                .overflow_hidden().whitespace_nowrap()
                                .child(format!("{:.0} / {} MB", item.metrics.rss_mb, max_ram)),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(3.0))
                                .rounded(ZydraRadii::pill())
                                .bg(p.border)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(if is_active {
                                            ram_frac.max(0.05)
                                        } else {
                                            0.0
                                        }))
                                        .rounded(ZydraRadii::pill())
                                        .bg(ram_fill_color),
                                ),
                        ),
                )
                // 6. Boot latency
                .child(
                    div()
                        .w(px(54.0))
                        .flex_shrink_0()
                        .min_w_0()
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(10.5))
                        .text_color(p.text_secondary)
                        .overflow_hidden().whitespace_nowrap()
                        .child(boot_str),
                )
                // 7. ADB port
                .child(
                    div()
                        .w(px(50.0))
                        .flex_shrink_0()
                        .min_w_0()
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(10.5))
                        .text_color(if item.profile.adb_port.is_some() {
                            p.text_primary
                        } else {
                            p.text_muted
                        })
                        .overflow_hidden().whitespace_nowrap()
                        .child(adb_str),
                )
                // 8. Crisp 1-click actions (Start/Stop, Open ↗, Clone, Delete)
                .child(
                    div()
                        .w(px(216.0))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(3.0))
                        .child(
                            desktop_outlined_button(
                                SharedString::from(format!("tbl-power-{}", id.as_str())),
                                if is_active { t.btn_stop } else { t.btn_start },
                                p,
                            )
                            .h(px(22.0))
                            .px(px(6.0))
                            .text_size(px(10.5))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if is_active {
                                    this.emit(
                                        FleetAction::StopInstance(id_power.clone()),
                                        window,
                                        cx,
                                    );
                                } else {
                                    this.emit(
                                        FleetAction::StartInstance {
                                            id: id_power.clone(),
                                            headless: false,
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            })),
                        )
                        .child(
                            desktop_primary_button(
                                SharedString::from(format!("tbl-open-{}", id.as_str())),
                                format!("{} ↗", t.btn_open),
                                p,
                            )
                            .h(px(22.0))
                            .px(px(7.0))
                            .text_size(px(10.5))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.emit(
                                    FleetAction::OpenPlayer(id_open_btn.clone()),
                                    window,
                                    cx,
                                );
                            })),
                        )
                        .child(
                            desktop_toolbar_button(
                                SharedString::from(format!("tbl-clone-{}", id.as_str())),
                                t.btn_clone,
                                false,
                                p,
                            )
                            .h(px(22.0))
                            .px(px(5.0))
                            .text_size(px(10.5))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.emit(
                                    FleetAction::CloneInstance {
                                        id: id_clone.clone(),
                                        new_name: clone_name.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            })),
                        )
                        .child(
                            desktop_danger_button(
                                SharedString::from(format!("tbl-del-{}", id.as_str())),
                                t.btn_delete,
                                p,
                            )
                            .h(px(22.0))
                            .px(px(5.0))
                            .text_size(px(10.5))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.emit(
                                    FleetAction::DeleteInstance(id_delete.clone()),
                                    window,
                                    cx,
                                );
                            })),
                        ),
                )
        });

        div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .rounded(px(10.0))
            .bg(p.canvas_bg)
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(rows)
            .into_any_element()
    }

    /// Sleek VYRA-inspired compact desktop device card for `FleetViewMode::Grid`.
    fn render_instance_grid_card(
        &self,
        item: &FleetInstanceItem,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.state.locale.strings();
        let locale = self.state.locale;
        let id = item.profile.id.clone();
        let name = item.profile.name.clone();
        let status = item.profile.status;
        let is_active = item.is_active();
        let is_headless = matches!(status, InstanceStatus::Headless);
        let is_selected = self.state.selected_ids.contains(&id);
        let accent = status_accent_color_themed(status, p);
        let status_pulsing = matches!(status, InstanceStatus::Running | InstanceStatus::Starting);
        let status_caption = status_short_label(status, locale);
        let adb_label = item
            .profile
            .adb_port
            .map(|port| format!("adb :{port}"))
            .unwrap_or_else(|| "adb idle".to_string());
        let max_ram = item.profile.limits.max_ram_mb.max(1);
        let ram_frac = (item.metrics.rss_mb as f32 / max_ram as f32).clamp(0.0, 1.0);
        let boot_str = if item.metrics.boot_ms > 0 {
            format!("{} ms", item.metrics.boot_ms)
        } else {
            "—".to_string()
        };

        let hover_border = if is_selected {
            p.coral
        } else {
            p.border_strong
        };
        let drop_bg = p.coral_soft;
        let drop_border = p.coral;

        let id_select = id.clone();
        let id_open = id.clone();
        let id_power = id.clone();
        let id_headless = id.clone();
        let id_clone = id.clone();
        let clone_name = format!("{name} Copy");
        let id_delete = id.clone();
        let id_drop = id.clone();

        div()
            .id(SharedString::from(format!("fleet-card-{}", id.as_str())))
            .flex_1()
            .min_w_0()
            .min_h(px(270.0))
            .rounded(px(12.0))
            .bg(p.surface_bg)
            .border_1()
            .border_color(if is_selected { p.coral } else { p.border })
            .overflow_hidden()
            .flex()
            .flex_col()
            .hover(move |s| s.border_color(hover_border))
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.bg(drop_bg).border_color(drop_border)
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                let accepted = this.state.handle_dropped_paths(paths.paths());
                if !accepted.is_empty() {
                    this.emit(
                        FleetAction::InstallApk {
                            target_instance: Some(id_drop.clone()),
                            paths: accepted,
                        },
                        window,
                        cx,
                    );
                }
                cx.notify();
            }))
            // Subtle top status indicator bar (VYRA "• Active instance" aesthetic)
            .child(
                div()
                    .w_full()
                    .flex_shrink_0()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .child(status_dot_animated(
                                        SharedString::from(format!("card-dot-{}", id.as_str())),
                                        accent,
                                        status_pulsing,
                                    )),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                    .text_size(px(10.0))
                                    .text_color(accent)
                                    .overflow_hidden().whitespace_nowrap()
                                    .child(status_caption),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("card-select-{}", id.as_str())))
                            .w(px(16.0))
                            .h(px(16.0))
                            .flex_shrink_0()
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if is_selected {
                                p.coral
                            } else {
                                p.border_strong
                            })
                            .bg(if is_selected {
                                p.coral
                            } else {
                                ZydraColors::transparent()
                            })
                            .text_color(rgb(0x111113))
                            .flex()
                            .items_center()
                            .justify_center()
                            .font(ZydraFonts::ui_font(FontWeight::BOLD))
                            .text_size(px(10.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.state.toggle_select(&id_select);
                                cx.notify();
                            }))
                            .child(if is_selected { "✓" } else { "" }),
                    ),
            )
            // Theme-adapted compact phone bezel + sparkline preview
            .child(device_card_preview_themed(item, p))
            // Compact card body + signature bottom-right circular `↗` button
            .child(
                div()
                    .w_full()
                    .flex_grow()
                    .flex_shrink_0()
                    .min_w_0()
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(9.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(9.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                            .text_size(px(13.5))
                                            .line_height(px(17.0))
                                            .text_color(p.text_primary)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                            .text_size(px(10.5))
                                            .text_color(p.text_muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(format!("{} · {adb_label}", id.as_str())),
                                    ),
                            )
                            .child(
                                // Compact RAM / Boot telemetry row + slim progress bar
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .min_w_0()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                            .text_size(px(10.5))
                                            .text_color(p.text_secondary)
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .overflow_hidden().whitespace_nowrap()
                                                    .child(format!(
                                                        "{:.0} / {} MB",
                                                        item.metrics.rss_mb, max_ram
                                                    )),
                                            )
                                            .child(div().flex_shrink_0().child(boot_str)),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(2.5))
                                            .rounded(ZydraRadii::pill())
                                            .bg(p.border)
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(if is_active {
                                                        ram_frac.max(0.06)
                                                    } else {
                                                        0.0
                                                    }))
                                                    .rounded(ZydraRadii::pill())
                                                    .bg(accent),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        // Footer action row: compact controls left + circular `↗` Focus Stage button right
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .pt(px(2.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        desktop_outlined_button(
                                            SharedString::from(format!(
                                                "card-power-{}",
                                                id.as_str()
                                            )),
                                            if is_active { t.btn_stop } else { t.btn_start },
                                            p,
                                        )
                                        .h(px(24.0))
                                        .px(px(8.0))
                                        .text_size(px(11.0))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if is_active {
                                                this.emit(
                                                    FleetAction::StopInstance(id_power.clone()),
                                                    window,
                                                    cx,
                                                );
                                            } else {
                                                this.emit(
                                                    FleetAction::StartInstance {
                                                        id: id_power.clone(),
                                                        headless: false,
                                                    },
                                                    window,
                                                    cx,
                                                );
                                            }
                                        })),
                                    )
                                    .child(
                                        desktop_toolbar_button(
                                            SharedString::from(format!(
                                                "card-headless-{}",
                                                id.as_str()
                                            )),
                                            if is_headless {
                                                t.btn_attach_ui
                                            } else {
                                                t.btn_headless
                                            },
                                            is_headless,
                                            p,
                                        )
                                        .h(px(24.0))
                                        .px(px(7.0))
                                        .text_size(px(11.0))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.emit(
                                                FleetAction::ToggleHeadless {
                                                    id: id_headless.clone(),
                                                    headless: !is_headless,
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        desktop_toolbar_button(
                                            SharedString::from(format!(
                                                "card-clone-{}",
                                                id.as_str()
                                            )),
                                            t.btn_clone,
                                            false,
                                            p,
                                        )
                                        .h(px(24.0))
                                        .px(px(7.0))
                                        .text_size(px(11.0))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.emit(
                                                FleetAction::CloneInstance {
                                                    id: id_clone.clone(),
                                                    new_name: clone_name.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        })),
                                    )
                                    .child(
                                        desktop_danger_button(
                                            SharedString::from(format!(
                                                "card-delete-{}",
                                                id.as_str()
                                            )),
                                            t.btn_delete,
                                            p,
                                        )
                                        .h(px(24.0))
                                        .px(px(6.0))
                                        .text_size(px(11.0))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.emit(
                                                FleetAction::DeleteInstance(id_delete.clone()),
                                                window,
                                                cx,
                                            );
                                        })),
                                    ),
                            )
                            .child(
                                circular_arrow_button(
                                    SharedString::from(format!("card-open-{}", id.as_str())),
                                    false,
                                    p,
                                )
                                .flex_shrink_0()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.emit(
                                        FleetAction::OpenPlayer(id_open.clone()),
                                        window,
                                        cx,
                                    );
                                })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_instances_tab(
        &self,
        window: &Window,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.state.locale.strings();
        let viewport_w = f32::from(window.viewport_size().width);
        let grid_cols: usize = if viewport_w < 900.0 { 2 } else { 3 };

        let visible: Vec<&FleetInstanceItem> = self.state.filtered_instances();
        let fleet_body: AnyElement = if visible.is_empty() {
            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .overflow_hidden()
                .rounded(px(12.0))
                .bg(p.surface_bg)
                .border_1()
                .border_color(p.border)
                .p(px(32.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                        .text_size(px(15.0))
                        .text_color(p.text_primary)
                        .text_center()
                        .child(if self.state.instances.is_empty() {
                            t.empty_fleet_title
                        } else {
                            t.palette_empty
                        }),
                )
                .child(
                    div()
                        .max_w(px(520.0))
                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                        .text_size(px(12.5))
                        .text_color(p.text_secondary)
                        .text_center()
                        .child(t.empty_fleet_desc),
                )
                .child(
                    div()
                        .pt(px(4.0))
                        .child(
                            desktop_primary_button("empty-create-instance", t.btn_new_instance, p)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.emit(
                                        FleetAction::CreateInstance { name: None },
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
                .into_any_element()
        } else {
            match self.state.view_mode {
                FleetViewMode::Table => self.render_instances_table(&visible, p, cx),
                FleetViewMode::Grid => {
                    let rows: Vec<AnyElement> = visible
                        .chunks(grid_cols)
                        .map(|chunk| {
                            let mut row = div()
                                .w_full()
                                .flex_shrink_0()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .gap(px(12.0));
                            for item in chunk {
                                row = row.child(self.render_instance_grid_card(item, p, cx));
                            }
                            for _ in chunk.len()..grid_cols {
                                row = row.child(div().flex_1().min_w_0());
                            }
                            row.into_any_element()
                        })
                        .collect();

                    div()
                        .w_full()
                        .flex_shrink_0()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .children(rows)
                        .into_any_element()
                }
            }
        };

        div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.render_telemetry_bento(window, p, cx))
            .child(self.render_pulse_strip(p, cx))
            .child(self.render_desktop_toolbar(window, p, cx))
            .child(fleet_body)
    }

    fn render_apps_tab(
        &self,
        window: &Window,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.state.locale.strings();
        let packages = self.state.all_installed_packages();
        let drag_active = self.state.apk_drag_active;
        let feedback = self.state.last_drop_feedback.clone();
        let drop_bg = p.coral_soft;
        let drop_border = p.coral;

        let toolbar = div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .min_h(px(36.0))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(desktop_section_label(t.apps_title, p))
                    .child(desktop_badge(format!("{} pkgs", packages.len()), p))
                    .child(self.render_search_input(
                        "apps-search-box",
                        "apps-search-caret",
                        "apps-search-clear",
                        px(230.0),
                        t.search_instances_placeholder,
                        window,
                        p,
                        cx,
                    )),
            )
            .child(
                desktop_primary_button("apps-install-apk", t.btn_install_apk, p).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.emit(FleetAction::OpenInstallApkDialog, window, cx);
                    }),
                ),
            );

        let drop_strip = div()
            .id("apps-apk-dropzone")
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(10.0))
            .bg(if drag_active {
                p.coral_soft
            } else {
                p.surface_bg
            })
            .border_1()
            .border_dashed()
            .border_color(if drag_active {
                p.coral
            } else {
                p.border_strong
            })
            .px(px(14.0))
            .py(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.bg(drop_bg).border_color(drop_border)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let accepted = this.state.handle_dropped_paths(paths.paths());
                if !accepted.is_empty() {
                    let target = this.state.selected_ids.iter().next().cloned();
                    this.emit(
                        FleetAction::InstallApk {
                            target_instance: target,
                            paths: accepted,
                        },
                        window,
                        cx,
                    );
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(desktop_coral_badge("APK DROP", p).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                            .text_size(px(12.0))
                            .text_color(p.text_primary)
                            .overflow_hidden().whitespace_nowrap()
                            .child(feedback.unwrap_or_else(|| t.apps_drop_hint.to_string())),
                    ),
            )
            .child(
                desktop_outlined_button("apps-dropzone-browse", t.btn_install_apk, p)
                    .flex_shrink_0()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.emit(FleetAction::OpenInstallApkDialog, window, cx);
                    })),
            );

        let table_view: AnyElement = if packages.is_empty() {
            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .overflow_hidden()
                .rounded(px(12.0))
                .bg(p.surface_bg)
                .border_1()
                .border_color(p.border)
                .p(px(32.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                        .text_size(px(15.0))
                        .text_color(p.text_primary)
                        .text_center()
                        .child(t.apps_empty),
                )
                .child(
                    div()
                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                        .text_size(px(12.5))
                        .text_color(p.text_secondary)
                        .text_center()
                        .child(t.apps_drop_hint),
                )
                .into_any_element()
        } else {
            let total_rows = packages.len();
            let header = div()
                .w_full()
                .min_w_0()
                .h(px(30.0))
                .flex_shrink_0()
                .bg(p.surface_bg)
                .border_b_1()
                .border_color(p.border)
                .px(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(table_header_cell("PACKAGE", p).flex_1().min_w_0().overflow_hidden().whitespace_nowrap())
                .child(
                    table_header_cell(t.col_instance, p)
                        .w(px(136.0))
                        .flex_shrink_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(
                    table_header_cell("VERSION", p)
                        .w(px(82.0))
                        .flex_shrink_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(
                    table_header_cell("ABI", p)
                        .w(px(88.0))
                        .flex_shrink_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(
                    table_header_cell("SIZE", p)
                        .w(px(64.0))
                        .flex_shrink_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(
                    table_header_cell(t.col_actions, p)
                        .w(px(168.0))
                        .flex_shrink_0()
                        .flex()
                        .justify_end(),
                );

            let rows = packages.into_iter().enumerate().map(
                |(idx, (instance_id, instance_name, pkg))| {
                    let pkg_launch = pkg.package_name.clone();
                    let pkg_uninstall = pkg.package_name.clone();
                    let inst_launch = instance_id.clone();
                    let inst_uninstall = instance_id.clone();
                    let size_mb = pkg.size_bytes as f64 / (1024.0 * 1024.0);
                    let is_last = idx + 1 == total_rows;
                    let row_bg = if idx % 2 == 1 {
                        p.surface_bg.opacity(0.4)
                    } else {
                        p.canvas_bg
                    };
                    let hover_bg = p.surface_hover;

                    div()
                        .id(SharedString::from(format!("app-row-{idx}")))
                        .w_full()
                        .min_w_0()
                        .h(px(42.0))
                        .flex_shrink_0()
                        .px(px(12.0))
                        .bg(row_bg)
                        .when(!is_last, |el| {
                            el.border_b_1().border_color(p.border_subtle)
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .hover(move |s| s.bg(hover_bg))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .gap(px(1.0))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                        .text_size(px(12.5))
                                        .line_height(px(15.0))
                                        .text_color(p.text_primary)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(pkg.label),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.0))
                                        .line_height(px(12.0))
                                        .text_color(p.text_muted)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(pkg.package_name),
                                ),
                        )
                        .child(
                            div()
                                .w(px(136.0))
                                .flex_shrink_0()
                                .min_w_0()
                                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                                .text_size(px(11.5))
                                .text_color(p.text_secondary)
                                .overflow_hidden().whitespace_nowrap()
                                .child(instance_name),
                        )
                        .child(
                            div()
                                .w(px(82.0))
                                .flex_shrink_0()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .child(
                                    desktop_badge(format!("v{}", pkg.version_name), p)
                                        .max_w_full()
                                        .overflow_hidden().whitespace_nowrap(),
                                ),
                        )
                        .child(
                            div()
                                .w(px(88.0))
                                .flex_shrink_0()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .items_center()
                                .child(if pkg.has_native_arm64 {
                                    desktop_coral_badge("arm64-v8a", p)
                                } else {
                                    desktop_badge("dex-only", p)
                                }),
                        )
                        .child(
                            div()
                                .w(px(64.0))
                                .flex_shrink_0()
                                .min_w_0()
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(11.0))
                                .text_color(p.text_secondary)
                                .overflow_hidden().whitespace_nowrap()
                                .child(format!("{size_mb:.1} MB")),
                        )
                        .child(
                            div()
                                .w(px(168.0))
                                .flex_shrink_0()
                                .overflow_hidden()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_end()
                                .gap(px(4.0))
                                .child(
                                    desktop_primary_button(
                                        SharedString::from(format!("app-launch-{idx}")),
                                        t.btn_launch,
                                        p,
                                    )
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .text_size(px(11.0))
                                    .flex_shrink_0()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.emit(
                                            FleetAction::LaunchPackage {
                                                instance_id: inst_launch.clone(),
                                                package_name: pkg_launch.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                                .child(
                                    desktop_danger_button(
                                        SharedString::from(format!("app-uninstall-{idx}")),
                                        t.btn_uninstall,
                                        p,
                                    )
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .text_size(px(11.0))
                                    .flex_shrink_0()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.emit(
                                            FleetAction::UninstallPackage {
                                                instance_id: inst_uninstall.clone(),
                                                package_name: pkg_uninstall.clone(),
                                            },
                                            window,
                                            cx,
                                        );
                                    })),
                                ),
                        )
                },
            );

            div()
                .w_full()
                .flex_shrink_0()
                .min_w_0()
                .rounded(px(10.0))
                .bg(p.canvas_bg)
                .border_1()
                .border_color(p.border)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(header)
                .children(rows)
                .into_any_element()
        };

        div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(toolbar)
            .child(drop_strip)
            .child(table_view)
    }

    fn render_api_mcp_tab(&self, p: &ZydraPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.state.locale.strings();
        let lang = self.state.snippet_language;
        let (filename, snippet) = self.state.snippet_for(lang);
        let snippet_for_copy = snippet.clone();
        let label_for_copy = lang.label().to_string();
        let copied_match = self.state.copied_snippet_label.as_deref() == Some(lang.label());

        let api_endpoint = self.state.api_endpoint();
        let adb_port = self.state.adb_server_port();
        let socket_display = self
            .state
            .daemon_status
            .as_ref()
            .map(|d| d.socket_path.display().to_string())
            .unwrap_or_else(|| "~/.zydra/daemon.sock".to_string());

        let code_lines: Vec<AnyElement> = snippet
            .lines()
            .enumerate()
            .map(|(line_ix, line)| {
                let trimmed = line.trim_start();
                let line_color = if trimmed.starts_with('#') {
                    p.text_muted
                } else if line.contains("http://") || line.contains('"') || line.contains('\'') {
                    p.code_string
                } else if trimmed.starts_with("claude")
                    || trimmed.starts_with("zydra")
                    || trimmed.starts_with("adb")
                    || trimmed.starts_with("curl")
                    || trimmed.starts_with("const ")
                    || trimmed.starts_with("await ")
                    || trimmed.starts_with("import ")
                    || trimmed.starts_with("print(")
                {
                    p.code_key
                } else {
                    p.text_primary
                };

                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(12.0))
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(12.0))
                    .line_height(px(20.0))
                    .child(
                        div()
                            .w(px(22.0))
                            .flex_shrink_0()
                            .text_right()
                            .text_color(p.text_muted.opacity(0.65))
                            .child(format!("{}", line_ix + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_color(line_color)
                            .child(line.to_string()),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .w_full()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(14.0))
            .child(
                // Left column: Local Endpoints + Runtime Capabilities
                div()
                    .w(px(340.0))
                    .flex_shrink_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .rounded(px(12.0))
                            .bg(p.surface_bg)
                            .border_1()
                            .border_color(p.border)
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        desktop_section_label(t.api_endpoints_heading, p)
                                            .min_w_0()
                                            .overflow_hidden().whitespace_nowrap(),
                                    )
                                    .child(
                                        desktop_coral_badge("MCP · REST · ADB", p).flex_shrink_0(),
                                    ),
                            )
                            .child(endpoint_row(
                                "REST / WS API",
                                format!("http://{api_endpoint}/v1"),
                                p,
                            ))
                            .child(endpoint_row("ADB Bridge", format!("127.0.0.1:{adb_port}"), p))
                            .child(endpoint_row("MCP Stdio", "zydra mcp".to_string(), p))
                            .child(endpoint_row("Daemon Socket", socket_display, p)),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .rounded(px(12.0))
                            .bg(p.surface_bg)
                            .border_1()
                            .border_color(p.border)
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                desktop_section_label(t.api_control_plane_heading, p)
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap(),
                            )
                            .child(checklist_row(t.api_check_mcp, p))
                            .child(checklist_row(t.api_check_adb, p))
                            .child(checklist_row(t.api_check_leases, p))
                            .child(checklist_row(t.api_check_uiautomator, p)),
                    ),
            )
            .child(
                // Right column: Language Tab Pills + Theme-Harmonized Console Panel
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(desktop_section_label(t.api_snippets_heading, p))
                                    .child(
                                        div()
                                            .p(px(2.0))
                                            .rounded(px(7.0))
                                            .bg(p.surface_bg)
                                            .border_1()
                                            .border_color(p.border)
                                            .flex()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(2.0))
                                            .children(SnippetLanguage::ALL.into_iter().map(
                                                |tab_lang| {
                                                    let active =
                                                        self.state.snippet_language == tab_lang;
                                                    desktop_segmented_item(
                                                        SharedString::from(format!(
                                                            "snippet-tab-{tab_lang:?}"
                                                        )),
                                                        tab_lang.label(),
                                                        active,
                                                        p,
                                                    )
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.state.snippet_language = tab_lang;
                                                        cx.notify();
                                                    }))
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                desktop_primary_button(
                                    "api-copy-snippet",
                                    if copied_match {
                                        format!("{} ✓", t.btn_copied)
                                    } else {
                                        t.btn_copy.to_string()
                                    },
                                    p,
                                )
                                .flex_shrink_0()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        snippet_for_copy.clone(),
                                    ));
                                    this.state.copied_snippet_label = Some(label_for_copy.clone());
                                    this.emit(
                                        FleetAction::CopySnippet {
                                            label: label_for_copy.clone(),
                                            content: snippet_for_copy.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .rounded(px(12.0))
                            .bg(p.console_bg)
                            .border_1()
                            .border_color(p.border)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                // Console Header
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .bg(p.console_header_bg)
                                    .border_b_1()
                                    .border_color(p.border)
                                    .px(px(14.0))
                                    .py(px(9.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(5.5))
                                                    .child(
                                                        div()
                                                            .w(px(7.5))
                                                            .h(px(7.5))
                                                            .rounded(ZydraRadii::pill())
                                                            .bg(p.ember),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(7.5))
                                                            .h(px(7.5))
                                                            .rounded(ZydraRadii::pill())
                                                            .bg(p.sunbeam),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(7.5))
                                                            .h(px(7.5))
                                                            .rounded(ZydraRadii::pill())
                                                            .bg(p.sprout),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                                    .text_size(px(11.5))
                                                    .text_color(p.text_primary)
                                                    .overflow_hidden().whitespace_nowrap()
                                                    .child(filename),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                            .text_size(px(10.5))
                                            .text_color(p.text_muted)
                                            .child(format!("{} · UTF-8", lang.label())),
                                    ),
                            )
                            .child(
                                // Code Body
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .p(px(16.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .children(code_lines),
                            )
                            .child(
                                // Console Footer
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .bg(p.console_header_bg)
                                    .border_t_1()
                                    .border_color(p.border)
                                    .px(px(14.0))
                                    .py(px(8.0))
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                            .text_size(px(10.5))
                                            .text_color(p.text_muted)
                                            .overflow_hidden().whitespace_nowrap()
                                            .child(t.api_check_mcp),
                                    )
                                    .child(
                                        desktop_badge(format!("api :{api_endpoint}"), p)
                                            .flex_shrink_0(),
                                    ),
                            ),
                    ),
            )
    }
}

impl Focusable for FleetWorkspaceView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FleetWorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_double_buffered_frames(window, cx);
        let p = self.state.theme.palette();
        let ram_banner = self.render_ram_warning_banner(&p);
        let active_body: AnyElement = match self.state.active_tab {
            FleetNavTab::Instances => self.render_instances_tab(window, &p, cx).into_any_element(),
            FleetNavTab::Apps => self.render_apps_tab(window, &p, cx).into_any_element(),
            FleetNavTab::ApiAndMcp => self.render_api_mcp_tab(&p, cx).into_any_element(),
        };

        div()
            .id("zydra-fleet-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(p.canvas_bg)
            .text_color(p.text_primary)
            .font(ZydraFonts::ui_font(FontWeight::NORMAL))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("zydra-fleet-scroll")
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .flex()
                    .flex_col()
                    .p(px(16.0))
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            .pb(px(20.0))
                            .when_some(ram_banner, |el, banner| el.child(banner))
                            .child(active_body),
                    ),
            )
    }
}

fn table_header_cell(label: &str, p: &ZydraPalette) -> gpui::Div {
    div()
        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
        .text_size(px(10.5))
        .line_height(px(13.0))
        .text_color(p.text_muted)
        .child(label.to_string())
}

fn status_short_label(status: InstanceStatus, locale: Locale) -> &'static str {
    let t = locale.strings();
    match status {
        InstanceStatus::Running => t.filter_running,
        InstanceStatus::Headless => t.filter_headless,
        InstanceStatus::Stopped => t.filter_stopped,
        InstanceStatus::Starting => match locale {
            Locale::En => "Starting",
            Locale::Vi => "Khởi động",
            Locale::ZhCn => "启动中",
            Locale::Ja => "起動中",
            Locale::Ko => "시작 중",
            Locale::Es => "Iniciando",
        },
        InstanceStatus::Paused => match locale {
            Locale::En => "Paused",
            Locale::Vi => "Tạm dừng",
            Locale::ZhCn => "已暂停",
            Locale::Ja => "一時停止",
            Locale::Ko => "일시정지",
            Locale::Es => "Pausada",
        },
        InstanceStatus::Error => match locale {
            Locale::En => "Error",
            Locale::Vi => "Lỗi",
            Locale::ZhCn => "错误",
            Locale::Ja => "エラー",
            Locale::Ko => "오류",
            Locale::Es => "Error",
        },
    }
}

fn endpoint_row(label: &str, value: String, p: &ZydraPalette) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .pt(px(7.0))
        .border_t_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex_shrink_0()
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(px(11.0))
                .text_color(p.text_muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(11.5))
                .text_color(p.text_primary)
                .overflow_hidden().whitespace_nowrap()
                .child(value),
        )
}

fn checklist_row(text: &str, p: &ZydraPalette) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(8.0))
        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
        .text_size(px(12.0))
        .line_height(px(17.0))
        .text_color(p.text_secondary)
        .child(
            div()
                .flex_shrink_0()
                .font(ZydraFonts::mono_font(FontWeight::BOLD))
                .text_size(px(11.0))
                .text_color(p.sprout)
                .child("✓"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(text.to_string()),
        )
}

/// Small fluent helpers so we don't need extra trait imports for `.when` / `.when_some`.
trait FluentHelpers: Sized {
    fn when(self, cond: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if cond { f(self) } else { self }
    }

    fn when_some<T>(self, opt: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match opt {
            Some(v) => f(self, v),
            None => self,
        }
    }
}

impl FluentHelpers for gpui::Div {}
impl FluentHelpers for gpui::Stateful<gpui::Div> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_short_label_covers_all_statuses_and_all_6_locales() {
        let statuses = [
            InstanceStatus::Running,
            InstanceStatus::Starting,
            InstanceStatus::Headless,
            InstanceStatus::Paused,
            InstanceStatus::Stopped,
            InstanceStatus::Error,
        ];
        for loc in Locale::ALL {
            for status in statuses {
                assert!(
                    !status_short_label(status, loc).is_empty(),
                    "empty status label for {status:?} in {loc:?}"
                );
            }
        }
    }
}
