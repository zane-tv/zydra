//! Center Interactive Device Stage for [`crate::FocusPlayerView`].
//!
//! Renders an aspect-locked virtual Android screen inside a sleek anodized hardware bezel,
//! backed by a calm themed stage canvas (`p.stage_backdrop`) and subtle optical coral glow.
//! Supports:
//! - Accurate mouse click/tap & drag/swipe coordinate normalization into Android device pixels
//! - Tactile animated concentric tap-ripple ring & swipe trajectory painted over the canvas
//! - Keyboard focus forwarding (`InputEvent::Text` / `InputEvent::Key` / `InputEvent::Back`)
//! - Direct drag-and-drop APK installation (`ExternalPaths`) with subtle coral highlight feedback

use crate::i18n::player_copy;
use crate::state::{DeviceDimensions, TapRipple, ViewportRect};
use gpui::{
    AnimationExt, AnyElement, BorderStyle, Bounds, Corners, Edges, FontWeight, IntoElement,
    ObjectFit, ParentElement, PathBuilder, Pixels, RenderImage, SharedString, Styled, StyledImage,
    canvas, div, img, point, px, quad, size,
};
use std::sync::Arc;
use zydra_theme::{Locale, ZydraColors, ZydraFonts, ZydraPalette, ZydraRadii, ripple_animation};
use zydra_types::{InstanceProfile, InstanceStatus};

/// Compute display bezel dimensions (width, height in window px) preserving exact device aspect ratio.
pub fn stage_screen_size_px(dims: DeviceDimensions, max_w: f32, max_h: f32) -> (f32, f32) {
    let aspect = dims.aspect_ratio().max(0.2);
    let mut w = max_h * aspect;
    let mut h = max_h;
    if w > max_w {
        w = max_w;
        h = max_w / aspect;
    }
    (w.max(120.0), h.max(120.0))
}

/// Render the virtual Android display contents (either a pre-decoded synchronous `RenderImage`
/// for flicker-free double-buffered swaps, or the standby architectural surface).
pub fn render_screen_content(
    profile: &InstanceProfile,
    frame_image: Option<Arc<RenderImage>>,
    dims: DeviceDimensions,
    locale: Locale,
    p: &ZydraPalette,
) -> AnyElement {
    if let Some(frame) = frame_image {
        return div()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(p.console_bg)
            .child(img(frame).w_full().h_full().object_fit(ObjectFit::Contain))
            .into_any_element();
    }

    let t = locale.strings();
    let pc = player_copy(locale);
    let (eff_w, eff_h) = dims.effective_size();
    let is_headless = matches!(profile.status, InstanceStatus::Headless);
    let bg = if is_headless {
        p.console_bg
    } else {
        p.canvas_bg
    };
    let fg = p.text_primary;
    let secondary = p.text_secondary;
    let muted = p.text_muted;
    let grid_col = if p.is_dark() {
        p.border_subtle.opacity(0.6)
    } else {
        p.border.opacity(0.55)
    };
    let pill_bg = if is_headless {
        p.surface_elevated
    } else {
        p.surface_bg
    };
    let pill_border = p.border;
    let coral = p.coral;

    let status_banner = match profile.status {
        InstanceStatus::Running => pc.stage_status_running,
        InstanceStatus::Starting => pc.stage_status_starting,
        InstanceStatus::Headless => pc.stage_status_headless,
        InstanceStatus::Paused => pc.stage_status_paused,
        InstanceStatus::Error => pc.stage_status_error,
        InstanceStatus::Stopped => pc.stage_status_stopped,
    };

    let pkgs = profile.installed_packages.clone();

    div()
        .relative()
        .w_full()
        .h_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(bg)
        .flex()
        .flex_col()
        .justify_between()
        .p(px(14.0))
        .child(
            // Subtle full-bleed architectural touch grid behind mini-launcher
            div()
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds: Bounds<Pixels>, _, window, _| {
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height);
                            let ox = f32::from(bounds.origin.x);
                            let oy = f32::from(bounds.origin.y);
                            if w < 24.0 || h < 24.0 {
                                return;
                            }
                            for i in 1..4 {
                                let x = ox + w * (i as f32 / 4.0);
                                window.paint_quad(quad(
                                    Bounds {
                                        origin: point(px(x), px(oy)),
                                        size: size(px(1.0), px(h)),
                                    },
                                    Corners::all(px(0.0)),
                                    grid_col,
                                    Edges::all(px(0.0)),
                                    ZydraColors::transparent(),
                                    BorderStyle::Solid,
                                ));
                            }
                            for j in 1..6 {
                                let y = oy + h * (j as f32 / 6.0);
                                window.paint_quad(quad(
                                    Bounds {
                                        origin: point(px(ox), px(y)),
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
                    .h_full(),
                ),
        )
        .child(
            // Android virtual status bar
            div()
                .relative()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                .text_size(px(10.0))
                .text_color(muted)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden().whitespace_nowrap()
                        .child(format!(
                            "API {} · {}",
                            profile.identity.sdk_int, profile.identity.abi
                        )),
                )
                .child(div().flex_shrink_0().child(format!(
                    "{}%{}",
                    profile.sensors.battery_level,
                    if profile.sensors.battery_charging {
                        " ⚡"
                    } else {
                        ""
                    }
                ))),
        )
        .child(
            // Center Mini-Launcher identity block inside virtual screen
            div()
                .relative()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(22.0))
                        .h(px(2.0))
                        .rounded(ZydraRadii::pill())
                        .bg(coral.opacity(0.85)),
                )
                .child(
                    div()
                        .max_w_full()
                        .min_w_0()
                        .font(ZydraFonts::display_font(FontWeight::NORMAL))
                        .text_size(px(20.0))
                        .text_color(fg)
                        .overflow_hidden().whitespace_nowrap()
                        .child(profile.identity.model.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(10.5))
                        .text_color(secondary)
                        .text_center()
                        .child(status_banner),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(5.0))
                        .children(pkgs.into_iter().take(6).map(move |pkg| {
                            div()
                                .max_w_full()
                                .min_w_0()
                                .rounded(px(5.0))
                                .bg(pill_bg)
                                .border_1()
                                .border_color(pill_border)
                                .px(px(8.0))
                                .py(px(3.0))
                                .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                                .text_size(px(10.0))
                                .text_color(fg)
                                .overflow_hidden().whitespace_nowrap()
                                .child(pkg.label)
                        })),
                ),
        )
        .child(
            // Bottom telemetry hint & gesture bar inside virtual screen
            div()
                .relative()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .font(ZydraFonts::mono_font(FontWeight::NORMAL))
                        .text_size(px(9.5))
                        .text_color(muted)
                        .text_center()
                        .overflow_hidden().whitespace_nowrap()
                        .child(format!(
                            "{eff_w}×{eff_h} @ {}dpi · {}",
                            profile.identity.density_dpi, t.stage_drop_apk_hint
                        )),
                )
                .child(
                    div()
                        .w(px(58.0))
                        .h(px(3.0))
                        .rounded(ZydraRadii::pill())
                        .bg(muted.opacity(0.55)),
                ),
        )
        .into_any_element()
}

/// Paint an animated concentric tap-ripple ring (and optional swipe trajectory vector)
/// directly over the virtual Android screen canvas.
pub fn render_tap_ripple_overlay(ripple: TapRipple, p: &ZydraPalette) -> AnyElement {
    let ripple_id = SharedString::from(format!("stage-ripple-{}", ripple.id));
    let start = ripple.start_norm;
    let end = ripple.end_norm;
    let is_swipe = ripple.is_swipe;
    let coral = p.coral;
    let ring_stroke = p.text_primary;

    div()
        .absolute()
        .inset_0()
        .with_animation(ripple_id, ripple_animation(), move |container, delta| {
            container.child(
                canvas(
                    |_, _, _| (),
                    move |bounds: Bounds<Pixels>, _, window, _| {
                        let w = f32::from(bounds.size.width);
                        let h = f32::from(bounds.size.height);
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        if w <= 2.0 || h <= 2.0 || delta >= 0.995 {
                            return;
                        }

                        let alpha = (1.0 - delta).clamp(0.0, 1.0);
                        let cx = ox + end.0 * w;
                        let cy = oy + end.1 * h;

                        if is_swipe {
                            let sx = ox + start.0 * w;
                            let sy = oy + start.1 * h;
                            let mut builder = PathBuilder::stroke(px(2.0));
                            builder.move_to(point(px(sx), px(sy)));
                            builder.line_to(point(px(cx), px(cy)));
                            if let Ok(path) = builder.build() {
                                window.paint_path(path, coral.opacity(alpha * 0.85));
                            }
                            let origin_r = 3.0 * (1.0 - 0.35 * delta);
                            window.paint_quad(quad(
                                Bounds {
                                    origin: point(px(sx - origin_r), px(sy - origin_r)),
                                    size: size(px(origin_r * 2.0), px(origin_r * 2.0)),
                                },
                                Corners::all(px(origin_r)),
                                coral.opacity(alpha * 0.7),
                                Edges::all(px(0.0)),
                                ZydraColors::transparent(),
                                BorderStyle::Solid,
                            ));
                        }

                        // Outer expanding concentric coral ring
                        let outer_r = 8.0 + 34.0 * delta;
                        window.paint_quad(quad(
                            Bounds {
                                origin: point(px(cx - outer_r), px(cy - outer_r)),
                                size: size(px(outer_r * 2.0), px(outer_r * 2.0)),
                            },
                            Corners::all(px(outer_r)),
                            coral.opacity(alpha * 0.14),
                            Edges::all(px(1.5)),
                            coral.opacity(alpha * 0.85),
                            BorderStyle::Solid,
                        ));

                        // Secondary inner pulse ring
                        let mid_r = 4.0 + 16.0 * delta;
                        window.paint_quad(quad(
                            Bounds {
                                origin: point(px(cx - mid_r), px(cy - mid_r)),
                                size: size(px(mid_r * 2.0), px(mid_r * 2.0)),
                            },
                            Corners::all(px(mid_r)),
                            ZydraColors::transparent(),
                            Edges::all(px(1.0)),
                            ring_stroke.opacity(alpha * 0.45),
                            BorderStyle::Solid,
                        ));

                        // Crisp center tactile dot
                        let inner_r = 3.5 * (1.0 - 0.45 * delta);
                        window.paint_quad(quad(
                            Bounds {
                                origin: point(px(cx - inner_r), px(cy - inner_r)),
                                size: size(px(inner_r * 2.0), px(inner_r * 2.0)),
                            },
                            Corners::all(px(inner_r)),
                            coral.opacity(alpha * 0.95),
                            Edges::all(px(0.0)),
                            ZydraColors::transparent(),
                            BorderStyle::Solid,
                        ));
                    },
                )
                .w_full()
                .h_full(),
            )
        })
        .into_any_element()
}

/// Convert GPUI layout `Bounds<Pixels>` into a plain `ViewportRect`.
pub fn bounds_to_viewport_rect(bounds: Bounds<Pixels>) -> ViewportRect {
    ViewportRect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
    }
}
