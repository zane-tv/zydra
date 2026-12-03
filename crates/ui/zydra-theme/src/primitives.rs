//! Reusable `DESIGN.md` GPUI primitives.
//!
//! All primitives strictly honor:
//! - Binary radii (`9999px` pills, `16px` Cream cards, `12px` Charcoal terminals, `6px` inputs)
//! - Flat surfaces separated by warm Cream `#f9f8f6` & 1px Dove `#d5d9e2` hairlines (zero shadow stacks)
//! - Jet Ink `#0a0a0a` filled CTA pills (never `#000000`, never chromatic CTA colors)
//! - Rationed Orb & Spectrum atmosphere strictly behind Charcoal terminals / progress hairlines

use crate::motion::{caret_blink_animation, progress_animation};
use crate::palette::ZydraPalette;
use crate::tokens::{ZydraColors, ZydraFonts, ZydraRadii, ZydraSpacing};
use gpui::{
    AnyElement, AnimationExt, BorderStyle, Bounds, Corners, Div, Edges, ElementId, FontWeight,
    Hsla, InteractiveElement, IntoElement, ParentElement, PathBuilder, Pixels, SharedString,
    Stateful, StatefulInteractiveElement, Styled, canvas, div, linear_color_stop, linear_gradient,
    point, px, quad, relative, size,
};

/// Filled primary pill CTA (`#0a0a0a` Jet Ink fill, `#ffffff` Paper label, `9999px` radius).
///
/// The singular high-contrast action per view (`DESIGN.md` — "warm cream laboratory with a black pill").
pub fn pill_primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(ZydraSpacing::s8())
        .bg(ZydraColors::jet_ink())
        .text_color(ZydraColors::paper())
        .rounded(ZydraRadii::pill())
        .px(px(20.0))
        .py(px(10.0))
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(ZydraFonts::body_sm())
        .line_height(px(20.0))
        .cursor_pointer()
        .hover(|s| s.bg(ZydraColors::jet_ink_hover()))
        .active(|s| s.bg(ZydraColors::jet_ink_active()))
        .child(label.into())
}

/// Compact Jet Ink filled pill for sticky top-bar primary actions (`+ New Instance`, `+ Create CoW Snapshot`).
pub fn compact_primary_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .bg(ZydraColors::jet_ink())
        .text_color(ZydraColors::paper())
        .rounded(ZydraRadii::pill())
        .px(px(14.0))
        .py(px(7.0))
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(13.0))
        .line_height(px(18.0))
        .cursor_pointer()
        .hover(|s| s.bg(ZydraColors::jet_ink_hover()))
        .active(|s| s.bg(ZydraColors::jet_ink_active()))
        .child(label.into())
}

/// Ghost secondary pill button (transparent by default, `1px` Dove `#d5d9e2` ring + Cream tint on hover).
pub fn pill_ghost_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .bg(ZydraColors::transparent())
        .text_color(ZydraColors::jet_ink())
        .border_1()
        .border_color(ZydraColors::transparent())
        .rounded(ZydraRadii::pill())
        .px(px(14.0))
        .py(px(7.0))
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(13.0))
        .line_height(px(18.0))
        .cursor_pointer()
        .hover(|s| {
            s.bg(ZydraColors::cream())
                .border_color(ZydraColors::dove())
        })
        .active(|s| s.bg(ZydraColors::sand()))
        .child(label.into())
}

/// Compact outlined top-bar utility pill (`#ffffff` Paper bg, `1px` Dove `#d5d9e2` border, `9999px` radius).
pub fn compact_nav_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .bg(ZydraColors::paper())
        .text_color(ZydraColors::jet_ink())
        .border_1()
        .border_color(ZydraColors::dove())
        .rounded(ZydraRadii::pill())
        .px(px(12.0))
        .py(px(6.0))
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(13.0))
        .line_height(px(18.0))
        .cursor_pointer()
        .hover(|s| {
            s.bg(ZydraColors::cream())
                .border_color(ZydraColors::pewter())
        })
        .active(|s| s.bg(ZydraColors::sand()))
        .child(label.into())
}

/// Warm Sand (`#f2ede5`) badge pill for feature / API-level release tags (`API 34`, `CoW`, `ARM64`).
pub fn sand_badge_pill(label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .bg(ZydraColors::sand())
        .text_color(ZydraColors::jet_ink())
        .rounded(ZydraRadii::pill())
        .px(px(8.0))
        .py(px(2.0))
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(ZydraFonts::caption())
        .line_height(px(16.0))
        .child(label.into())
}

/// Editorial top-nav link (`14px` weight 500, Fog `#858585` -> Jet Ink `#0a0a0a` on hover/active).
///
/// No background fill — quiet whitespace per `DESIGN.md`.
pub fn nav_link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let text_col = if active {
        ZydraColors::jet_ink()
    } else {
        ZydraColors::fog()
    };

    div()
        .id(id)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(3.0))
        .px(px(4.0))
        .py(px(6.0))
        .cursor_pointer()
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(ZydraFonts::body_sm())
        .line_height(px(20.0))
        .text_color(text_col)
        .hover(|s| s.text_color(ZydraColors::jet_ink()))
        .child(label.into())
        .child(
            div()
                .h(px(1.5))
                .w(if active { px(18.0) } else { px(0.0) })
                .rounded(ZydraRadii::pill())
                .bg(ZydraColors::jet_ink()),
        )
}

/// Technical `GeistMono` tab pill (`9999px` radius, `6px 12px` padding, `13px GeistMono`).
///
/// Active: `#0a0a0a` Jet Ink fill with `#ffffff` Paper label.
/// Inactive: transparent fill with `#858585` Fog label, lifting to Jet Ink on hover.
pub fn mono_tab_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .rounded(ZydraRadii::pill())
        .px(px(12.0))
        .py(px(5.0))
        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
        .text_size(ZydraFonts::mono_tab())
        .line_height(px(18.0))
        .cursor_pointer();

    if active {
        base.bg(ZydraColors::jet_ink())
            .text_color(ZydraColors::paper())
            .child(label.into())
    } else {
        base.bg(ZydraColors::transparent())
            .text_color(ZydraColors::fog())
            .hover(|s| {
                s.text_color(ZydraColors::jet_ink())
                    .bg(ZydraColors::cream())
            })
            .child(label.into())
    }
}

/// `GeistMono` tab pill calibrated for inside dark Charcoal (`#151515`) developer terminal headers.
pub fn charcoal_mono_tab_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .rounded(ZydraRadii::pill())
        .px(px(10.0))
        .py(px(4.0))
        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
        .text_size(ZydraFonts::mono())
        .line_height(px(16.0))
        .cursor_pointer();

    if active {
        base.bg(ZydraColors::paper())
            .text_color(ZydraColors::jet_ink())
            .child(label.into())
    } else {
        base.bg(ZydraColors::transparent())
            .text_color(ZydraColors::fog())
            .hover(|s| {
                s.text_color(ZydraColors::paper())
                    .bg(ZydraColors::code_surface_elevated())
            })
            .child(label.into())
    }
}

/// Flat Cream card surface (`#f9f8f6`, `16px` radius, ZERO shadow stacks).
///
/// The warm cream tone alone separates the card from the Paper `#ffffff` canvas.
pub fn cream_card() -> Div {
    div()
        .bg(ZydraColors::cream())
        .rounded(ZydraRadii::card())
        .overflow_hidden()
}

/// Hairline input box (`#ffffff` Paper bg, `6px` radius, `1px` Dove `#d5d9e2` border).
pub fn hairline_input_box(focused: bool) -> Div {
    div()
        .flex()
        .items_center()
        .bg(ZydraColors::paper())
        .rounded(ZydraRadii::input())
        .border_1()
        .border_color(if focused {
            ZydraColors::jet_ink()
        } else {
            ZydraColors::dove()
        })
        .px(px(12.0))
        .py(px(7.0))
}

/// Inline hero feature stat block (`18px` weight 400 `#0a0a0a` value stacked above `11px` `#9d9d9d` Pewter label).
///
/// No card wrapper — sits inline on the Paper canvas per `DESIGN.md`.
pub fn stat_block(
    value: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(ZydraFonts::stat_value())
                .line_height(px(22.0))
                .text_color(ZydraColors::jet_ink())
                .child(value.into()),
        )
        .child(
            div()
                .font(ZydraFonts::ui_font(FontWeight::NORMAL))
                .text_size(ZydraFonts::stat_label())
                .line_height(px(15.0))
                .text_color(ZydraColors::pewter())
                .child(label.into()),
        )
}

/// Charcoal (`#151515`, `12px` radius) developer terminal frame with the exact three 8px
/// traffic-light dots (`Ember #ff5f57`, `Sunbeam #ffbd2e`, `Sprout #28c840`) top-left.
pub fn charcoal_terminal_frame(
    title: impl Into<SharedString>,
    right_meta: Option<SharedString>,
) -> Div {
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(ZydraSpacing::s16())
        .py(px(10.0))
        .border_b_1()
        .border_color(ZydraColors::code_border())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(ZydraSpacing::s12())
                .child(
                    // Exact 8px traffic-light dots
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w(ZydraSpacing::traffic_dot())
                                .h(ZydraSpacing::traffic_dot())
                                .rounded(ZydraRadii::pill())
                                .bg(ZydraColors::ember()),
                        )
                        .child(
                            div()
                                .w(ZydraSpacing::traffic_dot())
                                .h(ZydraSpacing::traffic_dot())
                                .rounded(ZydraRadii::pill())
                                .bg(ZydraColors::sunbeam()),
                        )
                        .child(
                            div()
                                .w(ZydraSpacing::traffic_dot())
                                .h(ZydraSpacing::traffic_dot())
                                .rounded(ZydraRadii::pill())
                                .bg(ZydraColors::sprout()),
                        ),
                )
                .child(
                    div()
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(ZydraFonts::mono())
                        .text_color(ZydraColors::pewter())
                        .child(title.into()),
                ),
        )
        .when_some(right_meta, |this, meta| {
            this.child(
                div()
                    .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                    .text_size(ZydraFonts::mono_sm())
                    .text_color(ZydraColors::fog())
                    .child(meta),
            )
        });

    div()
        .flex()
        .flex_col()
        .bg(ZydraColors::charcoal())
        .rounded(ZydraRadii::terminal())
        .overflow_hidden()
        .child(header)
}

/// Animated live status dot with a smooth breathing outer halo (`Animation::repeat()`).
///
/// Used for Running (`Sprout`), Booting/Starting (`Sunbeam`), and Recording (`Ember`).
pub fn status_dot_animated(
    id: impl Into<ElementId>,
    color: Hsla,
    pulsing: bool,
) -> AnyElement {
    let dot_id = id.into();
    if !pulsing {
        return div()
            .w(px(10.0))
            .h(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(6.5))
                    .h(px(6.5))
                    .rounded(ZydraRadii::pill())
                    .bg(color),
            )
            .into_any_element();
    }

    div()
        .id(dot_id)
        .relative()
        .w(px(12.0))
        .h(px(12.0))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .w(px(11.5))
                .h(px(11.5))
                .rounded(ZydraRadii::pill())
                .bg(color.opacity(0.22)),
        )
        .child(
            div()
                .w(px(6.5))
                .h(px(6.5))
                .rounded(ZydraRadii::pill())
                .bg(color),
        )
        .into_any_element()
}

/// Subtle layered coral/peach ambient radial orb (`#ff8868` -> `#ffa888` -> transparent).
///
/// Strictly follows `DESIGN.md` Orb & Gradient Vocabulary: used ONLY as soft surface atmosphere
/// bleeding behind Charcoal `#151515` developer terminals or behind the Focus Player device stage.
/// NEVER used for buttons, text, or functional controls.
pub fn ambient_coral_orb(width: Pixels, height: Pixels, intensity: f32) -> AnyElement {
    let clamped = intensity.clamp(0.0, 1.0);
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w <= 1.0 || h <= 1.0 {
                return;
            }
            let cx = f32::from(bounds.origin.x) + w * 0.5;
            let cy = f32::from(bounds.origin.y) + h * 0.5;
            let coral = ZydraColors::orb_coral();
            let peach = ZydraColors::orb_peach();

            // Concentric soft rings approximate a 64px blurred sunset orb with pure GPU quads
            let layers: &[(f32, Hsla, f32)] = &[
                (1.00, peach, 0.032),
                (0.84, peach, 0.044),
                (0.68, coral, 0.056),
                (0.52, coral, 0.068),
                (0.36, coral, 0.072),
                (0.22, peach, 0.055),
            ];

            for &(scale, color, base_alpha) in layers {
                let lw = w * scale;
                let lh = h * scale;
                let radius = lw.min(lh) * 0.5;
                let rect = Bounds {
                    origin: point(px(cx - lw * 0.5), px(cy - lh * 0.5)),
                    size: size(px(lw), px(lh)),
                };
                window.paint_quad(quad(
                    rect,
                    Corners::all(px(radius)),
                    color.opacity(base_alpha * clamped),
                    Edges::all(px(0.0)),
                    ZydraColors::transparent(),
                    BorderStyle::Solid,
                ));
            }
        },
    )
    .w(width)
    .h(height)
    .into_any_element()
}

/// Thin 2px–3px linear spectrum accent progress bar (`#6366f1 -> #ec4899 -> #f97316 -> #f59e0b`).
///
/// Strictly follows `DESIGN.md`: used ONLY for active boot/RAM progress bars & live loading bars.
/// Smoothly animates its width to `target_fraction` via `progress_animation()`.
pub fn spectrum_progress_bar(
    id: impl Into<ElementId>,
    target_fraction: f32,
    height: Pixels,
) -> AnyElement {
    let clamped = target_fraction.clamp(0.0, 1.0);
    let bar_id = id.into();

    let spectrum_fill = div()
        .h(height)
        .rounded(ZydraRadii::pill())
        .overflow_hidden()
        .flex()
        .flex_row()
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(ZydraColors::spectrum_indigo(), 0.0),
            linear_color_stop(ZydraColors::spectrum_pink(), 1.0),
        )))
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(ZydraColors::spectrum_pink(), 0.0),
            linear_color_stop(ZydraColors::spectrum_orange(), 1.0),
        )))
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(ZydraColors::spectrum_orange(), 0.0),
            linear_color_stop(ZydraColors::spectrum_amber(), 1.0),
        )))
        .with_animation(bar_id, progress_animation(), move |el, delta| {
            el.w(relative(clamped * delta))
        });

    div()
        .w_full()
        .h(height)
        .rounded(ZydraRadii::pill())
        .bg(ZydraColors::dove().opacity(0.65))
        .overflow_hidden()
        .child(spectrum_fill)
        .into_any_element()
}

/// Convenience fluent trait used internally for `.when_some` without requiring prelude import everywhere.
trait FluentOpt: Sized {
    fn when_some<T>(self, opt: Option<T>, f: impl FnOnce(Self, T) -> Self) -> Self {
        match opt {
            Some(v) => f(self, v),
            None => self,
        }
    }
}

impl FluentOpt for Div {}

/// Vector-crisp GPUI `canvas` render of the official **Zydra Sculptural Z** brand mark
/// (implied continuous smartphone titanium bezel arcs + high-velocity diagonal execution blade
/// + warm coral `#ff8868` parallel speed streak, matching `assets/logo/zydra-mark.svg` 1:1).
pub fn zydra_logo_mark(size_px: Pixels, inverted: bool) -> AnyElement {
    let primary = if inverted {
        ZydraColors::cream()
    } else {
        ZydraColors::jet_ink()
    };
    let coral = ZydraColors::orb_coral();

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let scale = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) / 64.0;
            let ox = f32::from(bounds.origin.x);
            let oy = f32::from(bounds.origin.y);
            let pt = |x: f32, y: f32| point(px(ox + x * scale), px(oy + y * scale));

            // 1. Upper sculptural smartphone bezel arc -> top Z aerodynamic rail
            let mut top = PathBuilder::fill();
            top.move_to(pt(14.0, 24.5));
            top.line_to(pt(14.0, 19.0));
            top.cubic_bezier_to(pt(23.0, 10.0), pt(14.0, 14.029), pt(18.029, 10.0));
            top.line_to(pt(45.2, 10.0));
            top.line_to(pt(37.4, 17.8));
            top.line_to(pt(23.0, 17.8));
            top.cubic_bezier_to(pt(21.8, 19.0), pt(22.337, 17.8), pt(21.8, 18.337));
            top.line_to(pt(21.8, 22.5));
            top.close();
            if let Ok(path) = top.build() {
                window.paint_path(path, primary);
            }

            // 2. Central high-velocity forward-slanted diagonal execution blade
            let mut diag = PathBuilder::fill();
            diag.move_to(pt(48.8, 10.0));
            diag.line_to(pt(54.0, 10.0));
            diag.line_to(pt(18.2, 54.0));
            diag.line_to(pt(10.0, 54.0));
            diag.line_to(pt(45.8, 10.0));
            diag.close();
            if let Ok(path) = diag.build() {
                window.paint_path(path, primary);
            }

            // 3. Lower opposing sculptural smartphone bezel arc
            let mut bot = PathBuilder::fill();
            bot.move_to(pt(50.0, 39.5));
            bot.line_to(pt(50.0, 45.0));
            bot.cubic_bezier_to(pt(41.0, 54.0), pt(50.0, 49.971), pt(45.971, 54.0));
            bot.line_to(pt(18.8, 54.0));
            bot.line_to(pt(26.6, 46.2));
            bot.line_to(pt(41.0, 46.2));
            bot.cubic_bezier_to(pt(42.2, 45.0), pt(41.663, 46.2), pt(42.2, 45.663));
            bot.line_to(pt(42.2, 41.5));
            bot.close();
            if let Ok(path) = bot.build() {
                window.paint_path(path, primary);
            }

            // 4. Parallel warm coral velocity streak in negative-space pocket
            let mut streak = PathBuilder::fill();
            streak.move_to(pt(41.2, 28.6));
            streak.line_to(pt(45.8, 28.6));
            streak.line_to(pt(37.2, 39.0));
            streak.line_to(pt(32.6, 39.0));
            streak.close();
            if let Ok(path) = streak.build() {
                window.paint_path(path, coral);
            }
        },
    )
    .w(size_px)
    .h(size_px)
    .into_any_element()
}

/// Anodized Charcoal `#151515` rounded squircle badge framing the inverted Sculptural Z mark
/// (matching the macOS Dock `AppIcon.icns` in miniature for top bars & empty states).
pub fn zydra_logo_badge(size_px: Pixels) -> AnyElement {
    let raw = f32::from(size_px);
    let radius = px((raw * 0.24).clamp(4.0, 14.0));
    let inner = px((raw * 0.72).max(12.0));
    div()
        .w(size_px)
        .h(size_px)
        .rounded(radius)
        .bg(ZydraColors::charcoal())
        .border_1()
        .border_color(ZydraColors::jet_ink().opacity(0.18))
        .flex()
        .items_center()
        .justify_center()
        .child(zydra_logo_mark(inner, true))
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Native macOS Desktop Primitives (Light Warm-Alabaster & Dark Warm-Obsidian)
// ---------------------------------------------------------------------------

/// Compact 26px macOS desktop toolbar button (single `.hover()` + `.active()`).
pub fn desktop_toolbar_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    p: &ZydraPalette,
) -> Stateful<Div> {
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    let text_primary = p.text_primary;
    let border_strong = p.border_strong;
    div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .bg(if active {
            p.surface_active
        } else {
            ZydraColors::transparent()
        })
        .border_1()
        .border_color(if active {
            p.border_strong
        } else {
            ZydraColors::transparent()
        })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(12.0))
        .line_height(px(16.0))
        .cursor_pointer()
        .hover(move |s| {
            s.bg(hover_bg)
                .text_color(text_primary)
                .border_color(border_strong)
        })
        .active(move |s| s.bg(active_bg))
        .child(label.into())
}

/// Compact 26px outlined macOS utility button (`Install APK`, `Screenshot`, `Pop Out`).
pub fn desktop_outlined_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: &ZydraPalette,
) -> Stateful<Div> {
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    let border_strong = p.border_strong;
    div()
        .id(id)
        .h(px(26.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .bg(p.surface_bg)
        .border_1()
        .border_color(p.border)
        .text_color(p.text_primary)
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(12.0))
        .line_height(px(16.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).border_color(border_strong))
        .active(move |s| s.bg(active_bg))
        .child(label.into())
}

/// Compact 26px high-contrast primary desktop button (`+ New`, `Create`, `Start`).
pub fn desktop_primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: &ZydraPalette,
) -> Stateful<Div> {
    let hover_bg = p.primary_fill_hover;
    let active_bg = p.primary_fill_active;
    div()
        .id(id)
        .h(px(26.0))
        .px(px(11.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.0))
        .bg(p.primary_fill)
        .text_color(p.primary_fg)
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(12.0))
        .line_height(px(16.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .active(move |s| s.bg(active_bg))
        .child(label.into())
}

/// Destructive compact text button (Ember hover, single `.hover()`).
pub fn desktop_danger_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    p: &ZydraPalette,
) -> Stateful<Div> {
    let ember = p.ember;
    let hover_bg = p.surface_hover;
    let active_bg = p.surface_active;
    div()
        .id(id)
        .h(px(24.0))
        .px(px(8.0))
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(ZydraColors::transparent())
        .text_color(p.text_muted)
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(11.5))
        .line_height(px(15.0))
        .cursor_pointer()
        .hover(move |s| s.text_color(ember).bg(hover_bg))
        .active(move |s| s.bg(active_bg))
        .child(label.into())
}

/// Segmented control item (e.g. `Table | Grid`, `Auto | Light | Dark`).
pub fn desktop_segmented_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    p: &ZydraPalette,
) -> Stateful<Div> {
    let hover_fg = p.text_primary;
    let active_bg = p.modal_bg;
    let border = p.border;
    div()
        .id(id)
        .h(px(22.0))
        .px(px(8.0))
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .bg(if active {
            active_bg
        } else {
            ZydraColors::transparent()
        })
        .border_1()
        .border_color(if active {
            border
        } else {
            ZydraColors::transparent()
        })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_secondary
        })
        .font(ZydraFonts::ui_font(FontWeight::MEDIUM))
        .text_size(px(11.5))
        .line_height(px(14.0))
        .cursor_pointer()
        .hover(move |s| s.text_color(hover_fg))
        .child(label.into())
}

/// Crisp macOS keyboard shortcut keycap (`⌘K`, `⌘N`, `⌘\`).
pub fn desktop_keycap(label: impl Into<SharedString>, p: &ZydraPalette) -> Div {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .bg(p.keycap_bg)
        .border_1()
        .border_color(p.keycap_border)
        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
        .text_size(px(10.0))
        .line_height(px(13.0))
        .text_color(p.keycap_fg)
        .child(label.into())
}

/// Uppercase tracked micro-heading for Sidebar and Inspector sections (`INSTANCES`, `WORKSPACE`).
pub fn desktop_section_label(label: impl Into<SharedString>, p: &ZydraPalette) -> Div {
    div()
        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
        .text_size(px(10.0))
        .line_height(px(14.0))
        .text_color(p.text_muted)
        .child(label.into())
}

/// Compact desktop pill/badge adapted to Light & Dark palette.
pub fn desktop_badge(label: impl Into<SharedString>, p: &ZydraPalette) -> Div {
    div()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(4.0))
        .bg(p.badge_bg)
        .text_color(p.badge_fg)
        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
        .text_size(px(10.5))
        .line_height(px(13.0))
        .child(label.into())
}

/// Subtle coral-accented badge (e.g. `API 34`, active proxy, privileged mode).
pub fn desktop_coral_badge(label: impl Into<SharedString>, p: &ZydraPalette) -> Div {
    div()
        .px(px(6.0))
        .py(px(1.5))
        .rounded(px(4.0))
        .bg(p.coral_soft)
        .border_1()
        .border_color(p.coral_border)
        .text_color(p.coral)
        .font(ZydraFonts::mono_font(FontWeight::MEDIUM))
        .text_size(px(10.5))
        .line_height(px(13.0))
        .child(label.into())
}

/// Theme-aware Sculptural Z logo mark (adapts cleanly to Light & Dark mode).
pub fn zydra_logo_mark_themed(size_px: Pixels, p: &ZydraPalette) -> AnyElement {
    zydra_logo_mark(size_px, p.is_dark())
}

/// Crisp native macOS animated blinking text caret for focused GPUI input fields.
pub fn blinking_caret(id: impl Into<ElementId>, height_px: Pixels, p: &ZydraPalette) -> AnyElement {
    div()
        .w(px(1.5))
        .h(height_px)
        .rounded(px(1.0))
        .bg(p.coral)
        .with_animation(id.into(), caret_blink_animation(), |el, alpha| {
            el.opacity(alpha)
        })
        .into_any_element()
}

/// Theme-aware spectrum progress hairline bar (for status bar & RAM gauges).
pub fn spectrum_progress_bar_themed(
    id: impl Into<ElementId>,
    target_fraction: f32,
    height: Pixels,
    p: &ZydraPalette,
) -> AnyElement {
    let clamped = target_fraction.clamp(0.0, 1.0);
    let bar_id = id.into();

    let spectrum_fill = div()
        .h(height)
        .rounded(ZydraRadii::pill())
        .overflow_hidden()
        .flex()
        .flex_row()
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(ZydraColors::spectrum_indigo(), 0.0),
            linear_color_stop(ZydraColors::spectrum_pink(), 1.0),
        )))
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(ZydraColors::spectrum_pink(), 0.0),
            linear_color_stop(ZydraColors::spectrum_orange(), 1.0),
        )))
        .child(div().flex_1().h_full().bg(linear_gradient(
            90.0,
            linear_color_stop(ZydraColors::spectrum_orange(), 0.0),
            linear_color_stop(ZydraColors::spectrum_amber(), 1.0),
        )))
        .with_animation(bar_id, progress_animation(), move |el, delta| {
            el.w(relative(clamped * delta))
        });

    div()
        .w_full()
        .h(height)
        .rounded(ZydraRadii::pill())
        .bg(p.border)
        .overflow_hidden()
        .child(spectrum_fill)
        .into_any_element()
}
