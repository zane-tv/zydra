//! Bespoke GPUI `canvas` micro-visuals for Fleet cards — fully synchronized with
//! Zydra's Warm-Alabaster Light & Warm-Obsidian Dark `ZydraPalette`.
//!
//! Zero cookie-cutter placeholder boxes:
//! - Compact aspect-locked phone bezel silhouette with live framebuffer or architectural grid
//! - Hardware-rendered telemetry sparkline via `gpui::PathBuilder`

use crate::state::FleetInstanceItem;
use gpui::{
    AnyElement, BorderStyle, Bounds, Corners, Edges, FontWeight, Hsla, IntoElement, ObjectFit,
    ParentElement, PathBuilder, Pixels, Styled, StyledImage, canvas, div, img, point, px, quad,
    size,
};
use zydra_theme::{ZydraColors, ZydraFonts, ZydraPalette, ZydraRadii};
use zydra_types::InstanceStatus;

/// Paint a crisp theme-aware telemetry sparkline using `gpui::PathBuilder`.
pub fn sparkline_canvas_themed(
    values: &[f32],
    max_val: f32,
    stroke_color: Hsla,
    fill_color: Hsla,
    baseline_color: Hsla,
    idle_color: Hsla,
    height: Pixels,
) -> AnyElement {
    let points_data: Vec<f32> = values.to_vec();
    let ceiling = max_val.max(1.0);

    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            if w <= 4.0 || h <= 4.0 {
                return;
            }

            // Quiet baseline hairline
            window.paint_quad(quad(
                Bounds {
                    origin: point(px(ox), px(oy + h - 1.0)),
                    size: size(px(w), px(1.0)),
                },
                Corners::all(px(0.0)),
                baseline_color,
                Edges::all(px(0.0)),
                ZydraColors::transparent(),
                BorderStyle::Solid,
            ));

            if points_data.len() < 2 {
                // Draw subtle dotted idle rail when no history yet
                let segs = 6;
                let step = w / segs as f32;
                for i in 0..segs {
                    window.paint_quad(quad(
                        Bounds {
                            origin: point(px(ox + i as f32 * step + 2.0), px(oy + h * 0.65)),
                            size: size(px((step - 6.0).max(2.0)), px(1.0)),
                        },
                        Corners::all(px(0.5)),
                        idle_color,
                        Edges::all(px(0.0)),
                        ZydraColors::transparent(),
                        BorderStyle::Solid,
                    ));
                }
                return;
            }

            let pad_y = 3.0;
            let usable_h = (h - pad_y * 2.0).max(2.0);
            let step_x = w / (points_data.len() - 1) as f32;

            let mut coords = Vec::with_capacity(points_data.len());
            for (idx, &val) in points_data.iter().enumerate() {
                let norm = (val / ceiling).clamp(0.0, 1.0);
                let x = ox + idx as f32 * step_x;
                let y = oy + pad_y + usable_h * (1.0 - norm);
                coords.push(point(px(x), px(y)));
            }

            // Soft area fill under the telemetry curve
            let mut fill_builder = PathBuilder::fill();
            fill_builder.move_to(point(px(ox), px(oy + h - 1.0)));
            for &pt in &coords {
                fill_builder.line_to(pt);
            }
            fill_builder.line_to(point(px(ox + w), px(oy + h - 1.0)));
            fill_builder.close();
            if let Ok(fill_path) = fill_builder.build() {
                window.paint_path(fill_path, fill_color);
            }

            // Crisp 1.5px stroke polyline
            let mut stroke_builder = PathBuilder::stroke(px(1.5));
            stroke_builder.move_to(coords[0]);
            for &pt in &coords[1..] {
                stroke_builder.line_to(pt);
            }
            if let Ok(stroke_path) = stroke_builder.build() {
                window.paint_path(stroke_path, stroke_color);
            }

            // Terminal live data-point dot
            if let Some(last) = coords.last() {
                let r = 2.4;
                window.paint_quad(quad(
                    Bounds {
                        origin: point(px(f32::from(last.x) - r), px(f32::from(last.y) - r)),
                        size: size(px(r * 2.0), px(r * 2.0)),
                    },
                    Corners::all(px(r)),
                    stroke_color,
                    Edges::all(px(0.0)),
                    ZydraColors::transparent(),
                    BorderStyle::Solid,
                ));
            }
        },
    )
    .w_full()
    .h(height)
    .into_any_element()
}

/// Backward-compatible sparkline helper deriving baseline & idle colors from `stroke_color`.
pub fn sparkline_canvas(
    values: &[f32],
    max_val: f32,
    stroke_color: Hsla,
    fill_color: Hsla,
    height: Pixels,
) -> AnyElement {
    sparkline_canvas_themed(
        values,
        max_val,
        stroke_color,
        fill_color,
        stroke_color.opacity(0.18),
        stroke_color.opacity(0.28),
        height,
    )
}

/// Theme-adapted compact phone bezel preview surface for Fleet Grid cards.
///
/// Renders either the live streamed framebuffer `gpui::Image` inside an aspect-locked
/// anodized chassis OR a crisp theme-aware telemetry state surface with rolling sparkline.
pub fn device_card_preview_themed(item: &FleetInstanceItem, p: &ZydraPalette) -> AnyElement {
    let status = item.profile.status;
    let is_running = matches!(status, InstanceStatus::Running | InstanceStatus::Starting);
    let is_headless = matches!(status, InstanceStatus::Headless);
    let accent = status_accent_color_themed(status, p);
    let model_short = item.profile.identity.model.clone();
    let res_label = format!(
        "{}×{}",
        item.profile.identity.screen_width, item.profile.identity.screen_height
    );
    let ram_ceiling = item.profile.limits.max_ram_mb.max(384) as f32;
    let spark_points = if item.ram_history_mb.is_empty() && item.metrics.rss_mb > 0.0 {
        vec![
            (item.metrics.rss_mb as f32) * 0.78,
            (item.metrics.rss_mb as f32) * 0.92,
            item.metrics.rss_mb as f32,
        ]
    } else {
        item.ram_history_mb.clone()
    };

    let screen_surface: AnyElement = if let Some(frame) = item.displayed_render_image.clone() {
        div()
            .w_full()
            .h_full()
            .bg(p.console_bg)
            .overflow_hidden()
            .child(img(frame).w_full().h_full().object_fit(ObjectFit::Cover))
            .into_any_element()
    } else {
        let bg_tone = if is_headless {
            p.console_bg
        } else if is_running {
            p.canvas_bg
        } else {
            p.surface_elevated
        };
        let fg_tone = p.text_primary;
        let muted_tone = p.text_muted;
        let grid_col = if is_headless {
            p.coral.opacity(0.14)
        } else {
            p.border.opacity(0.8)
        };

        let mode_badge = match status {
            InstanceStatus::Running => "60 FPS",
            InstanceStatus::Starting => "BOOT",
            InstanceStatus::Headless => "HDLS",
            InstanceStatus::Paused => "PAUSE",
            InstanceStatus::Error => "ERR",
            InstanceStatus::Stopped => "IDLE",
        };

        div()
            .w_full()
            .h_full()
            .bg(bg_tone)
            .flex()
            .flex_col()
            .justify_between()
            .p(px(6.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                            .text_size(px(7.5))
                            .text_color(muted_tone)
                            .child(mode_badge),
                    )
                    .child(
                        div()
                            .w(px(4.5))
                            .h(px(4.5))
                            .rounded(ZydraRadii::pill())
                            .bg(accent),
                    ),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds: Bounds<Pixels>, _, window, _| {
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        if w < 10.0 || h < 10.0 {
                            return;
                        }
                        for col in 1..3 {
                            let gx = ox + w * (col as f32 / 3.0);
                            window.paint_quad(quad(
                                Bounds {
                                    origin: point(px(gx), px(oy)),
                                    size: size(px(1.0), px(h)),
                                },
                                Corners::all(px(0.0)),
                                grid_col,
                                Edges::all(px(0.0)),
                                ZydraColors::transparent(),
                                BorderStyle::Solid,
                            ));
                        }
                        for row in 1..3 {
                            let gy = oy + h * (row as f32 / 3.0);
                            window.paint_quad(quad(
                                Bounds {
                                    origin: point(px(ox), px(gy)),
                                    size: size(px(w), px(1.0)),
                                },
                                Corners::all(px(0.0)),
                                grid_col,
                                Edges::all(px(0.0)),
                                ZydraColors::transparent(),
                                BorderStyle::Solid,
                            ));
                        }
                    },
                )
                .w_full()
                .flex_1(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(8.0))
                            .text_color(fg_tone)
                            .overflow_hidden().whitespace_nowrap()
                            .child(format!("{} pkgs", item.profile.installed_packages.len())),
                    )
                    .child(
                        div()
                            .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                            .text_size(px(7.0))
                            .text_color(muted_tone)
                            .overflow_hidden().whitespace_nowrap()
                            .child(res_label),
                    ),
            )
            .into_any_element()
    };

    let spark_stroke = if is_running {
        p.sprout
    } else if is_headless {
        p.coral
    } else {
        p.text_primary
    };
    let spark_fill = spark_stroke.opacity(if p.is_dark() { 0.14 } else { 0.12 });

    div()
        .w_full()
        .h(px(124.0))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(p.surface_elevated.opacity(if p.is_dark() { 0.55 } else { 0.72 }))
        .border_t_1()
        .border_b_1()
        .border_color(p.border_subtle)
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(
            // Aspect-locked minimalist phone silhouette bezel
            div()
                .w(px(60.0))
                .h(px(104.0))
                .flex_shrink_0()
                .rounded(px(10.0))
                .bg(p.canvas_bg)
                .border_1()
                .border_color(p.border_strong)
                .p(px(3.5))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(2.5))
                .child(
                    div()
                        .w(px(14.0))
                        .h(px(2.0))
                        .rounded(ZydraRadii::pill())
                        .bg(p.border_strong),
                )
                .child(
                    div()
                        .w_full()
                        .flex_1()
                        .rounded(px(6.0))
                        .overflow_hidden()
                        .border_1()
                        .border_color(p.border_subtle)
                        .child(screen_surface),
                )
                .child(
                    div()
                        .w(px(16.0))
                        .h(px(2.0))
                        .rounded(ZydraRadii::pill())
                        .bg(p.text_muted.opacity(0.45)),
                ),
        )
        .child(
            // Right telemetry column: model spec + live RAM/FPS sparkline
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .justify_between()
                .py(px(1.0))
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
                                .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                .text_size(px(9.0))
                                .text_color(p.text_muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child("DEVICE PROFILE"),
                        )
                        .child(
                            div()
                                .w_full()
                                .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
                                .text_size(px(11.5))
                                .text_color(p.text_primary)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(model_short),
                        )
                        .child(
                            div()
                                .w_full()
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(10.0))
                                .text_color(p.text_secondary)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(format!(
                                    "API {} · {}",
                                    item.profile.identity.sdk_int, item.profile.identity.abi
                                )),
                        ),
                )
                .child(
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
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                        .text_size(px(9.0))
                                        .text_color(p.text_muted)
                                        .child("RSS · FPS"),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
                                        .text_size(px(9.5))
                                        .text_color(p.text_primary)
                                        .overflow_hidden().whitespace_nowrap()
                                        .child(format!(
                                            "{:.0}MB · {:.0}fps",
                                            item.metrics.rss_mb, item.metrics.fps
                                        )),
                                ),
                        )
                        .child(sparkline_canvas_themed(
                            &spark_points,
                            ram_ceiling,
                            spark_stroke,
                            spark_fill,
                            p.border,
                            p.text_muted.opacity(0.35),
                            px(26.0),
                        )),
                ),
        )
        .into_any_element()
}

/// Backward-compatible preview helper defaulting to Warm-Obsidian Dark palette.
pub fn device_card_preview(item: &FleetInstanceItem) -> AnyElement {
    device_card_preview_themed(item, &ZydraPalette::dark())
}

/// Theme-aware mapping of `InstanceStatus` to Zydra's semantic signal palette.
pub fn status_accent_color_themed(status: InstanceStatus, p: &ZydraPalette) -> Hsla {
    match status {
        InstanceStatus::Running => p.sprout,
        InstanceStatus::Starting => p.sunbeam,
        InstanceStatus::Headless => p.coral,
        InstanceStatus::Paused => p.text_secondary,
        InstanceStatus::Stopped => p.text_muted,
        InstanceStatus::Error => p.ember,
    }
}

/// Backward-compatible status accent helper defaulting to Warm-Obsidian Dark palette.
pub fn status_accent_color(status: InstanceStatus) -> Hsla {
    status_accent_color_themed(status, &ZydraPalette::dark())
}
