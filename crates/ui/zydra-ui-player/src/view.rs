//! `FocusPlayerView` — Native macOS 3-pane Focus Stage, Collapsible Inspector & Developer Console
//! supporting both Warm-Alabaster Light and Warm-Obsidian Dark modes.

use crate::i18n::player_copy;
use crate::stage::{
    bounds_to_viewport_rect, render_screen_content, render_tap_ripple_overlay, stage_screen_size_px,
};
use crate::state::{
    PlayerAction, PlayerState, ViewportRect, classify_pointer_gesture, map_keystroke_to_input_event,
    normalize_point_to_device, normalize_point_unit,
};
use crate::terminal::{CONSOLE_HEIGHT_PX, render_developer_terminal};
use crate::widgets::{INSPECTOR_WIDTH_PX, render_widgets_drawer};
use gpui::{
    App, Context, ExternalPaths, FocusHandle, Focusable, FontWeight, Image, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, RenderImage, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use zydra_theme::{
    Locale, ResolvedTheme, ZydraColors, ZydraFonts, ZydraPalette, ZydraRadii, ambient_coral_orb,
    desktop_badge, desktop_keycap, desktop_outlined_button, desktop_toolbar_button,
    status_dot_animated,
};
use zydra_types::{
    HookSpec, HttpTrafficEntry, InputEvent, InstanceMetrics, InstanceProfile, InstanceStatus,
    LogEntry, SnapshotInfo, UiNode,
};

/// Height of the sleek native Device Stage Control Strip.
const CONTROL_STRIP_HEIGHT_PX: f32 = 36.0;

/// Action callback invoked whenever the user interacts with [`FocusPlayerView`].
pub type PlayerActionHandler = Arc<dyn Fn(PlayerAction, &mut Window, &mut App) + Send + Sync>;

#[derive(Debug, Clone, Copy)]
struct ActivePointerPress {
    device_start: (f32, f32),
    norm_start: (f32, f32),
    started_at: Instant,
}

/// Interactive Focus Player GPUI view for a single native Android 14 instance.
pub struct FocusPlayerView {
    state: PlayerState,
    on_action: Option<PlayerActionHandler>,
    focus_handle: FocusHandle,
    stage_focus_handle: FocusHandle,
    adb_focus_handle: FocusHandle,
    /// Updated during prepaint with the exact rendered window bounds of the virtual Android screen.
    stage_bounds: Rc<Cell<ViewportRect>>,
    active_press: Option<ActivePointerPress>,
    /// Double-buffered pre-decoded GPU texture kept visible while the next PNG frame decodes
    /// asynchronously, eliminating any blank/black flash on every tap or frame update.
    displayed_render_image: Option<Arc<RenderImage>>,
    decoded_source_image: Option<Arc<Image>>,
}

impl FocusPlayerView {
    pub fn new(profile: InstanceProfile, cx: &mut Context<Self>) -> Self {
        Self {
            state: PlayerState::new(profile),
            on_action: None,
            focus_handle: cx.focus_handle(),
            stage_focus_handle: cx.focus_handle(),
            adb_focus_handle: cx.focus_handle(),
            stage_bounds: Rc::new(Cell::new(ViewportRect::default())),
            active_press: None,
            displayed_render_image: None,
            decoded_source_image: None,
        }
    }

    pub fn from_state(state: PlayerState, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            on_action: None,
            focus_handle: cx.focus_handle(),
            stage_focus_handle: cx.focus_handle(),
            adb_focus_handle: cx.focus_handle(),
            stage_bounds: Rc::new(Cell::new(ViewportRect::default())),
            active_press: None,
            displayed_render_image: None,
            decoded_source_image: None,
        }
    }

    pub fn on_action(
        mut self,
        handler: impl Fn(PlayerAction, &mut Window, &mut App) + Send + Sync + 'static,
    ) -> Self {
        self.on_action = Some(Arc::new(handler));
        self
    }

    pub fn set_action_handler(&mut self, handler: PlayerActionHandler) {
        self.on_action = Some(handler);
    }

    pub fn state(&self) -> &PlayerState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut PlayerState {
        &mut self.state
    }

    pub(crate) fn emit_action(&self, action: PlayerAction, window: &mut Window, cx: &mut App) {
        tracing::debug!(?action, "FocusPlayerView emitting action");
        if let Some(handler) = &self.on_action {
            handler(action, window, cx);
        }
    }

    pub(crate) fn focus_adb_prompt(&self, window: &mut Window) {
        window.focus(&self.adb_focus_handle);
    }

    // --- Theme & 3-pane visibility controls ---

    pub fn set_theme(&mut self, mode: ResolvedTheme, cx: &mut Context<Self>) {
        if self.state.theme != mode {
            self.state.set_theme(mode);
            cx.notify();
        }
    }

    pub fn set_locale(&mut self, locale: Locale, cx: &mut Context<Self>) {
        if self.state.locale != locale {
            self.state.set_locale(locale);
            cx.notify();
        }
    }

    pub fn set_inspector_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.state.inspector_open != open {
            self.state.set_inspector_open(open);
            cx.notify();
        }
    }

    pub fn set_show_back_button(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.state.show_back_button != show {
            self.state.set_show_back_button(show);
            cx.notify();
        }
    }

    pub fn set_console_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.state.terminal_expanded != open {
            self.state.set_console_open(open);
            cx.notify();
        }
    }

    // --- Ergonomic live data push helpers for `apps/zydra-desktop` ---

    pub fn update_profile(&mut self, profile: InstanceProfile, cx: &mut Context<Self>) {
        self.state.profile = profile;
        cx.notify();
    }

    pub fn update_metrics(&mut self, metrics: InstanceMetrics, cx: &mut Context<Self>) {
        self.state.record_metrics(metrics);
        cx.notify();
    }

    pub fn update_frame_png(&mut self, png_bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.state.set_frame_png(png_bytes) {
            cx.notify();
        }
    }

    /// Resolve `state.frame_image` into a synchronous [`RenderImage`] using GPUI's background
    /// asset decoder while keeping the previously decoded frame painted until the new frame is
    /// ready (zero blank/black flash between interactions).
    fn sync_double_buffered_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.state.frame_image.clone() else {
            self.displayed_render_image = None;
            if let Some(old) = self.decoded_source_image.take() {
                old.remove_asset(cx);
            }
            return;
        };

        if self
            .decoded_source_image
            .as_ref()
            .is_some_and(|d| d.id() == pending.id())
            && self.displayed_render_image.is_some()
        {
            return;
        }

        if let Some(decoded) = pending.clone().use_render_image(window, cx) {
            let next_id = pending.id();
            self.displayed_render_image = Some(decoded);
            if let Some(old) = self.decoded_source_image.replace(pending) {
                if old.id() != next_id {
                    old.remove_asset(cx);
                }
            }
        }
    }

    pub fn set_snapshots(&mut self, snapshots: Vec<SnapshotInfo>, cx: &mut Context<Self>) {
        self.state.snapshots = snapshots;
        cx.notify();
    }

    pub fn set_ui_tree(&mut self, root: Option<UiNode>, cx: &mut Context<Self>) {
        self.state.ui_tree = root;
        cx.notify();
    }

    pub fn set_hooks(&mut self, hooks: Vec<HookSpec>, cx: &mut Context<Self>) {
        self.state.hooks = hooks;
        cx.notify();
    }

    pub fn push_log(&mut self, entry: LogEntry, cx: &mut Context<Self>) {
        self.state.logcat.push(entry);
        if self.state.logcat.len() > 2_000 {
            let drain = self.state.logcat.len() - 2_000;
            self.state.logcat.drain(..drain);
        }
        cx.notify();
    }

    pub fn push_http_traffic(&mut self, entry: HttpTrafficEntry, cx: &mut Context<Self>) {
        self.state.http_traffic.push(entry);
        if self.state.http_traffic.len() > 500 {
            self.state.http_traffic.remove(0);
        }
        cx.notify();
    }

    pub fn push_adb_output(&mut self, output: impl Into<String>, cx: &mut Context<Self>) {
        for line in output.into().lines() {
            self.state.adb_history.push(crate::state::AdbShellLine {
                is_command: false,
                text: line.to_string(),
            });
        }
        cx.notify();
    }

    fn handle_stage_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.stage_focus_handle);
        let rect = self.stage_bounds.get();
        let dims = self.state.device_dimensions();
        let px_x = f32::from(event.position.x);
        let px_y = f32::from(event.position.y);

        if let (Some(dev_pt), Some(norm_pt)) = (
            normalize_point_to_device(rect, px_x, px_y, dims),
            normalize_point_unit(rect, px_x, px_y, dims),
        ) {
            self.active_press = Some(ActivePointerPress {
                device_start: dev_pt,
                norm_start: norm_pt,
                started_at: Instant::now(),
            });
            let id = self.state.profile.id.clone();
            self.emit_action(
                PlayerAction::SendInput {
                    id,
                    event: InputEvent::TouchDown {
                        pointer_id: 0,
                        x: dev_pt.0,
                        y: dev_pt.1,
                    },
                },
                window,
                cx,
            );
        }
    }

    fn handle_stage_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_press.is_none() || !event.dragging() {
            return;
        }
        let rect = self.stage_bounds.get();
        let dims = self.state.device_dimensions();
        let px_x = f32::from(event.position.x);
        let px_y = f32::from(event.position.y);
        if let Some(dev_pt) = normalize_point_to_device(rect, px_x, px_y, dims) {
            let id = self.state.profile.id.clone();
            self.emit_action(
                PlayerAction::SendInput {
                    id,
                    event: InputEvent::TouchMove {
                        pointer_id: 0,
                        x: dev_pt.0,
                        y: dev_pt.1,
                    },
                },
                window,
                cx,
            );
        }
    }

    fn handle_stage_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.active_press.take() else {
            return;
        };
        let rect = self.stage_bounds.get();
        let dims = self.state.device_dimensions();
        let px_x = f32::from(event.position.x);
        let px_y = f32::from(event.position.y);

        let dev_end =
            normalize_point_to_device(rect, px_x, px_y, dims).unwrap_or(press.device_start);
        let norm_end = normalize_point_unit(rect, px_x, px_y, dims).unwrap_or(press.norm_start);
        let elapsed_ms = press.started_at.elapsed().as_millis().min(2_000) as u32;

        let gesture = classify_pointer_gesture(press.device_start, dev_end, elapsed_ms);
        let is_swipe = matches!(gesture, InputEvent::Swipe { .. });

        self.state
            .record_ripple(press.norm_start, norm_end, is_swipe);
        let id = self.state.profile.id.clone();
        self.emit_action(
            PlayerAction::SendInput {
                id,
                event: gesture,
            },
            window,
            cx,
        );
        cx.notify();
    }

    fn handle_stage_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(input) = map_keystroke_to_input_event(
            event.keystroke.key.as_str(),
            event.keystroke.key_char.as_deref(),
            event.keystroke.modifiers.control,
            event.keystroke.modifiers.platform,
        ) {
            let id = self.state.profile.id.clone();
            self.emit_action(PlayerAction::SendInput { id, event: input }, window, cx);
        }
    }

    /// Sleek 36px native Device Stage Control Strip (`p.titlebar_bg`, `1px` bottom border `p.border`).
    fn render_control_strip(
        &self,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.state.strings();
        let pc = player_copy(self.state.locale);
        let profile = &self.state.profile;
        let metrics = self.state.metrics;
        let is_headless = self.state.is_headless();
        let recording = self.state.recording;
        let console_open = self.state.terminal_expanded;
        let inspector_open = self.state.inspector_open;
        let show_back = self.state.show_back_button;

        let status_dot_col = match profile.status {
            InstanceStatus::Running => p.sprout,
            InstanceStatus::Starting => p.sunbeam,
            InstanceStatus::Headless => p.coral,
            InstanceStatus::Error => p.ember,
            InstanceStatus::Paused | InstanceStatus::Stopped => p.text_muted,
        };
        let status_pulsing = matches!(
            profile.status,
            InstanceStatus::Running | InstanceStatus::Starting
        );
        let model_badge = format!("{} · API {}", profile.identity.model, profile.identity.sdk_int);
        let live_stats = format!(
            "{:.0} MB · {:.0} fps · {}ms",
            metrics.rss_mb, metrics.fps, metrics.boot_ms
        );

        let mut left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .overflow_hidden();

        if show_back {
            left = left
                .child(
                    desktop_toolbar_button(
                        "player-back-fleet",
                        format!("← {}", t.nav_fleet),
                        false,
                        p,
                    )
                    .h(px(24.0))
                    .px(px(7.0))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.emit_action(PlayerAction::BackToFleet, window, cx);
                    })),
                )
                .child(div().w(px(1.0)).h(px(14.0)).flex_shrink_0().bg(p.border));
        }

        left = left
            .child(
                div()
                    .flex_shrink_0()
                    .child(status_dot_animated(
                        "player-live-dot",
                        status_dot_col,
                        status_pulsing,
                    )),
            )
            .child(
                div()
                    .min_w(px(48.0))
                    .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                    .text_size(px(13.0))
                    .line_height(px(16.0))
                    .text_color(p.text_primary)
                    .overflow_hidden().whitespace_nowrap()
                    .child(profile.name.clone()),
            )
            .child(
                desktop_badge(model_badge, p)
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap(),
            )
            .child(
                div()
                    .min_w_0()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .text_color(p.text_secondary)
                    .overflow_hidden().whitespace_nowrap()
                    .child(live_stats),
            );

        let rec_hover_bg = if recording {
            p.ember.opacity(0.22)
        } else {
            p.surface_hover
        };
        let rec_active_bg = if recording {
            p.ember.opacity(0.28)
        } else {
            p.surface_active
        };
        let rec_border_hover = if recording {
            p.ember
        } else {
            p.border_strong
        };

        let right = div()
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(3.5))
            .child(
                desktop_toolbar_button("player-android-back", t.btn_back, false, p)
                    .h(px(24.0))
                    .px(px(6.5))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let id = this.state.profile.id.clone();
                        this.emit_action(
                            PlayerAction::SendInput {
                                id,
                                event: InputEvent::Back,
                            },
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                desktop_toolbar_button("player-android-home", t.btn_home, false, p)
                    .h(px(24.0))
                    .px(px(6.5))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let id = this.state.profile.id.clone();
                        this.emit_action(
                            PlayerAction::SendInput {
                                id,
                                event: InputEvent::Home,
                            },
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                desktop_toolbar_button("player-rotate", t.btn_rotate, false, p)
                    .h(px(24.0))
                    .px(px(6.5))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let deg = this.state.cycle_orientation();
                        let id = this.state.profile.id.clone();
                        this.emit_action(PlayerAction::Rotate { id, degrees: deg }, window, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .w(px(1.0))
                    .h(px(14.0))
                    .mx(px(1.5))
                    .flex_shrink_0()
                    .bg(p.border),
            )
            .child(
                desktop_outlined_button("player-screenshot", t.btn_screenshot, p)
                    .h(px(24.0))
                    .px(px(7.5))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let id = this.state.profile.id.clone();
                        let notice = player_copy(this.state.locale).notice_screenshot_captured;
                        this.state.last_notice = Some(notice.into());
                        this.emit_action(PlayerAction::CaptureScreenshot(id), window, cx);
                        cx.notify();
                    })),
            )
            .child(
                // Record MP4 toggle button with pulsing p.ember indicator when recording
                div()
                    .id("player-record")
                    .h(px(24.0))
                    .px(px(7.5))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .rounded(px(6.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .border_1()
                    .border_color(if recording {
                        p.ember.opacity(0.6)
                    } else {
                        p.border
                    })
                    .bg(if recording {
                        p.ember.opacity(0.14)
                    } else {
                        p.surface_bg
                    })
                    .text_color(if recording { p.ember } else { p.text_primary })
                    .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                    .text_size(px(11.5))
                    .line_height(px(15.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(rec_hover_bg).border_color(rec_border_hover))
                    .active(move |s| s.bg(rec_active_bg))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let next = !this.state.recording;
                        this.state.recording = next;
                        let id = this.state.profile.id.clone();
                        this.emit_action(
                            PlayerAction::ToggleRecording { id, start: next },
                            window,
                            cx,
                        );
                        cx.notify();
                    }))
                    .child(status_dot_animated("record-mp4-dot", p.ember, recording))
                    .child(if recording {
                        t.btn_stop_rec
                    } else {
                        t.btn_record
                    }),
            )
            .child(
                desktop_toolbar_button(
                    "player-headless",
                    if is_headless {
                        t.btn_attach_ui
                    } else {
                        t.btn_headless
                    },
                    is_headless,
                    p,
                )
                .h(px(24.0))
                .px(px(6.5))
                .flex_shrink_0()
                .whitespace_nowrap()
                .on_click(cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    let next = !this.state.is_headless();
                    this.emit_action(
                        PlayerAction::ToggleHeadless { id, headless: next },
                        window,
                        cx,
                    );
                })),
            )
            .child(
                desktop_outlined_button("player-pop-out", t.btn_pop_out, p)
                    .h(px(24.0))
                    .px(px(7.5))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .on_click(cx.listener(|this, _, window, cx| {
                        let id = this.state.profile.id.clone();
                        this.emit_action(PlayerAction::PopOutWindow(id), window, cx);
                    })),
            )
            .child(
                div()
                    .w(px(1.0))
                    .h(px(14.0))
                    .mx(px(1.5))
                    .flex_shrink_0()
                    .bg(p.border),
            )
            .child(render_pane_toggle_pill(
                "player-toggle-console",
                t.status_console,
                "⌘J",
                console_open,
                p,
                cx.listener(|this, _, _, cx| {
                    let next = !this.state.terminal_expanded;
                    this.set_console_open(next, cx);
                }),
            ))
            .child(render_pane_toggle_pill(
                "player-toggle-inspector",
                pc.inspector_label,
                "⌘I",
                inspector_open,
                p,
                cx.listener(|this, _, _, cx| {
                    let next = !this.state.inspector_open;
                    this.set_inspector_open(next, cx);
                }),
            ));

        div()
            .w_full()
            .min_w_0()
            .h(px(CONTROL_STRIP_HEIGHT_PX))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(p.titlebar_bg)
            .border_b_1()
            .border_color(p.border)
            .px(px(10.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(left)
            .child(right)
    }

    fn render_center_stage(
        &self,
        p: &ZydraPalette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.state.strings();
        let dims = self.state.device_dimensions();
        let viewport = window.viewport_size();
        let inspector_w = if self.state.inspector_open {
            INSPECTOR_WIDTH_PX
        } else {
            0.0
        };
        let console_h = if self.state.terminal_expanded {
            CONSOLE_HEIGHT_PX
        } else {
            0.0
        };
        let keyboard_h = if self.state.virtual_keyboard_open {
            162.0
        } else {
            0.0
        };
        let avail_h = (f32::from(viewport.height)
            - CONTROL_STRIP_HEIGHT_PX
            - console_h
            - keyboard_h
            - 164.0)
            .clamp(140.0, 650.0);
        let avail_w =
            (f32::from(viewport.width) - inspector_w - 332.0).clamp(180.0, 720.0);
        let (screen_w, screen_h) = stage_screen_size_px(dims, avail_w, avail_h);

        let stage_bounds_cell = self.stage_bounds.clone();
        let stage_focused = self.stage_focus_handle.is_focused(window);
        let ripple = self.state.last_ripple;
        let notice = self.state.last_notice.clone();
        let has_notice = notice.is_some();
        let banner_text = notice.unwrap_or_else(|| t.stage_drop_apk_hint.to_string());

        let bezel_bg = if p.is_dark() {
            p.surface_elevated
        } else {
            p.surface_bg
        };
        let bezel_border = if stage_focused {
            p.coral_border
        } else {
            p.border_strong
        };
        let drag_bg = p.coral_soft;
        let drag_border = p.coral;
        let orb_intensity = if p.is_dark() { 0.56 } else { 0.62 };

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .relative()
            .bg(p.stage_backdrop)
            .overflow_hidden()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .p(px(16.0))
            .child(
                // Subtle optical coral ambient orb glow behind the device chassis
                div().absolute().child(ambient_coral_orb(
                    px((screen_w + 200.0).min(560.0)),
                    px((screen_h + 150.0).min(580.0)),
                    orb_intensity,
                )),
            )
            .child(
                // Horizontal row pairing the anodized phone chassis (with built-in Android 3-button
                // navigation bar) alongside a sleek vertical Side Hardware Keys dock.
                div()
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        // Anodized hardware phone bezel with top sensor pill, interactive screen,
                        // and built-in bottom Android 3-button virtual navigation bar (Back / Home / Recents).
                        div()
                            .relative()
                            .flex_shrink_0()
                            .bg(bezel_bg)
                            .rounded(px(28.0))
                            .border_1()
                            .border_color(bezel_border)
                            .p(px(9.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                                style.bg(drag_bg).border_color(drag_border)
                            })
                            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                                let accepted = this.state.handle_dropped_apks(paths.paths());
                                if !accepted.is_empty() {
                                    let id = this.state.profile.id.clone();
                                    this.emit_action(
                                        PlayerAction::InstallApk {
                                            id,
                                            paths: accepted,
                                        },
                                        window,
                                        cx,
                                    );
                                }
                                cx.notify();
                            }))
                            .child(
                                // Top hardware sensor pill + front camera optical dot
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(40.0))
                                            .h(px(3.5))
                                            .rounded(ZydraRadii::pill())
                                            .bg(p.border_strong),
                                    )
                                    .child(
                                        div()
                                            .w(px(5.0))
                                            .h(px(5.0))
                                            .rounded(ZydraRadii::pill())
                                            .bg(p.border_strong),
                                    ),
                            )
                            .child(
                                // Wrapper capturing exact child layout bounds for pixel-accurate coordinate mapping
                                div()
                                    .on_children_prepainted(move |children_bounds, _, _| {
                                        if let Some(first) = children_bounds.first() {
                                            stage_bounds_cell.set(bounds_to_viewport_rect(*first));
                                        }
                                    })
                                    .child(
                                        div()
                                            .id("player-interactive-screen")
                                            .track_focus(&self.stage_focus_handle)
                                            .relative()
                                            .w(px(screen_w))
                                            .h(px(screen_h))
                                            .rounded(px(18.0))
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(p.border)
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(Self::handle_stage_mouse_down),
                                            )
                                            .on_mouse_move(cx.listener(Self::handle_stage_mouse_move))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(Self::handle_stage_mouse_up),
                                            )
                                            .on_key_down(cx.listener(Self::handle_stage_key_down))
                                            .child(render_screen_content(
                                                &self.state.profile,
                                                self.displayed_render_image.clone(),
                                                dims,
                                                self.state.locale,
                                                p,
                                            ))
                                            .children(
                                                ripple.map(|r| render_tap_ripple_overlay(r, p)),
                                            ),
                                    ),
                            )
                            .child(self.render_android_nav_bar(screen_w, p, cx)),
                    )
                    .child(self.render_hardware_key_rail(p, cx)),
            )
            .children(
                self.state
                    .virtual_keyboard_open
                    .then(|| self.render_virtual_keyboard(p, cx)),
            )
            .child(
                // Stage drag-and-drop APK banner or latest transient action notice
                div()
                    .relative()
                    .max_w_full()
                    .min_w_0()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .rounded(ZydraRadii::pill())
                    .bg(p.surface_bg)
                    .border_1()
                    .border_color(if has_notice { p.coral_border } else { p.border })
                    .px(px(10.0))
                    .py(px(3.0))
                    .child(
                        div()
                            .w(px(5.0))
                            .h(px(5.0))
                            .flex_shrink_0()
                            .rounded(ZydraRadii::pill())
                            .bg(if has_notice {
                                p.coral
                            } else {
                                p.text_muted.opacity(0.6)
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(10.5))
                            .text_color(if has_notice {
                                p.text_primary
                            } else {
                                p.text_secondary
                            })
                            .overflow_hidden().whitespace_nowrap()
                            .child(banner_text),
                    ),
            )
    }

    /// Built-in Android 3-button virtual navigation bar (`◁ Back` · `○ Home` · `▢ Recents`)
    /// anchored neatly inside the bottom chin of the virtual phone bezel.
    fn render_android_nav_bar(
        &self,
        screen_w: f32,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(screen_w))
            .h(px(26.0))
            .px(px(10.0))
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .justify_around()
            .gap(px(8.0))
            .child(render_android_nav_btn(
                "vnav-back",
                "◁",
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    this.state.last_notice = Some("Back".to_string());
                    this.emit_action(
                        PlayerAction::SendInput {
                            id,
                            event: InputEvent::Back,
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(render_android_nav_btn(
                "vnav-home",
                "○",
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    this.state.last_notice = Some("Home".to_string());
                    this.emit_action(
                        PlayerAction::SendInput {
                            id,
                            event: InputEvent::Home,
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(render_android_nav_btn(
                "vnav-recents",
                "▢",
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    this.state.last_notice = Some("Recents".to_string());
                    this.emit_action(
                        PlayerAction::SendInput {
                            id,
                            event: InputEvent::Recents,
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
    }

    /// Sleek vertical Side Hardware Keys dock mounted beside the virtual phone bezel:
    /// Power (`⏻`), Volume Up (`+`), Volume Down (`−`), Rotate (`↻`), On-Screen Keyboard (`⌨`),
    /// and Screenshot (`◎`).
    fn render_hardware_key_rail(
        &self,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rail_bg = if p.is_dark() {
            p.surface_elevated
        } else {
            p.surface_bg
        };
        let kb_open = self.state.virtual_keyboard_open;

        div()
            .flex_shrink_0()
            .w(px(36.0))
            .py(px(6.0))
            .px(px(4.0))
            .rounded(px(14.0))
            .bg(rail_bg)
            .border_1()
            .border_color(p.border)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.0))
            .child(render_rail_key_button(
                "hw-key-power",
                "⏻",
                false,
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    this.state.last_notice = Some("Power key (KEYCODE_POWER)".to_string());
                    this.emit_action(
                        PlayerAction::SendInput {
                            id,
                            event: InputEvent::Key {
                                keycode: 26,
                                down: true,
                            },
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(render_rail_key_button(
                "hw-key-vol-up",
                "+",
                false,
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    let vol = this.state.adjust_volume(10);
                    this.state.last_notice = Some(format!("Volume {vol}%"));
                    this.emit_action(
                        PlayerAction::SendInput {
                            id,
                            event: InputEvent::Key {
                                keycode: 24,
                                down: true,
                            },
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(render_rail_key_button(
                "hw-key-vol-down",
                "−",
                false,
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    let vol = this.state.adjust_volume(-10);
                    this.state.last_notice = Some(format!("Volume {vol}%"));
                    this.emit_action(
                        PlayerAction::SendInput {
                            id,
                            event: InputEvent::Key {
                                keycode: 25,
                                down: true,
                            },
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(div().w(px(18.0)).h(px(1.0)).my(px(2.0)).bg(p.border))
            .child(render_rail_key_button(
                "hw-key-rotate",
                "↻",
                false,
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    let next_deg = (this.state.profile.sensors.orientation_deg + 90) % 360;
                    this.state.profile.sensors.orientation_deg = next_deg;
                    this.state.last_notice = Some(format!("Rotated {next_deg}°"));
                    this.emit_action(
                        PlayerAction::Rotate {
                            id,
                            degrees: next_deg,
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }),
            ))
            .child(render_rail_key_button(
                "hw-key-keyboard",
                "⌨",
                kb_open,
                p,
                cx.listener(|this, _, _window, cx| {
                    let opened = this.state.toggle_virtual_keyboard();
                    this.state.last_notice = Some(if opened {
                        "Virtual Keyboard ON".to_string()
                    } else {
                        "Virtual Keyboard OFF".to_string()
                    });
                    cx.notify();
                }),
            ))
            .child(render_rail_key_button(
                "hw-key-screenshot",
                "◎",
                false,
                p,
                cx.listener(|this, _, window, cx| {
                    let id = this.state.profile.id.clone();
                    let msg = player_copy(this.state.locale).notice_screenshot_captured;
                    this.state.last_notice = Some(msg.to_string());
                    this.emit_action(PlayerAction::CaptureScreenshot(id), window, cx);
                    cx.notify();
                }),
            ))
    }

    /// Compact collapsible On-Screen Virtual Keyboard mounted below the phone bezel when `⌨`
    /// is active so users can click numbers/letters directly into Android/Compose text fields.
    fn render_virtual_keyboard(
        &self,
        p: &ZydraPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let shift = self.state.virtual_shift_active;
        let row_nums = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
        let row_top = ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"];
        let row_mid = ["a", "s", "d", "f", "g", "h", "j", "k", "l", "@"];
        let row_bot = ["z", "x", "c", "v", "b", "n", "m", "."];

        let make_char_key =
            |ch: &'static str, uppercase: bool, cx: &mut Context<Self>| -> gpui::AnyElement {
                let text_to_send = if uppercase {
                    ch.to_ascii_uppercase()
                } else {
                    ch.to_string()
                };
                let label = text_to_send.clone();
                let id = format!("vkb-ch-{ch}");
                render_vkb_key(
                    id,
                    label,
                    false,
                    false,
                    p,
                    cx.listener(move |this, _, window, cx| {
                        let id = this.state.profile.id.clone();
                        let txt = text_to_send.clone();
                        if this.state.virtual_shift_active {
                            this.state.virtual_shift_active = false;
                        }
                        this.emit_action(
                            PlayerAction::SendInput {
                                id,
                                event: InputEvent::Text { text: txt },
                            },
                            window,
                            cx,
                        );
                        cx.notify();
                    }),
                )
            };

        div()
            .flex_shrink_0()
            .w(px(386.0))
            .max_w_full()
            .rounded(px(12.0))
            .bg(p.surface_bg)
            .border_1()
            .border_color(p.border)
            .p(px(6.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                // Row 1: Numbers 1-0 + Backspace
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(3.0))
                    .children(row_nums.into_iter().map(|c| make_char_key(c, false, cx)))
                    .child(render_vkb_key(
                        "vkb-backspace".to_string(),
                        "⌫".to_string(),
                        false,
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            let id = this.state.profile.id.clone();
                            this.emit_action(
                                PlayerAction::SendInput {
                                    id,
                                    event: InputEvent::Key {
                                        keycode: 67,
                                        down: true,
                                    },
                                },
                                window,
                                cx,
                            );
                        }),
                    )),
            )
            .child(
                // Row 2: QWERTY
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(3.0))
                    .children(row_top.into_iter().map(|c| make_char_key(c, shift, cx))),
            )
            .child(
                // Row 3: ASDFGHJKL@
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(3.0))
                    .children(row_mid.into_iter().map(|c| make_char_key(c, shift, cx))),
            )
            .child(
                // Row 4: Shift + ZXCVBNM. + Enter
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(3.0))
                    .child(render_vkb_key(
                        "vkb-shift".to_string(),
                        "⇧".to_string(),
                        shift,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.state.toggle_virtual_shift();
                            cx.notify();
                        }),
                    ))
                    .children(row_bot.into_iter().map(|c| make_char_key(c, shift, cx)))
                    .child(render_vkb_key(
                        "vkb-enter".to_string(),
                        "↵".to_string(),
                        false,
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            let id = this.state.profile.id.clone();
                            this.emit_action(
                                PlayerAction::SendInput {
                                    id,
                                    event: InputEvent::Key {
                                        keycode: 66,
                                        down: true,
                                    },
                                },
                                window,
                                cx,
                            );
                        }),
                    )),
            )
            .child(
                // Row 5: Left · Space · Right · Hide
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap(px(4.0))
                    .child(render_vkb_key(
                        "vkb-left".to_string(),
                        "←".to_string(),
                        false,
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            let id = this.state.profile.id.clone();
                            this.emit_action(
                                PlayerAction::SendInput {
                                    id,
                                    event: InputEvent::Key {
                                        keycode: 21,
                                        down: true,
                                    },
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(render_vkb_key(
                        "vkb-space".to_string(),
                        "Space".to_string(),
                        false,
                        true,
                        p,
                        cx.listener(|this, _, window, cx| {
                            let id = this.state.profile.id.clone();
                            this.emit_action(
                                PlayerAction::SendInput {
                                    id,
                                    event: InputEvent::Text {
                                        text: " ".to_string(),
                                    },
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(render_vkb_key(
                        "vkb-right".to_string(),
                        "→".to_string(),
                        false,
                        false,
                        p,
                        cx.listener(|this, _, window, cx| {
                            let id = this.state.profile.id.clone();
                            this.emit_action(
                                PlayerAction::SendInput {
                                    id,
                                    event: InputEvent::Key {
                                        keycode: 22,
                                        down: true,
                                    },
                                },
                                window,
                                cx,
                            );
                        }),
                    ))
                    .child(render_vkb_key(
                        "vkb-hide".to_string(),
                        "✕".to_string(),
                        false,
                        false,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.state.virtual_keyboard_open = false;
                            cx.notify();
                        }),
                    )),
            )
    }
}

/// Tactile Android 3-button virtual navigation button (`◁ Back`, `○ Home`, `▢ Recents`).
fn render_android_nav_btn(
    id: &'static str,
    glyph: &'static str,
    p: &ZydraPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    let fg_hover = p.text_primary;

    div()
        .id(id)
        .flex_1()
        .h(px(24.0))
        .rounded(ZydraRadii::pill())
        .flex()
        .items_center()
        .justify_center()
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(12.5))
        .text_color(p.text_secondary)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(fg_hover))
        .active(move |s| s.bg(active_bg))
        .on_click(on_click)
        .child(glyph)
}

/// Compact vertical hardware button for the Side Hardware Key Rail beside the device bezel.
fn render_rail_key_button(
    id: &'static str,
    glyph: &'static str,
    active: bool,
    p: &ZydraPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = if active {
        p.coral_soft
    } else {
        p.surface_hover
    };
    let active_bg = p.surface_active;
    let text_hover = p.text_primary;

    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(if active {
            p.coral_soft
        } else {
            ZydraColors::transparent()
        })
        .border_1()
        .border_color(if active {
            p.coral_border
        } else {
            ZydraColors::transparent()
        })
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(13.0))
        .text_color(if active { p.coral } else { p.text_secondary })
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(text_hover))
        .active(move |s| s.bg(active_bg))
        .on_click(on_click)
        .child(glyph)
}

/// Tactile keycap button inside the collapsible On-Screen Virtual Keyboard.
fn render_vkb_key(
    id: String,
    label: String,
    active: bool,
    wide: bool,
    p: &ZydraPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    let mut key = div()
        .id(gpui::SharedString::from(id))
        .h(px(26.0))
        .rounded(px(6.0))
        .bg(if active {
            p.coral_soft
        } else {
            p.surface_elevated
        })
        .border_1()
        .border_color(if active { p.coral_border } else { p.border })
        .flex()
        .items_center()
        .justify_center()
        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
        .text_size(px(11.0))
        .text_color(if active { p.coral } else { p.text_primary })
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .active(move |s| s.bg(active_bg))
        .on_click(on_click)
        .child(label);
    if wide {
        key = key.flex_1().min_w(px(140.0));
    } else {
        key = key.flex_1().min_w(px(26.0));
    }
    key.into_any_element()
}

/// Compact toggle pill with embedded macOS keycap (`Console ⌘J`, `Inspector ⌘I`).
fn render_pane_toggle_pill(
    id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    active: bool,
    p: &ZydraPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    let border_hover = if active {
        p.coral_border
    } else {
        p.border_strong
    };
    let text_primary = p.text_primary;

    div()
        .id(id)
        .h(px(24.0))
        .px(px(7.0))
        .flex_shrink_0()
        .whitespace_nowrap()
        .rounded(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .bg(if active {
            p.surface_active
        } else {
            ZydraColors::transparent()
        })
        .border_1()
        .border_color(if active {
            p.coral_border
        } else {
            p.border
        })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(11.5))
        .line_height(px(15.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(hover_bg)
                .border_color(border_hover)
                .text_color(text_primary)
        })
        .active(move |s| s.bg(active_bg))
        .on_click(on_click)
        .child(
            div()
                .w(px(5.0))
                .h(px(5.0))
                .rounded(ZydraRadii::pill())
                .bg(if active { p.coral } else { p.text_muted.opacity(0.4) }),
        )
        .child(label)
        .child(desktop_keycap(shortcut, p))
}

impl Focusable for FocusPlayerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FocusPlayerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_double_buffered_frame(window, cx);
        let p = self.state.theme.palette();
        let show_console = self.state.terminal_expanded;
        let show_inspector = self.state.inspector_open;

        let mut stage_col = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_center_stage(&p, window, cx));

        if show_console {
            stage_col = stage_col.child(render_developer_terminal(
                &self.state,
                &self.adb_focus_handle,
                &p,
                window,
                cx,
            ));
        }

        let mut body = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(stage_col);

        if show_inspector {
            body = body.child(render_widgets_drawer(&self.state, &p, cx));
        }

        div()
            .id("zydra-focus-player-root")
            .track_focus(&self.focus_handle)
            .w_full()
            .h_full()
            .min_w_0()
            .min_h_0()
            .bg(p.canvas_bg)
            .text_color(p.text_primary)
            .font(ZydraFonts::ui_font(FontWeight::NORMAL))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_control_strip(&p, cx))
            .child(body)
    }
}
