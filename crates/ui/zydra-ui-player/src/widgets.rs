//! Right Collapsible Inspector (`308px`) for [`crate::FocusPlayerView`].
//!
//! Sits flush on the right edge (`p.sidebar_bg`, `1px` left border `p.border`) with crisp
//! `165ms` `desktop_panel_animation()`, housing:
//! - Top VYRA-inspired Device Telemetry Card (`radial_ring_gauge_canvas` + live `wave_sparkline_canvas`
//!   + ADB/JDWP port chips)
//! - Compact 2×3 Segmented Inspector Tabs (`Network`, `GPS`, `Identity`, `Snapshots`, `UI Tree`, `Hooks`)
//! - All 6 live developer instrumentation panels styled in both Warm-Alabaster Light & Warm-Obsidian Dark.

use crate::i18n::{PlayerCopy, player_copy};
use crate::state::{
    DeviceIdentityPreset, PlayerAction, PlayerState, PlayerWidgetTab, flatten_ui_tree,
};
use crate::view::FocusPlayerView;
use gpui::{
    AnimationExt, AnyElement, Context, Div, FontWeight, InteractiveElement, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
};
use zydra_theme::{
    Strings, ZydraFonts, ZydraPalette, ZydraRadii, desktop_badge, desktop_coral_badge,
    desktop_danger_button, desktop_outlined_button, desktop_panel_animation,
    desktop_primary_button, desktop_section_label, desktop_segmented_item, desktop_toolbar_button,
    radial_ring_gauge_canvas, spectrum_progress_bar_themed, wave_sparkline_canvas,
};
use zydra_types::{GpsPoint, HookKind, ProxyKind};

/// Fixed width of the flush Right Collapsible Inspector panel.
pub const INSPECTOR_WIDTH_PX: f32 = 308.0;

/// Render the full right-hand collapsible Inspector panel (`308px`).
pub fn render_widgets_drawer(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let tab = state.active_widget_tab;
    let epoch = state.widget_tab_epoch;
    let panel_epoch = state.inspector_epoch;
    let t = state.strings();

    let body: AnyElement = match tab {
        PlayerWidgetTab::Network => render_network_tab(state, p, cx).into_any_element(),
        PlayerWidgetTab::GpsAndSensors => render_gps_sensors_tab(state, p, cx).into_any_element(),
        PlayerWidgetTab::Identity => render_identity_tab(state, p, cx).into_any_element(),
        PlayerWidgetTab::Snapshots => render_snapshots_tab(state, p, cx).into_any_element(),
        PlayerWidgetTab::UiTree => render_ui_tree_tab(state, p, cx).into_any_element(),
        PlayerWidgetTab::Hooks => render_hooks_tab(state, p, cx).into_any_element(),
    };

    div()
        .w(px(INSPECTOR_WIDTH_PX))
        .h_full()
        .flex_shrink_0()
        .bg(p.sidebar_bg)
        .border_l_1()
        .border_color(p.border)
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(render_telemetry_header(state, p))
        .child(render_segmented_tabs(tab, t, p, cx))
        .child(
            div()
                .id("player-widgets-scroll")
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_y_scroll()
                .p(px(12.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .child(body)
                        .with_animation(
                            SharedString::from(format!("widget-body-{tab:?}-{epoch}")),
                            desktop_panel_animation(),
                            |el, d| el.opacity(0.3 + 0.7 * d).mt(px((1.0 - d) * 4.0)),
                        ),
                ),
        )
        .with_animation(
            SharedString::from(format!("inspector-panel-{panel_epoch}")),
            desktop_panel_animation(),
            |el, d| el.opacity(0.25 + 0.75 * d),
        )
}

/// Top VYRA-inspired compact Device Telemetry Card (~78px tall).
fn render_telemetry_header(state: &PlayerState, p: &ZydraPalette) -> impl IntoElement {
    let profile = &state.profile;
    let metrics = state.metrics;
    let ram_cap = profile.limits.max_ram_mb.max(1);
    let ram_ratio = state.ram_usage_ratio();
    let ram_pct = (ram_ratio * 100.0).round() as u32;
    let samples = state.sparkline_samples();
    let adb_chip = format!("ADB :{}", profile.adb_port.unwrap_or(5555));
    let jdwp_chip = format!("JDWP :{}", profile.jdwp_port.unwrap_or(8700));

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .px(px(10.0))
        .pt(px(10.0))
        .pb(px(8.0))
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w_full()
                .min_w_0()
                .min_h(px(78.0))
                .overflow_hidden()
                .bg(p.surface_bg)
                .rounded(px(10.0))
                .border_1()
                .border_color(p.border)
                .px(px(10.0))
                .py(px(8.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    // Precision Radial Ring Gauge with centered RAM % readout
                    div()
                        .relative()
                        .w(px(54.0))
                        .h(px(54.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(radial_ring_gauge_canvas(
                            ram_ratio,
                            p.coral,
                            p.border,
                            px(54.0),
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
                                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                        .text_size(px(10.5))
                                        .line_height(px(12.0))
                                        .text_color(p.text_primary)
                                        .child(format!("{ram_pct}%")),
                                )
                                .child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(8.5))
                                        .line_height(px(10.0))
                                        .text_color(p.text_muted)
                                        .child("RAM"),
                                ),
                        ),
                )
                .child(
                    // Right column: RSS / cap + smooth wave sparkline + ADB/JDWP chips
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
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
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                        .text_size(px(11.5))
                                        .line_height(px(14.0))
                                        .text_color(p.text_primary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(format!("{:.0} / {} MB", metrics.rss_mb, ram_cap)),
                                )
                                .child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.0))
                                        .line_height(px(13.0))
                                        .text_color(p.text_muted)
                                        .flex_shrink_0()
                                        .child(format!("{:.0}% CPU", metrics.cpu_pct)),
                                ),
                        )
                        .child(wave_sparkline_canvas(samples, p.coral, px(24.0)))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .flex_wrap()
                                .gap(px(4.0))
                                .child(desktop_badge(adb_chip, p).flex_shrink_0())
                                .child(desktop_badge(jdwp_chip, p).flex_shrink_0())
                                .children(
                                    profile
                                        .privileged_mode
                                        .then(|| desktop_coral_badge("su", p).flex_shrink_0()),
                                ),
                        ),
                ),
        )
}

/// Compact 2×3 segmented tab grid inside the Inspector header.
fn render_segmented_tabs(
    active_tab: PlayerWidgetTab,
    t: &'static Strings,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let row_a = [
        PlayerWidgetTab::Network,
        PlayerWidgetTab::GpsAndSensors,
        PlayerWidgetTab::Identity,
    ];
    let row_b = [
        PlayerWidgetTab::Snapshots,
        PlayerWidgetTab::UiTree,
        PlayerWidgetTab::Hooks,
    ];

    let build_row = |tabs: [PlayerWidgetTab; 3], cx: &mut Context<FocusPlayerView>| {
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_row()
            .gap(px(2.0))
            .children(tabs.into_iter().map(|tab| {
                desktop_segmented_item(
                    SharedString::from(format!("widget-tab-{tab:?}")),
                    tab.localized_label(t),
                    active_tab == tab,
                    p,
                )
                .flex_1()
                .min_w_0()
                .px(px(4.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.state_mut().select_widget_tab(tab);
                    cx.notify();
                }))
            }))
    };

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .px(px(10.0))
        .py(px(8.0))
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .bg(p.surface_bg)
                .rounded(px(7.0))
                .border_1()
                .border_color(p.border)
                .p(px(2.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(build_row(row_a, cx))
                .child(build_row(row_b, cx)),
        )
}

fn render_network_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let pc = player_copy(state.locale);
    let net = &state.profile.network;
    let endpoint = match (&net.proxy_host, net.proxy_port) {
        (Some(h), Some(port)) => format!("{h}:{port}"),
        _ => pc.net_endpoint_direct.to_string(),
    };
    let latency_frac = (net.latency_ms as f32 / 1000.0).clamp(0.0, 1.0);

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(inspector_section_header(pc.net_title, pc.net_subtitle, p))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(desktop_section_label(pc.net_sec_protocol, p).w_full().min_w_0().overflow_hidden().whitespace_nowrap())
                .child(segmented_track(p).children(
                    [
                        (ProxyKind::None, pc.net_proxy_direct),
                        (ProxyKind::Http, "HTTP"),
                        (ProxyKind::Https, "HTTPS"),
                        (ProxyKind::Socks5, "SOCKS5"),
                    ]
                    .into_iter()
                    .map(|(kind, label)| {
                        desktop_segmented_item(
                            SharedString::from(format!("net-proxy-{kind:?}")),
                            label,
                            net.proxy_kind == kind,
                            p,
                        )
                        .flex_1()
                        .min_w_0()
                        .px(px(4.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let profile = this.state_mut().set_proxy_kind(kind);
                            let id = this.state().profile.id.clone();
                            this.emit_action(
                                PlayerAction::UpdateNetwork { id, profile },
                                window,
                                cx,
                            );
                            cx.notify();
                        }))
                    }),
                ))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(p.input_bg)
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(p.border)
                        .px(px(9.0))
                        .py(px(6.0))
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.5))
                        .text_color(p.text_primary)
                        .overflow_hidden().whitespace_nowrap()
                        .child(endpoint),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .gap(px(6.0))
                        .child(
                            desktop_outlined_button("net-preset-8080", "127.0.0.1:8080", p)
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let profile =
                                        this.state_mut().set_proxy_endpoint("127.0.0.1", 8080);
                                    let id = this.state().profile.id.clone();
                                    this.emit_action(
                                        PlayerAction::UpdateNetwork { id, profile },
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            desktop_outlined_button("net-preset-9090", "127.0.0.1:9090", p)
                                .flex_1()
                                .min_w_0()
                                .px(px(6.0))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let profile =
                                        this.state_mut().set_proxy_endpoint("127.0.0.1", 9090);
                                    let id = this.state().profile.id.clone();
                                    this.emit_action(
                                        PlayerAction::UpdateNetwork { id, profile },
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    desktop_section_label(pc.net_sec_inspection, p)
                        .w_full()
                        .min_w_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(toggle_row(
                    "net-toggle-mitm",
                    pc.net_mitm_title,
                    pc.net_mitm_desc,
                    net.mitm_enabled,
                    pc,
                    p,
                    cx.listener(|this, _, window, cx| {
                        let profile = this.state_mut().toggle_mitm();
                        let id = this.state().profile.id.clone();
                        this.emit_action(PlayerAction::UpdateNetwork { id, profile }, window, cx);
                        cx.notify();
                    }),
                ))
                .child(toggle_row(
                    "net-toggle-pinning",
                    pc.net_pinning_title,
                    pc.net_pinning_desc,
                    net.ssl_pinning_bypass,
                    pc,
                    p,
                    cx.listener(|this, _, window, cx| {
                        let profile = this.state_mut().toggle_ssl_pinning_bypass();
                        let id = this.state().profile.id.clone();
                        this.emit_action(PlayerAction::UpdateNetwork { id, profile }, window, cx);
                        cx.notify();
                    }),
                ))
                .child(toggle_row(
                    "net-toggle-offline",
                    pc.net_offline_title,
                    pc.net_offline_desc,
                    net.offline,
                    pc,
                    p,
                    cx.listener(|this, _, window, cx| {
                        let profile = this.state_mut().toggle_offline();
                        let id = this.state().profile.id.clone();
                        this.emit_action(PlayerAction::UpdateNetwork { id, profile }, window, cx);
                        cx.notify();
                    }),
                )),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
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
                            desktop_section_label(pc.net_sec_latency, p)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden().whitespace_nowrap(),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                .text_size(px(11.0))
                                .text_color(if net.latency_ms > 0 {
                                    p.coral
                                } else {
                                    p.text_secondary
                                })
                                .child(format!("{} ms", net.latency_ms)),
                        ),
                )
                .child(spectrum_progress_bar_themed(
                    "net-latency-bar",
                    latency_frac,
                    px(3.0),
                    p,
                ))
                .child(segmented_track(p).children(
                    [0_u32, 40, 120, 350, 800].into_iter().map(|ms| {
                        desktop_segmented_item(
                            SharedString::from(format!("net-lat-{ms}")),
                            format!("{ms}ms"),
                            net.latency_ms == ms,
                            p,
                        )
                        .flex_1()
                        .min_w_0()
                        .px(px(2.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let profile = this.state_mut().set_latency_ms(ms);
                            let id = this.state().profile.id.clone();
                            this.emit_action(
                                PlayerAction::UpdateNetwork { id, profile },
                                window,
                                cx,
                            );
                            cx.notify();
                        }))
                    }),
                )),
        )
}

fn render_gps_sensors_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let pc = player_copy(state.locale);
    let gps = state.profile.gps;
    let sensors = state.profile.sensors;
    let replay = &state.gpx_replay;

    let presets: &[(&str, f64, f64)] = &[
        ("San Francisco", 37.7749, -122.4194),
        ("Tokyo", 35.6762, 139.6503),
        ("London", 51.5072, -0.1276),
        ("Ho Chi Minh", 10.7769, 106.7009),
    ];

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(inspector_section_header(pc.gps_title, pc.gps_subtitle, p))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(desktop_section_label(pc.gps_sec_coords, p).w_full().min_w_0().overflow_hidden().whitespace_nowrap())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(p.input_bg)
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(p.border)
                        .px(px(9.0))
                        .py(px(7.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(11.5))
                        .text_color(p.text_primary)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden().whitespace_nowrap()
                                .child(format!("{:.5}, {:.5}", gps.latitude, gps.longitude)),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(10.5))
                                .text_color(p.text_muted)
                                .child(format!("{:.0}m", gps.altitude_m)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(5.0))
                        .children(presets.iter().enumerate().map(|(i, &(city, lat, lon))| {
                            desktop_outlined_button(
                                SharedString::from(format!("gps-city-{i}")),
                                city,
                                p,
                            )
                            .max_w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let base_gps = this.state().profile.gps;
                                let point = this.state_mut().set_gps(GpsPoint {
                                    latitude: lat,
                                    longitude: lon,
                                    ..base_gps
                                });
                                let id = this.state().profile.id.clone();
                                this.emit_action(
                                    PlayerAction::UpdateGps { id, gps: point },
                                    window,
                                    cx,
                                );
                                cx.notify();
                            }))
                        })),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(desktop_section_label(pc.gps_sec_gpx, p).w_full().min_w_0().overflow_hidden().whitespace_nowrap())
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(p.surface_bg)
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.border)
                        .p(px(9.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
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
                                    div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(
                                        replay
                                            .route_name
                                            .clone()
                                            .unwrap_or_else(|| pc.gps_no_route.into()),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(p.text_muted)
                                        .child(format!(
                                            "{}/{} · {:.0}x",
                                            replay.current_index,
                                            replay.waypoints.len(),
                                            replay.speed_multiplier
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    desktop_outlined_button("gpx-load-demo", pc.gps_btn_load, p)
                                        .flex_shrink_0()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.state_mut().gpx_replay.load_demo_route();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    desktop_primary_button(
                                        "gpx-play-toggle",
                                        if replay.playing {
                                            pc.gps_btn_pause
                                        } else {
                                            pc.gps_btn_play
                                        },
                                        p,
                                    )
                                    .flex_shrink_0()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.state().gpx_replay.waypoints.is_empty() {
                                            this.state_mut().gpx_replay.load_demo_route();
                                        }
                                        this.state_mut().gpx_replay.playing =
                                            !this.state().gpx_replay.playing;
                                        if let Some(gps) = this.state_mut().step_gpx_replay() {
                                            let id = this.state().profile.id.clone();
                                            this.emit_action(
                                                PlayerAction::UpdateGps { id, gps },
                                                window,
                                                cx,
                                            );
                                        }
                                        cx.notify();
                                    })),
                                )
                                .child(
                                    desktop_toolbar_button("gpx-step", pc.gps_btn_step, false, p)
                                        .flex_shrink_0()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if this.state().gpx_replay.waypoints.is_empty() {
                                                this.state_mut().gpx_replay.load_demo_route();
                                            }
                                            if let Some(gps) = this.state_mut().step_gpx_replay() {
                                                let id = this.state().profile.id.clone();
                                                this.emit_action(
                                                    PlayerAction::UpdateGps { id, gps },
                                                    window,
                                                    cx,
                                                );
                                            }
                                            cx.notify();
                                        })),
                                ),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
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
                            desktop_section_label(pc.gps_sec_battery, p)
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden().whitespace_nowrap(),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                .text_size(px(11.0))
                                .text_color(p.text_primary)
                                .child(format!(
                                    "{}% · {}°",
                                    sensors.battery_level, sensors.orientation_deg
                                )),
                        ),
                )
                .child(spectrum_progress_bar_themed(
                    "sensor-batt-bar",
                    sensors.battery_level as f32 / 100.0,
                    px(3.0),
                    p,
                ))
                .child(segmented_track(p).children(
                    [15_u8, 50, 85, 100].into_iter().map(|lvl| {
                        desktop_segmented_item(
                            SharedString::from(format!("batt-{lvl}")),
                            format!("{lvl}%"),
                            sensors.battery_level == lvl,
                            p,
                        )
                        .flex_1()
                        .min_w_0()
                        .px(px(4.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let s = this.state_mut().set_battery_level(lvl);
                            let id = this.state().profile.id.clone();
                            this.emit_action(
                                PlayerAction::UpdateSensors { id, sensors: s },
                                window,
                                cx,
                            );
                            cx.notify();
                        }))
                    }),
                ))
                .child(toggle_row(
                    "sensor-charging",
                    pc.gps_charging_title,
                    pc.gps_charging_desc,
                    sensors.battery_charging,
                    pc,
                    p,
                    cx.listener(|this, _, window, cx| {
                        let s = this.state_mut().toggle_battery_charging();
                        let id = this.state().profile.id.clone();
                        this.emit_action(
                            PlayerAction::UpdateSensors { id, sensors: s },
                            window,
                            cx,
                        );
                        cx.notify();
                    }),
                ))
                .child(segmented_track(p).children(
                    [0_u16, 90, 180, 270].into_iter().map(|deg| {
                        desktop_segmented_item(
                            SharedString::from(format!("orient-{deg}")),
                            format!("{deg}°"),
                            sensors.orientation_deg == deg,
                            p,
                        )
                        .flex_1()
                        .min_w_0()
                        .px(px(4.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let s = this.state_mut().set_orientation_deg(deg);
                            let id = this.state().profile.id.clone();
                            this.emit_action(
                                PlayerAction::UpdateSensors {
                                    id: id.clone(),
                                    sensors: s,
                                },
                                window,
                                cx,
                            );
                            this.emit_action(PlayerAction::Rotate { id, degrees: deg }, window, cx);
                            cx.notify();
                        }))
                    }),
                )),
        )
}

fn render_identity_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let pc = player_copy(state.locale);
    let id = &state.profile.identity;

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(inspector_section_header(pc.id_title, pc.id_subtitle, p))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    desktop_section_label(pc.id_sec_presets, p)
                        .w_full()
                        .min_w_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(5.0))
                        .children(DeviceIdentityPreset::ALL.into_iter().map(|preset| {
                            let is_active = match preset {
                                DeviceIdentityPreset::Pixel8 => id.model == "Pixel 8",
                                DeviceIdentityPreset::GalaxyS24Ultra => id.model == "SM-S928B",
                                DeviceIdentityPreset::OnePlus12 => id.model == "CPH2581",
                                DeviceIdentityPreset::PixelTablet => id.model == "Pixel Tablet",
                            };
                            let mut btn = desktop_outlined_button(
                                SharedString::from(format!("id-preset-{preset:?}")),
                                preset.label(),
                                p,
                            )
                            .max_w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap();
                            if is_active {
                                btn = btn.border_color(p.coral_border).text_color(p.coral);
                            }
                            btn.on_click(cx.listener(move |this, _, window, cx| {
                                let identity = this.state_mut().apply_identity_preset(preset);
                                let id = this.state().profile.id.clone();
                                this.emit_action(
                                    PlayerAction::UpdateIdentity { id, identity },
                                    window,
                                    cx,
                                );
                                cx.notify();
                            }))
                        })),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .overflow_hidden()
                .bg(p.surface_bg)
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(7.0))
                .child(kv_mono_row("Build.MODEL", &id.model, p))
                .child(kv_mono_row("MANUFACTURER", &id.manufacturer, p))
                .child(kv_mono_row("ANDROID_ID", &id.android_id, p))
                .child(kv_mono_row("ro.serialno", &id.serial, p))
                .child(kv_mono_row(
                    pc.id_locale_tz,
                    &format!("{} · {}", id.locale, id.timezone),
                    p,
                ))
                .child(kv_mono_row(
                    pc.id_display,
                    &format!(
                        "{}×{} @ {}dpi",
                        id.screen_width, id.screen_height, id.density_dpi
                    ),
                    p,
                )),
        )
        .child(
            desktop_primary_button("id-randomize", pc.id_btn_randomize, p)
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .on_click(cx.listener(|this, _, window, cx| {
                    let identity = this.state_mut().randomize_android_id();
                    let id = this.state().profile.id.clone();
                    this.emit_action(PlayerAction::UpdateIdentity { id, identity }, window, cx);
                    cx.notify();
                })),
        )
}

fn render_snapshots_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let t = state.strings();
    let pc = player_copy(state.locale);
    let snapshots = &state.snapshots;
    let next_name = format!("snap-{}", snapshots.len() + 1);

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(inspector_section_header(pc.snap_title, pc.snap_subtitle, p)),
                )
                .child(desktop_coral_badge("CoW <50ms", p).flex_shrink_0()),
        )
        .child(
            desktop_primary_button("snap-create", pc.snap_btn_create, p)
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .on_click(cx.listener(move |this, _, window, cx| {
                    let id = this.state().profile.id.clone();
                    this.emit_action(
                        PlayerAction::CreateSnapshot {
                            id,
                            name: next_name.clone(),
                        },
                        window,
                        cx,
                    );
                })),
        )
        .child(if snapshots.is_empty() {
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .overflow_hidden()
                .bg(p.surface_bg)
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .p(px(12.0))
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(px(12.0))
                .text_color(p.text_secondary)
                .child(pc.snap_empty)
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .children(snapshots.iter().enumerate().map(|(ix, snap)| {
                    let snap_id_restore = snap.id.clone();
                    let snap_id_del = snap.id.clone();
                    let size_kb = snap.size_bytes / 1024;
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(p.surface_bg)
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.border)
                        .p(px(9.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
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
                                        .flex_1()
                                        .min_w_0()
                                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                        .text_size(px(12.0))
                                        .text_color(p.text_primary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(snap.name.clone()),
                                )
                                .child(
                                    desktop_badge(
                                        if snap.apfs_cow { "APFS CoW" } else { "Copy" },
                                        p,
                                    )
                                    .flex_shrink_0(),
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
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.5))
                                        .text_color(p.text_muted)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(format!("{} · {size_kb} KB", snap.id)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(4.0))
                                        .flex_shrink_0()
                                        .child(
                                            desktop_outlined_button(
                                                SharedString::from(format!("snap-restore-{ix}")),
                                                pc.snap_btn_restore,
                                                p,
                                            )
                                            .h(px(22.0))
                                            .px(px(7.0))
                                            .text_size(px(11.0))
                                            .flex_shrink_0()
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    let id = this.state().profile.id.clone();
                                                    this.emit_action(
                                                        PlayerAction::RestoreSnapshot {
                                                            id,
                                                            snapshot_id: snap_id_restore.clone(),
                                                        },
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            )),
                                        )
                                        .child(
                                            desktop_danger_button(
                                                SharedString::from(format!("snap-del-{ix}")),
                                                t.btn_delete,
                                                p,
                                            )
                                            .h(px(22.0))
                                            .px(px(6.0))
                                            .text_size(px(11.0))
                                            .flex_shrink_0()
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    let id = this.state().profile.id.clone();
                                                    this.emit_action(
                                                        PlayerAction::DeleteSnapshot {
                                                            id,
                                                            snapshot_id: snap_id_del.clone(),
                                                        },
                                                        window,
                                                        cx,
                                                    );
                                                },
                                            )),
                                        ),
                                ),
                        )
                }))
                .into_any_element()
        })
}

fn render_ui_tree_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let t = state.strings();
    let pc = player_copy(state.locale);
    let rows = state
        .ui_tree
        .as_ref()
        .map(flatten_ui_tree)
        .unwrap_or_default();

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(inspector_section_header(pc.ui_title, pc.ui_subtitle, p)),
                )
                .child(
                    desktop_outlined_button("ui-tree-refresh", t.btn_refresh, p)
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, window, cx| {
                            let id = this.state().profile.id.clone();
                            this.emit_action(PlayerAction::RefreshUiTree(id), window, cx);
                        })),
                ),
        )
        .child(if rows.is_empty() {
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .overflow_hidden()
                .bg(p.surface_bg)
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .p(px(12.0))
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(px(12.0))
                .text_color(p.text_secondary)
                .child(pc.ui_empty)
                .into_any_element()
        } else {
            let hover_bg = p.surface_hover;
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children(rows.into_iter().enumerate().map(|(ix, row)| {
                    let is_selected = state.selected_ui_node_path.as_ref() == Some(&row.path);
                    let path_clone = row.path.clone();
                    let (cx_pt, cy_pt) = row.center();
                    let indent = (row.depth.min(5) as f32) * 10.0;

                    div()
                        .id(SharedString::from(format!("ui-node-{ix}")))
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(if is_selected {
                            p.coral_soft
                        } else {
                            p.surface_bg
                        })
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(if is_selected {
                            p.coral_border
                        } else {
                            p.border
                        })
                        .pl(px(8.0 + indent))
                        .pr(px(8.0))
                        .py(px(5.0))
                        .cursor_pointer()
                        .hover(move |s| {
                            if is_selected {
                                s
                            } else {
                                s.bg(hover_bg)
                            }
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state_mut().selected_ui_node_path = Some(path_clone.clone());
                            cx.notify();
                        }))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                        .text_size(px(11.0))
                                        .text_color(if is_selected {
                                            p.coral
                                        } else {
                                            p.text_primary
                                        })
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(row.class_short),
                                )
                                .child(
                                    div()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(9.5))
                                        .text_color(p.text_muted)
                                        .flex_shrink_0()
                                        .child(format!(
                                            "[{},{}][{},{}]",
                                            row.bounds.left,
                                            row.bounds.top,
                                            row.bounds.right,
                                            row.bounds.bottom
                                        )),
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
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(10.0))
                                        .text_color(p.text_secondary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(if !row.text.is_empty() {
                                            format!("\"{}\"", row.text)
                                        } else if !row.resource_id.is_empty() {
                                            row.resource_id
                                        } else {
                                            pc.ui_container_fallback.to_string()
                                        }),
                                )
                                .children((row.clickable || is_selected).then(|| {
                                    desktop_outlined_button(
                                        SharedString::from(format!("ui-tap-{ix}")),
                                        pc.ui_btn_tap,
                                        p,
                                    )
                                    .h(px(20.0))
                                    .px(px(7.0))
                                    .text_size(px(10.5))
                                    .flex_shrink_0()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let id = this.state().profile.id.clone();
                                        this.emit_action(
                                            PlayerAction::TapUiNode {
                                                id,
                                                x: cx_pt,
                                                y: cy_pt,
                                            },
                                            window,
                                            cx,
                                        );
                                    }))
                                })),
                        )
                }))
                .into_any_element()
        })
}

fn render_hooks_tab(
    state: &PlayerState,
    p: &ZydraPalette,
    cx: &mut Context<FocusPlayerView>,
) -> impl IntoElement {
    let pc = player_copy(state.locale);
    let privileged = state.profile.privileged_mode;
    let hooks = &state.hooks;

    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(14.0))
        .child(inspector_section_header(
            pc.hooks_title,
            pc.hooks_subtitle,
            p,
        ))
        .child(toggle_row(
            "hooks-privileged-su",
            pc.hooks_su_title,
            pc.hooks_su_desc,
            privileged,
            pc,
            p,
            cx.listener(|this, _, window, cx| {
                let enabled = this.state_mut().toggle_privileged_mode();
                let id = this.state().profile.id.clone();
                this.emit_action(PlayerAction::SetPrivileged { id, enabled }, window, cx);
                cx.notify();
            }),
        ))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    desktop_section_label(pc.hooks_sec_presets, p)
                        .w_full()
                        .min_w_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(5.0))
                        .child(
                            desktop_outlined_button(
                                "hook-preset-ssl",
                                "+ SSL Pinning Bypass",
                                p,
                            )
                            .max_w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let hook = this.state_mut().add_preset_hook(
                                    "okhttp3.CertificatePinner",
                                    "check",
                                    HookKind::SslPinningBypass,
                                );
                                let id = this.state().profile.id.clone();
                                this.emit_action(PlayerAction::AddHook { id, hook }, window, cx);
                                cx.notify();
                            })),
                        )
                        .child(
                            desktop_outlined_button("hook-preset-trace", "+ Trace HTTP", p)
                                .max_w_full()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let hook = this.state_mut().add_preset_hook(
                                        "okhttp3.RealCall",
                                        "execute",
                                        HookKind::Trace,
                                    );
                                    let id = this.state().profile.id.clone();
                                    this.emit_action(
                                        PlayerAction::AddHook { id, hook },
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            desktop_outlined_button(
                                "hook-preset-bool",
                                "+ ReturnBool(true)",
                                p,
                            )
                            .max_w_full()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let hook = this.state_mut().add_preset_hook(
                                    "com.app.SecurityCheck",
                                    "isDeviceTrusted",
                                    HookKind::ReturnBool { value: true },
                                );
                                let id = this.state().profile.id.clone();
                                this.emit_action(PlayerAction::AddHook { id, hook }, window, cx);
                                cx.notify();
                            })),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    desktop_section_label(pc.hooks_sec_active, p)
                        .w_full()
                        .min_w_0()
                        .overflow_hidden().whitespace_nowrap(),
                )
                .child(if hooks.is_empty() {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .bg(p.surface_bg)
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(p.border)
                        .p(px(12.0))
                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                        .text_size(px(12.0))
                        .text_color(p.text_secondary)
                        .child(pc.hooks_empty)
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .children(hooks.iter().enumerate().map(|(ix, hook)| {
                            let hid_toggle = hook.id.clone();
                            let hid_remove = hook.id.clone();
                            let kind_label = format!("{:?}", hook.hook);

                            div()
                                .w_full()
                                .min_w_0()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .bg(p.surface_bg)
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if hook.enabled {
                                    p.coral_border
                                } else {
                                    p.border
                                })
                                .p(px(9.0))
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(11.0))
                                        .text_color(p.text_primary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(format!("{}::{}", hook.class_name, hook.method_name)),
                                )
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
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .flex()
                                                .flex_row()
                                                .child(
                                                    desktop_badge(kind_label, p)
                                                        .max_w_full()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .whitespace_nowrap(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(4.0))
                                                .flex_shrink_0()
                                                .child(
                                                    desktop_segmented_item(
                                                        SharedString::from(format!(
                                                            "hook-en-{ix}"
                                                        )),
                                                        if hook.enabled {
                                                            pc.state_on
                                                        } else {
                                                            pc.state_off
                                                        },
                                                        hook.enabled,
                                                        p,
                                                    )
                                                    .flex_shrink_0()
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            if let Some(enabled) = this
                                                                .state_mut()
                                                                .toggle_hook_enabled(&hid_toggle)
                                                            {
                                                                let id =
                                                                    this.state().profile.id.clone();
                                                                this.emit_action(
                                                                    PlayerAction::ToggleHook {
                                                                        id,
                                                                        hook_id: hid_toggle.clone(),
                                                                        enabled,
                                                                    },
                                                                    window,
                                                                    cx,
                                                                );
                                                                cx.notify();
                                                            }
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    desktop_danger_button(
                                                        SharedString::from(format!(
                                                            "hook-rm-{ix}"
                                                        )),
                                                        "×",
                                                        p,
                                                    )
                                                    .h(px(22.0))
                                                    .px(px(6.0))
                                                    .flex_shrink_0()
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.state_mut()
                                                                .remove_hook(&hid_remove);
                                                            let id =
                                                                this.state().profile.id.clone();
                                                            this.emit_action(
                                                                PlayerAction::RemoveHook {
                                                                    id,
                                                                    hook_id: hid_remove.clone(),
                                                                },
                                                                window,
                                                                cx,
                                                            );
                                                            cx.notify();
                                                        },
                                                    )),
                                                ),
                                        ),
                                )
                        }))
                        .into_any_element()
                }),
        )
}

fn segmented_track(p: &ZydraPalette) -> Div {
    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .bg(p.input_bg)
        .rounded(px(7.0))
        .border_1()
        .border_color(p.border)
        .p(px(2.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
}

fn inspector_section_header(title: &str, subtitle: &str, p: &ZydraPalette) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap(px(1.5))
        .child(
            div()
                .w_full()
                .min_w_0()
                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                .text_size(px(12.5))
                .line_height(px(16.0))
                .text_color(p.text_primary)
                .overflow_hidden().whitespace_nowrap()
                .child(title.to_string()),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(px(11.0))
                .line_height(px(15.0))
                .text_color(p.text_secondary)
                .child(subtitle.to_string()),
        )
}

fn kv_mono_row(key: &str, value: &str, p: &ZydraPalette) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(10.5))
                .text_color(p.text_muted)
                .flex_shrink_0()
                .child(key.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(11.0))
                .text_color(p.text_primary)
                .text_right()
                .overflow_hidden().whitespace_nowrap()
                .child(value.to_string()),
        )
}

fn toggle_row(
    id: &'static str,
    title: &str,
    desc: &str,
    enabled: bool,
    pc: &PlayerCopy,
    p: &ZydraPalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .bg(p.surface_bg)
        .rounded(px(8.0))
        .border_1()
        .border_color(if enabled { p.coral_border } else { p.border })
        .px(px(10.0))
        .py(px(8.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .active(move |s| s.bg(active_bg))
        .on_click(on_click)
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
                .flex_col()
                .gap(px(1.5))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                        .text_size(px(12.0))
                        .line_height(px(15.0))
                        .text_color(p.text_primary)
                        .overflow_hidden().whitespace_nowrap()
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .text_color(p.text_secondary)
                        .child(desc.to_string()),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .rounded(ZydraRadii::pill())
                .px(px(8.0))
                .py(px(2.0))
                .border_1()
                .border_color(if enabled { p.coral_border } else { p.border })
                .bg(if enabled {
                    p.coral_soft
                } else {
                    p.surface_elevated
                })
                .text_color(if enabled { p.coral } else { p.text_muted })
                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                .text_size(px(10.0))
                .line_height(px(13.0))
                .child(if enabled { pc.state_on } else { pc.state_off }),
        )
}
