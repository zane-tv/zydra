//! Bespoke GPUI `canvas` micro-visualizations inspired by high-craft desktop telemetry kits:
//! - Smooth Wave Sparkline (`wave_sparkline_canvas`)
//! - Vertical Capsule Bar Histogram (`capsule_histogram_canvas`)
//! - Dot-Matrix Activity Timeline (`dot_matrix_timeline_canvas`)
//! - Precision Radial Ring Gauge with outer ticks (`radial_ring_gauge_canvas`)
//! - Signature Circular `↗` Action Button (`circular_arrow_button`)

use crate::palette::ZydraPalette;
use crate::tokens::{ZydraColors, ZydraFonts, ZydraRadii};
use gpui::{
    AnyElement, BorderStyle, Bounds, Corners, Div, Edges, ElementId, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels, Stateful, Styled, canvas,
    div, point, px, quad, size,
};
use std::f32::consts::PI;

/// Smooth stroked wave sparkline painted directly with GPUI `PathBuilder::stroke`.
pub fn wave_sparkline_canvas(
    samples: Vec<f32>,
    stroke_color: Hsla,
    height_px: Pixels,
) -> AnyElement {
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 4.0 || h <= 4.0 || samples.len() < 2 {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);

            let min_v = samples
                .iter()
                .copied()
                .fold(f32::INFINITY, f32::min);
            let max_v = samples
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max);
            let span = (max_v - min_v).max(0.001);
            let pad_y = (h * 0.16).clamp(2.0, 6.0);
            let usable_h = (h - pad_y * 2.0).max(2.0);
            let step_x = w / (samples.len() - 1) as f32;

            let pt = |i: usize| {
                let norm = ((samples[i] - min_v) / span).clamp(0.0, 1.0);
                point(px(ox + i as f32 * step_x), px(oy + pad_y + (1.0 - norm) * usable_h))
            };

            let mut path = PathBuilder::stroke(px(1.6));
            let first = pt(0);
            path.move_to(first);
            for i in 1..samples.len() {
                let prev = pt(i - 1);
                let curr = pt(i);
                let mid_x = (f32::from(prev.x) + f32::from(curr.x)) * 0.5;
                path.cubic_bezier_to(
                    curr,
                    point(px(mid_x), prev.y),
                    point(px(mid_x), curr.y),
                );
            }
            if let Ok(built) = path.build() {
                window.paint_path(built, stroke_color);
            }

            // Crisp live endpoint node
            let last = pt(samples.len() - 1);
            let r = 2.6;
            window.paint_quad(quad(
                Bounds::new(
                    point(px(f32::from(last.x) - r), px(f32::from(last.y) - r)),
                    size(px(r * 2.0), px(r * 2.0)),
                ),
                Corners::all(px(r)),
                stroke_color,
                Edges::all(px(0.0)),
                ZydraColors::transparent(),
                BorderStyle::Solid,
            ));
        },
    )
    .w_full()
    .h(height_px)
    .into_any_element()
}

/// Vertical rounded capsule bar histogram (e.g. active fleet slots / per-instance RAM load).
pub fn capsule_histogram_canvas(
    bars: Vec<f32>,
    active_count: usize,
    active_color: Hsla,
    muted_color: Hsla,
    height_px: Pixels,
) -> AnyElement {
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 4.0 || h <= 4.0 || bars.is_empty() {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let n = bars.len() as f32;
            let gap = 3.5_f32;
            let bar_w = ((w - gap * (n - 1.0)) / n).clamp(2.5, 6.0);
            let total_w = bar_w * n + gap * (n - 1.0);
            let start_x = ox + ((w - total_w) * 0.5).max(0.0);

            for (idx, val) in bars.iter().enumerate() {
                let frac = val.clamp(0.18, 1.0);
                let bh = (h * frac).max(4.0);
                let x = start_x + idx as f32 * (bar_w + gap);
                let y = oy + (h - bh);
                let color = if idx < active_count {
                    active_color
                } else {
                    muted_color
                };
                window.paint_quad(quad(
                    Bounds::new(point(px(x), px(y)), size(px(bar_w), px(bh))),
                    Corners::all(px(bar_w * 0.5)),
                    color,
                    Edges::all(px(0.0)),
                    ZydraColors::transparent(),
                    BorderStyle::Solid,
                ));
            }
        },
    )
    .w_full()
    .h(height_px)
    .into_any_element()
}

/// Dot-matrix activity rhythm timeline (live ADB / MCP / HTTP / Logcat event spikes).
pub fn dot_matrix_timeline_canvas(
    buckets: Vec<u8>,
    active_color: Hsla,
    muted_color: Hsla,
    height_px: Pixels,
) -> AnyElement {
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 8.0 || h <= 6.0 || buckets.is_empty() {
                return;
            }
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let max_rows: u8 = 5;
            let dot = 2.6_f32;
            let step_x = w / buckets.len().max(1) as f32;
            let row_step = ((h - dot) / (max_rows as f32 - 1.0)).max(dot + 1.5);

            for (col, &level) in buckets.iter().enumerate() {
                let count = level.min(max_rows);
                let cx = ox + col as f32 * step_x + (step_x - dot) * 0.5;
                // Baseline tick dot always visible at bottom row
                for r in 0..max_rows {
                    let y = oy + h - dot - r as f32 * row_step;
                    let lit = r < count;
                    if !lit && r > 0 {
                        continue;
                    }
                    let color = if lit && r >= 3 {
                        active_color
                    } else if lit {
                        active_color.opacity(0.68)
                    } else {
                        muted_color.opacity(0.45)
                    };
                    window.paint_quad(quad(
                        Bounds::new(point(px(cx), px(y)), size(px(dot), px(dot))),
                        Corners::all(px(dot * 0.5)),
                        color,
                        Edges::all(px(0.0)),
                        ZydraColors::transparent(),
                        BorderStyle::Solid,
                    ));
                }
            }
        },
    )
    .w_full()
    .h(height_px)
    .into_any_element()
}

/// Precision circular progress ring gauge with delicate outer tick dots (for RAM Budget / Health).
pub fn radial_ring_gauge_canvas(
    fraction: f32,
    accent_color: Hsla,
    track_color: Hsla,
    size_px: Pixels,
) -> AnyElement {
    let frac = fraction.clamp(0.0, 1.0);
    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let side = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
            if side <= 16.0 {
                return;
            }
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let radius = side * 0.43;
            let outer_tick_r = side * 0.485;

            // Delicate outer radial tick dots (24 steps around circumference)
            let ticks = 24;
            for i in 0..ticks {
                let angle = -PI * 0.5 + (i as f32 / ticks as f32) * 2.0 * PI;
                let tx = cx + outer_tick_r * angle.cos();
                let ty = cy + outer_tick_r * angle.sin();
                let d = 1.6;
                window.paint_quad(quad(
                    Bounds::new(point(px(tx - d * 0.5), px(ty - d * 0.5)), size(px(d), px(d))),
                    Corners::all(px(d * 0.5)),
                    track_color.opacity(0.75),
                    Edges::all(px(0.0)),
                    ZydraColors::transparent(),
                    BorderStyle::Solid,
                ));
            }

            // Full subtle background ring track (48 smooth segments)
            let segs = 48;
            let mut track_path = PathBuilder::stroke(px(2.4));
            for i in 0..=segs {
                let angle = -PI * 0.5 + (i as f32 / segs as f32) * 2.0 * PI;
                let p = point(px(cx + radius * angle.cos()), px(cy + radius * angle.sin()));
                if i == 0 {
                    track_path.move_to(p);
                } else {
                    track_path.line_to(p);
                }
            }
            if let Ok(built) = track_path.build() {
                window.paint_path(built, track_color);
            }

            // Illuminated active progress arc
            let active_segs = ((segs as f32) * frac).round() as usize;
            if active_segs >= 1 {
                let mut arc_path = PathBuilder::stroke(px(2.8));
                for i in 0..=active_segs {
                    let angle = -PI * 0.5 + (i as f32 / segs as f32) * 2.0 * PI;
                    let p = point(px(cx + radius * angle.cos()), px(cy + radius * angle.sin()));
                    if i == 0 {
                        arc_path.move_to(p);
                    } else {
                        arc_path.line_to(p);
                    }
                }
                if let Ok(built) = arc_path.build() {
                    window.paint_path(built, accent_color);
                }
            }
        },
    )
    .w(size_px)
    .h(size_px)
    .into_any_element()
}

/// Signature circular `↗` action button (bottom-right corner of featured bento & instance cards).
pub fn circular_arrow_button(
    id: impl Into<ElementId>,
    inverted_on_accent: bool,
    p: &ZydraPalette,
) -> Stateful<Div> {
    let (bg, fg, hover_bg) = if inverted_on_accent {
        (
            ZydraColors::jet_ink(),
            ZydraColors::paper(),
            ZydraColors::charcoal(),
        )
    } else {
        (p.primary_fill, p.primary_fg, p.primary_fill_hover)
    };
    div()
        .id(id)
        .w(px(28.0))
        .h(px(28.0))
        .rounded(ZydraRadii::pill())
        .bg(bg)
        .text_color(fg)
        .flex()
        .items_center()
        .justify_center()
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(13.0))
        .line_height(px(13.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child("↗")
}
