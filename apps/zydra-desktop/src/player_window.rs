//! Independent Pop-Out macOS GPUI window hosting a dedicated `FocusPlayerView`
//! with custom transparent titlebar and synchronized Light/Dark theme.

use crate::bridge::{BridgeCommand, BridgeEvent, ControllerBridge, ToastKind};
use crate::toast::{TOAST_AUTO_DISMISS_DURATION, ToastMessage, render_toast_banner};
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, Styled, TitlebarOptions, Window,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowOptions, div, point, px,
    size,
};
use std::sync::Arc;
use tracing::warn;
use zydra_theme::{
    Locale, ResolvedTheme, ThemePreference, ZydraFonts, desktop_badge, zydra_logo_badge,
};
use zydra_types::{InstanceId, InstanceProfile};
use zydra_ui_player::{FocusPlayerView, PlayerAction};

/// Open a standalone native macOS GPUI window dedicated to a single running Android instance.
pub fn open_pop_out_player_window(
    profile: InstanceProfile,
    theme_pref: ThemePreference,
    locale: Locale,
    bridge: Arc<ControllerBridge>,
    cx: &mut App,
) {
    let bounds = WindowBounds::centered(size(px(1180.0), px(820.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(900.0), px(620.0))),
        titlebar: Some(TitlebarOptions {
            title: None,
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.0), px(12.0))),
        }),
        window_background: WindowBackgroundAppearance::Opaque,
        focus: true,
        show: true,
        ..Default::default()
    };

    if let Err(err) = cx.open_window(options, |window, cx| {
        let popout =
            cx.new(|cx| PopOutPlayerWindow::new(profile, theme_pref, locale, bridge, window, cx));
        cx.new(|cx| gpui_component::Root::new(popout, window, cx))
    }) {
        warn!(error = %err, "Failed to open pop-out FocusPlayerView window");
    }
}

/// Root view hosted inside an independent popped-out GPUI window.
pub struct PopOutPlayerWindow {
    instance_id: InstanceId,
    instance_name: String,
    window_token: u64,
    theme_pref: ThemePreference,
    resolved_theme: ResolvedTheme,
    locale: Locale,
    bridge: Arc<ControllerBridge>,
    player_view: Entity<FocusPlayerView>,
    focus_handle: FocusHandle,
    toast: Option<ToastMessage>,
    toast_counter: u64,
    logcat_cleared_after_ms: Option<i64>,
    http_cleared_after_ms: Option<i64>,
}

impl PopOutPlayerWindow {
    pub fn new(
        profile: InstanceProfile,
        theme_pref: ThemePreference,
        locale: Locale,
        bridge: Arc<ControllerBridge>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let instance_id = profile.id.clone();
        let instance_name = profile.name.clone();
        let window_token = bridge.alloc_window_token();
        let resolved_theme = theme_pref.resolve(window.appearance());
        bridge.set_focused_player(window_token, Some(instance_id.clone()));

        let self_weak = cx.weak_entity();
        let bridge_for_actions = Arc::clone(&bridge);
        let player_view = cx.new(|cx| {
            let mut view = FocusPlayerView::new(profile, cx);
            view.set_theme(resolved_theme, cx);
            view.set_locale(locale, cx);
            view.set_show_back_button(true, cx);
            view.on_action(move |action, window, cx| {
                let self_weak = self_weak.clone();
                let bridge_for_actions = Arc::clone(&bridge_for_actions);
                window.defer(cx, move |window, cx| match action {
                    PlayerAction::BackToFleet => {
                        window.remove_window();
                    }
                    PlayerAction::PopOutWindow(_) => {
                        let _ = self_weak.update(cx, |this, cx| {
                            this.show_toast(
                                ToastKind::Info,
                                "Already in a pop-out window".to_string(),
                                None,
                                cx,
                            );
                        });
                    }
                    PlayerAction::ClearLogcat(_) => {
                        let _ = self_weak.update(cx, |this, cx| {
                            let max_ts = this
                                .player_view
                                .read(cx)
                                .state()
                                .logcat
                                .iter()
                                .map(|e| e.timestamp_ms)
                                .max()
                                .unwrap_or_else(current_epoch_ms);
                            this.logcat_cleared_after_ms = Some(max_ts);
                        });
                    }
                    PlayerAction::ClearHttpTraffic(_) => {
                        let _ = self_weak.update(cx, |this, cx| {
                            let max_ts = this
                                .player_view
                                .read(cx)
                                .state()
                                .http_traffic
                                .iter()
                                .map(|e| e.timestamp_ms)
                                .max()
                                .unwrap_or_else(current_epoch_ms);
                            this.http_cleared_after_ms = Some(max_ts);
                        });
                    }
                    other => {
                        bridge_for_actions.dispatch_player_action(other);
                    }
                });
            })
        });

        cx.observe_window_appearance(window, |this, window, cx| {
            let next = this.theme_pref.resolve(window.appearance());
            if next != this.resolved_theme {
                this.resolved_theme = next;
                this.player_view.update(cx, |v, cx| v.set_theme(next, cx));
                cx.notify();
            }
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

        bridge.dispatch(BridgeCommand::RefreshPlayerState(instance_id.clone()));
        bridge.dispatch(BridgeCommand::RefreshLogs(instance_id.clone()));
        bridge.dispatch(BridgeCommand::RefreshHttp(instance_id.clone()));

        Self {
            instance_id,
            instance_name,
            window_token,
            theme_pref,
            resolved_theme,
            locale,
            bridge,
            player_view,
            focus_handle: cx.focus_handle(),
            toast: None,
            toast_counter: 0,
            logcat_cleared_after_ms: None,
            http_cleared_after_ms: None,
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

    fn handle_bridge_event(&mut self, event: BridgeEvent, cx: &mut Context<Self>) {
        match event {
            BridgeEvent::FleetSnapshot {
                profiles, metrics, ..
            } => {
                if let Some(profile) = profiles.into_iter().find(|p| p.id == self.instance_id) {
                    self.instance_name = profile.name.clone();
                    self.player_view
                        .update(cx, |v, cx| v.update_profile(profile, cx));
                }
                if let Some((_, m)) = metrics.into_iter().find(|(id, _)| id == &self.instance_id) {
                    self.player_view.update(cx, |v, cx| v.update_metrics(m, cx));
                }
            }
            BridgeEvent::InstanceUpdated { profile, metrics } if profile.id == self.instance_id => {
                self.instance_name = profile.name.clone();
                self.player_view.update(cx, |v, cx| {
                    v.update_profile(profile, cx);
                    if let Some(m) = metrics {
                        v.update_metrics(m, cx);
                    }
                });
            }
            BridgeEvent::FrameCaptured { id, png_bytes } if id == self.instance_id => {
                self.player_view
                    .update(cx, |v, cx| v.update_frame_png(png_bytes, cx));
            }
            BridgeEvent::SnapshotsUpdated { id, snapshots } if id == self.instance_id => {
                self.player_view
                    .update(cx, |v, cx| v.set_snapshots(snapshots, cx));
            }
            BridgeEvent::UiTreeUpdated { id, tree } if id == self.instance_id => {
                self.player_view
                    .update(cx, |v, cx| v.set_ui_tree(Some(tree), cx));
            }
            BridgeEvent::HooksUpdated { id, hooks } if id == self.instance_id => {
                self.player_view.update(cx, |v, cx| v.set_hooks(hooks, cx));
            }
            BridgeEvent::LogcatUpdated { id, entries } if id == self.instance_id => {
                let watermark = self.logcat_cleared_after_ms;
                self.player_view.update(cx, |v, cx| {
                    v.state_mut().logcat.clear();
                    for entry in entries {
                        if watermark.is_none_or(|w| entry.timestamp_ms > w) {
                            v.push_log(entry, cx);
                        }
                    }
                    cx.notify();
                });
            }
            BridgeEvent::HttpTrafficUpdated { id, entries } if id == self.instance_id => {
                let watermark = self.http_cleared_after_ms;
                self.player_view.update(cx, |v, cx| {
                    v.state_mut().http_traffic.clear();
                    for entry in entries {
                        if watermark.is_none_or(|w| entry.timestamp_ms > w) {
                            v.push_http_traffic(entry, cx);
                        }
                    }
                    cx.notify();
                });
            }
            BridgeEvent::AdbShellOutput { id, output } if id == self.instance_id => {
                self.player_view
                    .update(cx, |v, cx| v.push_adb_output(output, cx));
            }
            BridgeEvent::RecordingStateChanged { id, recording } if id == self.instance_id => {
                self.player_view.update(cx, |v, cx| {
                    v.state_mut().recording = recording;
                    cx.notify();
                });
            }
            BridgeEvent::Toast {
                kind,
                title,
                detail,
            } => {
                self.show_toast(kind, title, detail, cx);
            }
            _ => {}
        }
    }
}

impl Drop for PopOutPlayerWindow {
    fn drop(&mut self) {
        self.bridge.set_focused_player(self.window_token, None);
    }
}

impl Focusable for PopOutPlayerWindow {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PopOutPlayerWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.resolved_theme.palette();
        let t = self.locale.strings();

        let titlebar = div()
            .h(px(36.0))
            .flex_shrink_0()
            .w_full()
            .pl(px(78.0))
            .pr(px(14.0))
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
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .min_w_0()
                    .gap(px(8.0))
                    .child(zydra_logo_badge(px(18.0)))
                    .child(
                        div()
                            .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                            .text_size(px(12.5))
                            .text_color(p.text_primary)
                            .overflow_hidden().whitespace_nowrap()
                            .child(format!("Zydra · {}", self.instance_name)),
                    )
                    .child(desktop_badge(t.btn_pop_out, &p)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(px(10.5))
                    .text_color(p.text_muted)
                    .child(self.instance_id.as_str().to_string()),
            );

        let mut root = div()
            .relative()
            .size_full()
            .bg(p.canvas_bg)
            .track_focus(&self.focus_handle)
            .flex()
            .flex_col()
            .child(titlebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.player_view.clone()),
            );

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

fn current_epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
