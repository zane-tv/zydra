//! 2D Canvas paint pass emitting [`zydra_abi::DrawCommand`] lists and built-in Mini-Launcher UI.

use crate::layout::compute_launcher_tile_rects;
use crate::style::{EdgeInsets, LayoutSize, Orientation, TextAlign, ThemePalette, Visibility};
use crate::view::{DecodedBitmap, ViewNode, WidgetKind};
use std::collections::HashMap;
use std::sync::Arc;
use zydra_abi::DrawCommand;
use zydra_fw_core::MiniLauncherState;
use zydra_types::{ColorRgba, DeviceIdentity, Point, Rect};

/// Render a laid-out [`ViewNode`] hierarchy into a [`Vec<DrawCommand>`].
pub fn render_node_to_commands(root: &ViewNode) -> Vec<DrawCommand> {
    let mut commands = Vec::with_capacity(64);
    let clear_color = root
        .style
        .background
        .unwrap_or_else(|| ThemePalette::android14_dark().background);
    commands.push(DrawCommand::Clear { color: clear_color });
    paint_node(root, &mut commands, true);
    commands
}

fn paint_box(node: &ViewNode, commands: &mut Vec<DrawCommand>, is_root: bool) {
    let rect = node.bounds;
    if rect.width() <= 0 || rect.height() <= 0 {
        return;
    }

    let bg = if is_root { None } else { node.style.background };
    let stroke = node
        .style
        .border_color
        .filter(|_| node.style.border_width > 0.0)
        .map(|c| (c, node.style.border_width));

    if bg.is_none() && stroke.is_none() {
        return;
    }

    if node.style.corner_radius > 0.0 {
        commands.push(DrawCommand::RoundRect {
            rect,
            radius: node.style.corner_radius,
            fill: bg,
            stroke,
        });
    } else {
        if let Some(color) = bg {
            commands.push(DrawCommand::FillRect { rect, color });
        }
        if let Some((color, stroke_width)) = stroke {
            commands.push(DrawCommand::StrokeRect {
                rect,
                color,
                stroke_width,
            });
        }
    }
}

fn estimate_text_x(rect: Rect, padding: EdgeInsets, text: &str, font_size: f32, align: TextAlign) -> f32 {
    let approx_w = (text.chars().count() as f32) * font_size * 0.54;
    let inner_left = (rect.left + padding.left) as f32;
    let inner_w = (rect.width() - padding.horizontal()).max(0) as f32;
    match align {
        TextAlign::Start => inner_left,
        TextAlign::Center => inner_left + ((inner_w - approx_w) * 0.5).max(0.0),
        TextAlign::End => inner_left + (inner_w - approx_w).max(0.0),
    }
}

fn paint_node(node: &ViewNode, commands: &mut Vec<DrawCommand>, is_root: bool) {
    if node.style.visibility != Visibility::Visible {
        return;
    }

    let palette = ThemePalette::android14_dark();
    let rect = node.bounds;

    match &node.kind {
        WidgetKind::FrameLayout | WidgetKind::LinearLayout { .. } => {
            paint_box(node, commands, is_root);
            for child in &node.children {
                paint_node(child, commands, false);
            }
        }
        WidgetKind::ScrollView {
            scroll_y,
            content_height,
        } => {
            paint_box(node, commands, is_root);
            commands.push(DrawCommand::Save);
            commands.push(DrawCommand::ClipRect { rect });
            for child in &node.children {
                paint_node(child, commands, false);
            }
            // Subtle Android-14 scrollbar indicator when content overflows viewport.
            if *content_height > rect.height() && rect.height() > 0 {
                let ratio = (rect.height() as f32) / (*content_height as f32);
                let thumb_h = ((rect.height() as f32) * ratio).max(48.0) as i32;
                let max_scroll = (*content_height - rect.height()).max(1);
                let track_travel = (rect.height() - thumb_h - 16).max(0);
                let thumb_y = rect.top
                    + 8
                    + (((*scroll_y as f32) / (max_scroll as f32)) * (track_travel as f32)) as i32;
                let thumb_rect = Rect::new(rect.right - 10, thumb_y, rect.right - 4, thumb_y + thumb_h);
                commands.push(DrawCommand::RoundRect {
                    rect: thumb_rect,
                    radius: 3.0,
                    fill: Some(ColorRgba::rgba(168, 199, 250, 128)),
                    stroke: None,
                });
            }
            commands.push(DrawCommand::Restore);
        }
        WidgetKind::TextView { text, align } => {
            paint_box(node, commands, is_root);
            if !text.is_empty() {
                let x = estimate_text_x(rect, node.style.padding, text, node.style.font_size, *align);
                let y = (rect.top + node.style.padding.top) as f32;
                commands.push(DrawCommand::Text {
                    text: text.clone(),
                    x,
                    y,
                    font_size: node.style.font_size,
                    color: node.style.text_color,
                    bold: node.style.bold,
                });
            }
        }
        WidgetKind::Button { text, pressed } => {
            let fill = node.style.background.map(|bg| {
                if *pressed {
                    palette.primary_pressed
                } else if !node.enabled {
                    palette.surface_variant
                } else {
                    bg
                }
            });
            let stroke = node
                .style
                .border_color
                .filter(|_| node.style.border_width > 0.0)
                .map(|c| (c, node.style.border_width));
            commands.push(DrawCommand::RoundRect {
                rect,
                radius: node.style.corner_radius.max(12.0),
                fill,
                stroke,
            });
            let x = estimate_text_x(
                rect,
                node.style.padding,
                text,
                node.style.font_size,
                TextAlign::Center,
            );
            let y = (rect.top as f32) + ((rect.height() as f32) - node.style.font_size * 1.2) * 0.5;
            commands.push(DrawCommand::Text {
                text: text.clone(),
                x,
                y,
                font_size: node.style.font_size,
                color: node.style.text_color,
                bold: node.style.bold,
            });
        }
        WidgetKind::EditText {
            text,
            hint,
            cursor_pos,
        } => {
            let border = if node.focused {
                Some((palette.outline_focused, 3.0))
            } else {
                node.style
                    .border_color
                    .map(|c| (c, node.style.border_width.max(1.5)))
            };
            commands.push(DrawCommand::RoundRect {
                rect,
                radius: node.style.corner_radius.max(16.0),
                fill: node.style.background,
                stroke: border,
            });
            let (display_text, color) = if text.is_empty() {
                (hint.as_str(), palette.on_surface_muted)
            } else {
                (text.as_str(), node.style.text_color)
            };
            let text_x = (rect.left + node.style.padding.left) as f32;
            let text_y =
                (rect.top as f32) + ((rect.height() as f32) - node.style.font_size * 1.2) * 0.5;
            if !display_text.is_empty() {
                commands.push(DrawCommand::Text {
                    text: display_text.to_string(),
                    x: text_x,
                    y: text_y,
                    font_size: node.style.font_size,
                    color,
                    bold: false,
                });
            }
            if node.focused {
                let caret_offset = ((*cursor_pos).min(text.chars().count()) as f32)
                    * node.style.font_size
                    * 0.54;
                let caret_x = (text_x + caret_offset).min((rect.right - node.style.padding.right) as f32);
                commands.push(DrawCommand::Line {
                    from: Point {
                        x: caret_x,
                        y: (rect.top + node.style.padding.top) as f32,
                    },
                    to: Point {
                        x: caret_x,
                        y: (rect.bottom - node.style.padding.bottom) as f32,
                    },
                    color: palette.primary,
                    stroke_width: 2.5,
                });
            }
        }
        WidgetKind::CheckBox { text } => {
            paint_box(node, commands, is_root);
            let box_size = 44.min((rect.height() - 12).max(20));
            let bx = rect.left + node.style.padding.left;
            let by = rect.top + (rect.height() - box_size) / 2;
            let box_rect = Rect::new(bx, by, bx + box_size, by + box_size);
            if node.checked {
                commands.push(DrawCommand::RoundRect {
                    rect: box_rect,
                    radius: 10.0,
                    fill: Some(palette.primary),
                    stroke: None,
                });
                commands.push(DrawCommand::Line {
                    from: Point {
                        x: bx as f32 + box_size as f32 * 0.24,
                        y: by as f32 + box_size as f32 * 0.52,
                    },
                    to: Point {
                        x: bx as f32 + box_size as f32 * 0.44,
                        y: by as f32 + box_size as f32 * 0.72,
                    },
                    color: palette.on_primary,
                    stroke_width: 4.0,
                });
                commands.push(DrawCommand::Line {
                    from: Point {
                        x: bx as f32 + box_size as f32 * 0.44,
                        y: by as f32 + box_size as f32 * 0.72,
                    },
                    to: Point {
                        x: bx as f32 + box_size as f32 * 0.78,
                        y: by as f32 + box_size as f32 * 0.30,
                    },
                    color: palette.on_primary,
                    stroke_width: 4.0,
                });
            } else {
                commands.push(DrawCommand::RoundRect {
                    rect: box_rect,
                    radius: 10.0,
                    fill: Some(palette.surface_container),
                    stroke: Some((palette.outline, 2.5)),
                });
            }
            if !text.is_empty() {
                let text_x = (box_rect.right + 18) as f32;
                let text_y =
                    (rect.top as f32) + ((rect.height() as f32) - node.style.font_size * 1.2) * 0.5;
                commands.push(DrawCommand::Text {
                    text: text.clone(),
                    x: text_x,
                    y: text_y,
                    font_size: node.style.font_size,
                    color: node.style.text_color,
                    bold: node.style.bold,
                });
            }
        }
        WidgetKind::ProgressBar { progress, max } => {
            let track_h = rect.height().clamp(8, 24);
            let ty = rect.top + (rect.height() - track_h) / 2;
            let track_rect = Rect::new(rect.left, ty, rect.right, ty + track_h);
            let radius = (track_h as f32) * 0.5;
            commands.push(DrawCommand::RoundRect {
                rect: track_rect,
                radius,
                fill: Some(node.style.background.unwrap_or(palette.surface_variant)),
                stroke: None,
            });
            let ratio = ((*progress as f32) / ((*max).max(1) as f32)).clamp(0.0, 1.0);
            let fill_w = ((track_rect.width() as f32) * ratio).round() as i32;
            if fill_w > 0 {
                commands.push(DrawCommand::RoundRect {
                    rect: Rect::new(track_rect.left, ty, track_rect.left + fill_w, ty + track_h),
                    radius,
                    fill: Some(node.style.text_color),
                    stroke: None,
                });
            }
        }
        WidgetKind::ImageView {
            tint,
            placeholder_label,
            bitmap,
        } => {
            paint_box(node, commands, is_root);
            if let Some(bmp) = bitmap {
                let inner_l = rect.left + node.style.padding.left;
                let inner_t = rect.top + node.style.padding.top;
                let inner_w = (rect.width() - node.style.padding.horizontal()).max(1);
                let inner_h = (rect.height() - node.style.padding.vertical()).max(1);
                let fit_rect = fit_aspect_rect(inner_l, inner_t, inner_w, inner_h, bmp.width, bmp.height);
                commands.push(DrawCommand::Image {
                    rect: fit_rect,
                    width: bmp.width,
                    height: bmp.height,
                    rgba: bmp.rgba.clone(),
                    corner_radius: node.style.corner_radius,
                });
            } else {
                let cx = (rect.left + rect.right) as f32 * 0.5;
                let cy = (rect.top + rect.bottom) as f32 * 0.5;
                let radius = (rect.width().min(rect.height()) as f32 * 0.24).max(8.0);
                commands.push(DrawCommand::Circle {
                    center: Point { x: cx, y: cy },
                    radius,
                    color: tint.unwrap_or(palette.primary),
                });
                if let Some(label) = placeholder_label {
                    commands.push(DrawCommand::Text {
                        text: label.clone(),
                        x: (rect.left + 12) as f32,
                        y: (rect.bottom - 36) as f32,
                        font_size: 20.0,
                        color: palette.on_surface_muted,
                        bold: false,
                    });
                }
            }
        }
        WidgetKind::WebViewPlaceholder {
            url,
            title,
            loading_progress,
        } => {
            paint_box(node, commands, is_root);
            let bar_h = 72.min(rect.height().max(0));
            let bar_rect = Rect::new(rect.left, rect.top, rect.right, rect.top + bar_h);
            commands.push(DrawCommand::FillRect {
                rect: bar_rect,
                color: palette.surface_container,
            });
            let label = if title.is_empty() { url } else { title };
            commands.push(DrawCommand::Text {
                text: format!("WebView  {label}"),
                x: (bar_rect.left + 20) as f32,
                y: (bar_rect.top as f32) + ((bar_h as f32) - 28.0) * 0.5,
                font_size: 24.0,
                color: palette.on_surface,
                bold: true,
            });
            if *loading_progress < 1.0 {
                let prog_w = ((rect.width() as f32) * loading_progress.clamp(0.0, 1.0)) as i32;
                commands.push(DrawCommand::FillRect {
                    rect: Rect::new(rect.left, bar_rect.bottom - 4, rect.left + prog_w, bar_rect.bottom),
                    color: palette.primary,
                });
            }
        }
        WidgetKind::MiniLauncherGrid {
            apps,
            columns,
            icons,
        } => {
            paint_box(node, commands, is_root);
            if apps.is_empty() {
                commands.push(DrawCommand::Text {
                    text: "No apps installed — drop an APK or click Install APK".to_string(),
                    x: (rect.left + node.style.padding.left) as f32,
                    y: (rect.top + node.style.padding.top + 24) as f32,
                    font_size: 26.0,
                    color: palette.on_surface_muted,
                    bold: false,
                });
                return;
            }

            let tile_rects = compute_launcher_tile_rects(
                rect,
                node.style.padding,
                node.style.gap,
                *columns,
                apps.len(),
            );
            for (app, tile) in apps.iter().zip(tile_rects.into_iter()) {
                // Crisp rounded app card surface
                commands.push(DrawCommand::RoundRect {
                    rect: tile,
                    radius: 28.0,
                    fill: Some(palette.surface_container),
                    stroke: Some((palette.outline, 1.0)),
                });

                // Adaptive Material You squircle icon badge centered in upper tile
                let icon_size = 112.min((tile.width() - 24).max(48));
                let icon_left = tile.left + (tile.width() - icon_size) / 2;
                let icon_top = tile.top + 22;
                let icon_rect = Rect::new(
                    icon_left,
                    icon_top,
                    icon_left + icon_size,
                    icon_top + icon_size,
                );

                if let Some(bmp) = icons.get(&app.package_name) {
                    commands.push(DrawCommand::RoundRect {
                        rect: icon_rect,
                        radius: 28.0,
                        fill: Some(palette.surface_variant),
                        stroke: Some((palette.outline, 1.0)),
                    });
                    commands.push(DrawCommand::Image {
                        rect: icon_rect,
                        width: bmp.width,
                        height: bmp.height,
                        rgba: bmp.rgba.clone(),
                        corner_radius: 28.0,
                    });
                } else {
                    commands.push(DrawCommand::RoundRect {
                        rect: icon_rect,
                        radius: 30.0,
                        fill: Some(app.icon_color),
                        stroke: None,
                    });

                    // Centered monogram inside the squircle icon
                    let mono_size = 40.0;
                    let mono_x = estimate_text_x(
                        icon_rect,
                        EdgeInsets::zero(),
                        &app.monogram,
                        mono_size,
                        TextAlign::Center,
                    );
                    let mono_y =
                        (icon_rect.top as f32) + ((icon_size as f32) - mono_size * 1.15) * 0.5;
                    commands.push(DrawCommand::Text {
                        text: app.monogram.clone(),
                        x: mono_x,
                        y: mono_y,
                        font_size: mono_size,
                        color: ColorRgba::from_argb(0xFF_FF_FF_FF),
                        bold: true,
                    });
                }

                // Truncated crisp app label underneath icon
                let label: String = if app.label.chars().count() > 14 {
                    format!("{}...", app.label.chars().take(11).collect::<String>())
                } else {
                    app.label.clone()
                };
                let label_size = 24.0;
                let label_x = estimate_text_x(
                    tile,
                    EdgeInsets::symmetric(8, 0),
                    &label,
                    label_size,
                    TextAlign::Center,
                );
                commands.push(DrawCommand::Text {
                    text: label,
                    x: label_x,
                    y: (icon_rect.bottom + 18) as f32,
                    font_size: label_size,
                    color: palette.on_surface,
                    bold: false,
                });
            }
        }
    }
}

fn fit_aspect_rect(left: i32, top: i32, avail_w: i32, avail_h: i32, img_w: u32, img_h: u32) -> Rect {
    let aw = avail_w.max(1) as f32;
    let ah = avail_h.max(1) as f32;
    let iw = img_w.max(1) as f32;
    let ih = img_h.max(1) as f32;
    let scale = (aw / iw).min(ah / ih);
    let dw = (iw * scale).round().max(1.0) as i32;
    let dh = (ih * scale).round().max(1.0) as i32;
    let ox = left + (avail_w - dw) / 2;
    let oy = top + (avail_h - dh) / 2;
    Rect::new(ox, oy, ox + dw, oy + dh)
}

/// Build Zydra's crisp built-in Android 14 Mini-Launcher view tree ready for layout & rendering.
pub fn build_mini_launcher_root(
    state: &MiniLauncherState,
    identity: &DeviceIdentity,
) -> ViewNode {
    build_mini_launcher_root_with_icons(state, identity, HashMap::new())
}

/// Build Zydra's Android 14 Mini-Launcher view tree with real decoded APK launcher icons.
pub fn build_mini_launcher_root_with_icons(
    state: &MiniLauncherState,
    identity: &DeviceIdentity,
    icons: HashMap<String, Arc<DecodedBitmap>>,
) -> ViewNode {
    let palette = ThemePalette::android14_dark();
    let visible_apps: Vec<_> = state.filtered_apps().into_iter().cloned().collect();
    let app_count = visible_apps.len();

    let status_bar = ViewNode::linear_layout("status_bar", Orientation::Horizontal)
        .with_size(LayoutSize::MatchParent, LayoutSize::Exact(84))
        .with_padding(EdgeInsets::symmetric(36, 20))
        .with_background(palette.surface)
        .with_child(
            ViewNode::text_view("status_brand", "ZYDRA  •  Android 14")
                .with_size(LayoutSize::WrapContent, LayoutSize::WrapContent)
                .with_weight(1.0)
                .with_font_size(26.0)
                .with_bold(true)
                .with_text_color(palette.on_surface),
        )
        .with_child(
            ViewNode::text_view(
                "status_device",
                format!("{}  API {}", identity.model, identity.sdk_int),
            )
            .with_font_size(24.0)
            .with_text_color(palette.on_surface_muted),
        );

    let header_card = ViewNode::linear_layout("launcher_header", Orientation::Vertical)
        .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
        .with_margin(EdgeInsets::symmetric(28, 20))
        .with_padding(EdgeInsets::symmetric(28, 24))
        .with_gap(10)
        .with_background(palette.surface_container)
        .with_border(palette.outline, 1.0)
        .with_corner_radius(28.0)
        .with_child(
            ViewNode::text_view("launcher_title", "Mini Launcher")
                .with_font_size(40.0)
                .with_bold(true)
                .with_text_color(palette.on_surface),
        )
        .with_child(
            ViewNode::text_view(
                "launcher_subtitle",
                format!(
                    "{app_count} installed {}  •  {}",
                    if app_count == 1 { "app" } else { "apps" },
                    identity.abi
                ),
            )
            .with_font_size(26.0)
            .with_text_color(palette.on_surface_muted),
        );

    let search_bar = ViewNode::edit_text("launcher_search", "Search installed apps...")
        .with_text(state.search_query())
        .with_size(LayoutSize::MatchParent, LayoutSize::Exact(100))
        .with_margin(EdgeInsets::symmetric(28, 8))
        .with_content_desc("Search installed apps");

    let app_grid = ViewNode::mini_launcher_grid("launcher_app_grid", visible_apps)
        .with_columns(4)
        .with_icons(icons);

    let scroll = ViewNode::scroll_view("launcher_scroll")
        .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
        .with_weight(1.0)
        .with_child(app_grid);

    let nav_bar = ViewNode::linear_layout("nav_bar", Orientation::Horizontal)
        .with_size(LayoutSize::MatchParent, LayoutSize::Exact(120))
        .with_padding(EdgeInsets::symmetric(48, 18))
        .with_gap(28)
        .with_background(palette.surface)
        .with_child(
            ViewNode::button("nav_back", "Back")
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(84))
                .with_weight(1.0)
                .with_background(palette.surface_container)
                .with_text_color(palette.on_surface)
                .with_tag("system:back"),
        )
        .with_child(
            ViewNode::button("nav_home", "Home")
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(84))
                .with_weight(1.0)
                .with_background(palette.accent_pill)
                .with_text_color(palette.primary)
                .with_tag("system:home"),
        )
        .with_child(
            ViewNode::button("nav_recents", "Recents")
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(84))
                .with_weight(1.0)
                .with_background(palette.surface_container)
                .with_text_color(palette.on_surface)
                .with_tag("system:recents"),
        );

    let column = ViewNode::linear_layout("launcher_root", Orientation::Vertical)
        .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
        .with_background(palette.background)
        .with_child(status_bar)
        .with_child(header_card)
        .with_child(search_bar)
        .with_child(scroll)
        .with_child(nav_bar);

    ViewNode::frame_layout("android:id/content")
        .with_background(palette.background)
        .with_child(column)
}
