//! Measure & Layout engine computing exact [`Rect`] bounds for every [`ViewNode`].

use crate::style::{EdgeInsets, LayoutSize, Orientation, Visibility};
use crate::view::{ViewNode, WidgetKind};
use zydra_types::Rect;

const LAUNCHER_TILE_HEIGHT: i32 = 220;

/// Compute exact bounding rectangles for each app tile inside a [`WidgetKind::MiniLauncherGrid`].
pub fn compute_launcher_tile_rects(
    bounds: Rect,
    padding: EdgeInsets,
    gap: i32,
    columns: usize,
    app_count: usize,
) -> Vec<Rect> {
    if app_count == 0 {
        return Vec::new();
    }
    let cols = columns.max(1) as i32;
    let inner_left = bounds.left + padding.left;
    let inner_top = bounds.top + padding.top;
    let inner_w = (bounds.width() - padding.horizontal()).max(cols);
    let total_gap_w = gap * (cols - 1);
    let cell_w = ((inner_w - total_gap_w) / cols).max(48);
    let cell_h = LAUNCHER_TILE_HEIGHT;

    let mut rects = Vec::with_capacity(app_count);
    for idx in 0..app_count {
        let row = (idx as i32) / cols;
        let col = (idx as i32) % cols;
        let left = inner_left + col * (cell_w + gap);
        let top = inner_top + row * (cell_h + gap);
        rects.push(Rect::new(left, top, left + cell_w, top + cell_h));
    }
    rects
}

fn estimate_text_size(text: &str, font_size: f32, max_w: i32) -> (i32, i32) {
    let char_w = (font_size * 0.56).max(6.0);
    let line_h = (font_size * 1.35).ceil() as i32;
    let mut widest = 0i32;
    let mut lines = 0i32;

    for raw_line in text.split('\n') {
        let len = raw_line.chars().count() as f32;
        let line_px = (len * char_w).ceil() as i32;
        if max_w > 0 && line_px > max_w {
            let chars_per_line = ((max_w as f32) / char_w).floor().max(1.0) as i32;
            let wrapped = ((raw_line.chars().count() as i32) + chars_per_line - 1) / chars_per_line;
            lines += wrapped.max(1);
            widest = max_w;
        } else {
            lines += 1;
            widest = widest.max(line_px);
        }
    }

    (widest.max(16), (lines.max(1) * line_h).max(line_h))
}

/// Measure intrinsic `(width, height)` of `node` inside an available `(avail_w, avail_h)` budget.
fn measure_node(node: &ViewNode, avail_w: i32, avail_h: i32) -> (i32, i32) {
    if node.style.visibility == Visibility::Gone {
        return (0, 0);
    }

    let pad = node.style.padding;
    let max_content_w = (avail_w - pad.horizontal()).max(0);
    let max_content_h = (avail_h - pad.vertical()).max(0);

    let (intrinsic_w, intrinsic_h) = match &node.kind {
        WidgetKind::TextView { text, .. } => {
            let (tw, th) = estimate_text_size(text, node.style.font_size, max_content_w);
            (tw + pad.horizontal(), th + pad.vertical())
        }
        WidgetKind::Button { text, .. } => {
            let (tw, th) = estimate_text_size(text, node.style.font_size, max_content_w);
            let w = (tw + pad.horizontal()).max(140);
            let h = (th + pad.vertical()).max(88);
            (w, h)
        }
        WidgetKind::EditText { text, hint, .. } => {
            let sample = if text.is_empty() { hint } else { text };
            let (tw, th) = estimate_text_size(sample, node.style.font_size, max_content_w);
            let w = (tw + pad.horizontal()).max(220);
            let h = (th + pad.vertical()).max(96);
            (w, h)
        }
        WidgetKind::CheckBox { text } => {
            let (tw, th) = estimate_text_size(text, node.style.font_size, (max_content_w - 64).max(0));
            let w = (tw + 64 + pad.horizontal()).max(120);
            let h = (th.max(48) + pad.vertical()).max(68);
            (w, h)
        }
        WidgetKind::ProgressBar { .. } => (avail_w.clamp(120, 540), 24 + pad.vertical()),
        WidgetKind::ImageView { bitmap, .. } => {
            if let Some(bmp) = bitmap {
                let bw = (bmp.width as i32).clamp(48, 480);
                let bh = (bmp.height as i32).clamp(48, 480);
                (bw + pad.horizontal(), bh + pad.vertical())
            } else {
                (160 + pad.horizontal(), 160 + pad.vertical())
            }
        }
        WidgetKind::WebViewPlaceholder { .. } => (avail_w.max(320), avail_h.max(360)),
        WidgetKind::MiniLauncherGrid { apps, columns, .. } => {
            let cols = (*columns).max(1);
            let rows = if apps.is_empty() {
                1
            } else {
                apps.len().div_ceil(cols)
            };
            let h = if apps.is_empty() {
                200 + pad.vertical()
            } else {
                (rows as i32) * LAUNCHER_TILE_HEIGHT
                    + ((rows as i32 - 1).max(0) * node.style.gap)
                    + pad.vertical()
            };
            (avail_w.max(320), h)
        }
        WidgetKind::FrameLayout => {
            let mut max_w = 0;
            let mut max_h = 0;
            for child in &node.children {
                if child.style.visibility == Visibility::Gone {
                    continue;
                }
                let cm = child.style.margin;
                let (cw, ch) = measure_node(
                    child,
                    (max_content_w - cm.horizontal()).max(0),
                    (max_content_h - cm.vertical()).max(0),
                );
                max_w = max_w.max(cw + cm.horizontal());
                max_h = max_h.max(ch + cm.vertical());
            }
            (max_w + pad.horizontal(), max_h + pad.vertical())
        }
        WidgetKind::ScrollView { .. } => {
            let mut max_w = 0;
            let mut total_h = 0;
            for child in &node.children {
                if child.style.visibility == Visibility::Gone {
                    continue;
                }
                let cm = child.style.margin;
                let (cw, ch) = measure_node(child, (max_content_w - cm.horizontal()).max(0), i32::MAX / 4);
                max_w = max_w.max(cw + cm.horizontal());
                total_h += ch + cm.vertical();
            }
            (
                max_w + pad.horizontal(),
                (total_h + pad.vertical()).min(avail_h.max(0)),
            )
        }
        WidgetKind::LinearLayout { orientation } => {
            let visible: Vec<&ViewNode> = node
                .children
                .iter()
                .filter(|c| c.style.visibility != Visibility::Gone)
                .collect();
            let gap_total = node.style.gap * (visible.len().saturating_sub(1) as i32);

            match orientation {
                Orientation::Vertical => {
                    let mut max_w = 0;
                    let mut total_h = gap_total;
                    for child in visible {
                        let cm = child.style.margin;
                        let (cw, ch) = measure_node(
                            child,
                            (max_content_w - cm.horizontal()).max(0),
                            (max_content_h - cm.vertical()).max(0),
                        );
                        max_w = max_w.max(cw + cm.horizontal());
                        total_h += ch + cm.vertical();
                    }
                    (max_w + pad.horizontal(), total_h + pad.vertical())
                }
                Orientation::Horizontal => {
                    let mut total_w = gap_total;
                    let mut max_h = 0;
                    for child in visible {
                        let cm = child.style.margin;
                        let (cw, ch) = measure_node(
                            child,
                            (max_content_w - cm.horizontal()).max(0),
                            (max_content_h - cm.vertical()).max(0),
                        );
                        total_w += cw + cm.horizontal();
                        max_h = max_h.max(ch + cm.vertical());
                    }
                    (total_w + pad.horizontal(), max_h + pad.vertical())
                }
            }
        }
    };

    let resolved_w = match node.style.width {
        LayoutSize::MatchParent => avail_w.max(0),
        LayoutSize::Exact(px) => px.max(0),
        LayoutSize::WrapContent => intrinsic_w.min(avail_w.max(intrinsic_w)),
    };
    let resolved_h = match node.style.height {
        LayoutSize::MatchParent => avail_h.max(0),
        LayoutSize::Exact(px) => px.max(0),
        LayoutSize::WrapContent => intrinsic_h,
    };

    (resolved_w, resolved_h)
}

/// Lay out a root [`ViewNode`] within `(0, 0, width, height)`.
pub fn measure_and_layout_root(root: &mut ViewNode, width: i32, height: i32) {
    let w = width.max(0);
    let h = height.max(0);
    let root_rect = Rect::new(0, 0, w, h);
    layout_node(root, root_rect);
}

/// Lay out `node` into its assigned `bounds`, recursively computing all descendant `Rect`s.
pub(crate) fn layout_node(node: &mut ViewNode, bounds: Rect) {
    if node.style.visibility == Visibility::Gone {
        node.bounds = Rect::new(0, 0, 0, 0);
        for child in &mut node.children {
            layout_node(child, Rect::new(0, 0, 0, 0));
        }
        return;
    }

    node.bounds = bounds;
    let pad = node.style.padding;
    let inner_left = bounds.left + pad.left;
    let inner_top = bounds.top + pad.top;
    let inner_w = (bounds.width() - pad.horizontal()).max(0);
    let inner_h = (bounds.height() - pad.vertical()).max(0);

    match &mut node.kind {
        WidgetKind::FrameLayout => {
            for child in &mut node.children {
                if child.style.visibility == Visibility::Gone {
                    layout_node(child, Rect::new(0, 0, 0, 0));
                    continue;
                }
                let cm = child.style.margin;
                let avail_w = (inner_w - cm.horizontal()).max(0);
                let avail_h = (inner_h - cm.vertical()).max(0);
                let (cw, ch) = measure_node(child, avail_w, avail_h);
                let cw = cw.min(avail_w);
                let ch = ch.min(avail_h);
                let left = inner_left + cm.left;
                let top = inner_top + cm.top;
                layout_node(child, Rect::new(left, top, left + cw, top + ch));
            }
        }
        WidgetKind::LinearLayout { orientation } => {
            let orientation = *orientation;
            let gap = node.style.gap;
            let visible_indices: Vec<usize> = node
                .children
                .iter()
                .enumerate()
                .filter(|(_, c)| c.style.visibility != Visibility::Gone)
                .map(|(i, _)| i)
                .collect();

            // Zero out Gone children first.
            for child in &mut node.children {
                if child.style.visibility == Visibility::Gone {
                    layout_node(child, Rect::new(0, 0, 0, 0));
                }
            }

            if visible_indices.is_empty() {
                return;
            }

            let total_gaps = gap * (visible_indices.len().saturating_sub(1) as i32);
            let total_weight: f32 = visible_indices
                .iter()
                .map(|&i| node.children[i].style.weight.max(0.0))
                .sum();

            match orientation {
                Orientation::Vertical => {
                    let mut fixed_h = total_gaps;
                    let mut measured: Vec<(usize, i32, i32)> =
                        Vec::with_capacity(visible_indices.len());

                    for &i in &visible_indices {
                        let child = &node.children[i];
                        let cm = child.style.margin;
                        let avail_w = (inner_w - cm.horizontal()).max(0);
                        if child.style.weight > 0.0 {
                            fixed_h += cm.vertical();
                            measured.push((i, avail_w, 0));
                        } else {
                            let (cw, ch) = measure_node(child, avail_w, inner_h);
                            fixed_h += ch + cm.vertical();
                            measured.push((i, cw.min(avail_w), ch));
                        }
                    }

                    let remaining_h = (inner_h - fixed_h).max(0);
                    let mut cursor_y = inner_top;

                    for (pos, (idx, cw, ch)) in measured.into_iter().enumerate() {
                        let child = &mut node.children[idx];
                        let cm = child.style.margin;
                        let avail_w = (inner_w - cm.horizontal()).max(0);
                        let final_h = if child.style.weight > 0.0 && total_weight > 0.0 {
                            ((remaining_h as f32) * (child.style.weight / total_weight)).round()
                                as i32
                        } else {
                            ch
                        };
                        let final_w = match child.style.width {
                            LayoutSize::MatchParent => avail_w,
                            _ => cw.min(avail_w),
                        };
                        let left = inner_left + cm.left;
                        let top = cursor_y + cm.top;
                        layout_node(child, Rect::new(left, top, left + final_w, top + final_h));
                        cursor_y = top + final_h + cm.bottom;
                        if pos + 1 < visible_indices.len() {
                            cursor_y += gap;
                        }
                    }
                }
                Orientation::Horizontal => {
                    let mut fixed_w = total_gaps;
                    let mut measured: Vec<(usize, i32, i32)> =
                        Vec::with_capacity(visible_indices.len());

                    for &i in &visible_indices {
                        let child = &node.children[i];
                        let cm = child.style.margin;
                        let avail_h = (inner_h - cm.vertical()).max(0);
                        if child.style.weight > 0.0 {
                            fixed_w += cm.horizontal();
                            measured.push((i, 0, avail_h));
                        } else {
                            let (cw, ch) = measure_node(child, inner_w, avail_h);
                            fixed_w += cw + cm.horizontal();
                            measured.push((i, cw, ch.min(avail_h)));
                        }
                    }

                    let remaining_w = (inner_w - fixed_w).max(0);
                    let mut cursor_x = inner_left;

                    for (pos, (idx, cw, ch)) in measured.into_iter().enumerate() {
                        let child = &mut node.children[idx];
                        let cm = child.style.margin;
                        let avail_h = (inner_h - cm.vertical()).max(0);
                        let final_w = if child.style.weight > 0.0 && total_weight > 0.0 {
                            ((remaining_w as f32) * (child.style.weight / total_weight)).round()
                                as i32
                        } else {
                            cw
                        };
                        let final_h = match child.style.height {
                            LayoutSize::MatchParent => avail_h,
                            _ => ch.min(avail_h),
                        };
                        let left = cursor_x + cm.left;
                        let top = inner_top + cm.top;
                        layout_node(child, Rect::new(left, top, left + final_w, top + final_h));
                        cursor_x = left + final_w + cm.right;
                        if pos + 1 < visible_indices.len() {
                            cursor_x += gap;
                        }
                    }
                }
            }
        }
        WidgetKind::ScrollView {
            scroll_y,
            content_height,
        } => {
            let mut total_h = 0;
            let mut child_sizes = Vec::with_capacity(node.children.len());
            for child in &node.children {
                if child.style.visibility == Visibility::Gone {
                    child_sizes.push((0, 0));
                    continue;
                }
                let cm = child.style.margin;
                let avail_w = (inner_w - cm.horizontal()).max(0);
                // Measure child unconstrained vertically so ScrollView knows full scrollable height.
                let (cw, ch) = measure_node(child, avail_w, i32::MAX / 4);
                let final_w = match child.style.width {
                    LayoutSize::MatchParent => avail_w,
                    _ => cw.min(avail_w),
                };
                total_h += ch + cm.vertical();
                child_sizes.push((final_w, ch));
            }

            *content_height = total_h + pad.vertical();
            let max_scroll = (*content_height - bounds.height()).max(0);
            *scroll_y = (*scroll_y).clamp(0, max_scroll);
            let applied_scroll = *scroll_y;

            let mut cursor_y = inner_top - applied_scroll;
            for (child, (cw, ch)) in node.children.iter_mut().zip(child_sizes) {
                if child.style.visibility == Visibility::Gone {
                    layout_node(child, Rect::new(0, 0, 0, 0));
                    continue;
                }
                let cm = child.style.margin;
                let left = inner_left + cm.left;
                let top = cursor_y + cm.top;
                layout_node(child, Rect::new(left, top, left + cw, top + ch));
                cursor_y = top + ch + cm.bottom;
            }
        }
        _ => {}
    }
}
