//! Input event hit-testing and dispatch (`Tap`, `Swipe`, `Text`, `Back`, `Home`, `Key`).

use crate::layout::{compute_launcher_tile_rects, layout_node};
use crate::style::Visibility;
use crate::view::{ViewNode, WidgetKind};
use zydra_types::InputEvent;

/// Android keycode constants handled by the clean-room input dispatcher.
pub const KEYCODE_HOME: i32 = 3;
pub const KEYCODE_BACK: i32 = 4;
pub const KEYCODE_DEL: i32 = 67;
pub const KEYCODE_ENTER: i32 = 66;

/// Semantic UI action resulting from dispatching an [`InputEvent`] against a [`ViewNode`] tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiAction {
    Click { view_id: String, text: String },
    LaunchPackage { package_name: String },
    FocusChanged { view_id: String },
    TextChanged { view_id: String, text: String },
    Scrolled { view_id: String, scroll_y: i32 },
    NavigateBack,
    NavigateHome,
    OpenRecents,
    KeyEvent { keycode: i32, down: bool },
    Rotated { degrees: u16 },
}

/// Dispatch an [`InputEvent`] to a laid-out [`ViewNode`] tree.
pub fn dispatch_input_to_node(root: &mut ViewNode, event: &InputEvent) -> Option<UiAction> {
    match event {
        InputEvent::Tap { x, y } => {
            set_button_pressed(root, -1, -1, false);
            handle_tap(root, x.round() as i32, y.round() as i32)
        }
        InputEvent::Swipe { x1, y1, y2, .. } => {
            set_button_pressed(root, -1, -1, false);
            let start_x = x1.round() as i32;
            let start_y = y1.round() as i32;
            // Swiping finger upward (y2 < y1) scrolls viewport downward (positive scroll delta).
            let dy = (y1 - y2).round() as i32;
            handle_scroll(root, start_x, start_y, dy)
        }
        InputEvent::Text { text } => handle_text_input(root, text),
        InputEvent::Back => Some(UiAction::NavigateBack),
        InputEvent::Home => Some(UiAction::NavigateHome),
        InputEvent::Recents => Some(UiAction::OpenRecents),
        InputEvent::Rotate { degrees } => Some(UiAction::Rotated { degrees: *degrees }),
        InputEvent::Key { keycode, down } => handle_key(root, *keycode, *down),
        InputEvent::TouchDown { x, y, .. } => {
            set_button_pressed(root, x.round() as i32, y.round() as i32, true);
            None
        }
        InputEvent::TouchUp { x, y, .. } => {
            set_button_pressed(root, x.round() as i32, y.round() as i32, false);
            handle_tap(root, x.round() as i32, y.round() as i32)
        }
        InputEvent::TouchMove { .. } => None,
    }
}

enum HitOutcome {
    FocusEditText(String),
    LaunchPackage(String),
    Click {
        view_id: String,
        text: String,
        tag: Option<String>,
    },
}

fn find_tap_target(node: &ViewNode, x: i32, y: i32) -> Option<HitOutcome> {
    if node.style.visibility != Visibility::Visible || !node.enabled {
        return None;
    }

    // Clipped containers (`ScrollView`) reject taps outside their viewport bounds.
    if matches!(node.kind, WidgetKind::ScrollView { .. }) && !node.bounds.contains(x, y) {
        return None;
    }

    // Search children in reverse draw order (front-most child wins).
    for child in node.children.iter().rev() {
        if let Some(hit) = find_tap_target(child, x, y) {
            return Some(hit);
        }
    }

    if !node.bounds.contains(x, y) {
        return None;
    }

    match &node.kind {
        WidgetKind::EditText { .. } => Some(HitOutcome::FocusEditText(node.id.clone())),
        WidgetKind::MiniLauncherGrid { apps, columns, .. } => {
            let rects = compute_launcher_tile_rects(
                node.bounds,
                node.style.padding,
                node.style.gap,
                *columns,
                apps.len(),
            );
            for (app, tile_rect) in apps.iter().zip(rects) {
                if tile_rect.contains(x, y) {
                    return Some(HitOutcome::LaunchPackage(app.package_name.clone()));
                }
            }
            None
        }
        WidgetKind::CheckBox { text } => Some(HitOutcome::Click {
            view_id: node.id.clone(),
            text: text.clone(),
            tag: node.tag.clone(),
        }),
        WidgetKind::Button { text, .. } => Some(HitOutcome::Click {
            view_id: node.id.clone(),
            text: text.clone(),
            tag: node.tag.clone(),
        }),
        _ if node.clickable => Some(HitOutcome::Click {
            view_id: node.id.clone(),
            text: node.text().to_string(),
            tag: node.tag.clone(),
        }),
        _ => None,
    }
}

fn handle_tap(root: &mut ViewNode, x: i32, y: i32) -> Option<UiAction> {
    let hit = find_tap_target(root, x, y)?;
    match hit {
        HitOutcome::FocusEditText(view_id) => {
            root.clear_focus_recursive();
            if let Some(target) = root.find_by_id_mut(&view_id) {
                target.focused = true;
            }
            Some(UiAction::FocusChanged { view_id })
        }
        HitOutcome::LaunchPackage(package_name) => {
            root.clear_focus_recursive();
            Some(UiAction::LaunchPackage { package_name })
        }
        HitOutcome::Click { view_id, text, tag } => {
            root.clear_focus_recursive();
            if let Some(target) = root.find_by_id_mut(&view_id) {
                if matches!(target.kind, WidgetKind::CheckBox { .. }) {
                    target.checked = !target.checked;
                }
            }
            match tag.as_deref() {
                Some("system:back") => Some(UiAction::NavigateBack),
                Some("system:home") => Some(UiAction::NavigateHome),
                Some("system:recents") => Some(UiAction::OpenRecents),
                _ => Some(UiAction::Click { view_id, text }),
            }
        }
    }
}

fn handle_scroll(node: &mut ViewNode, x: i32, y: i32, dy: i32) -> Option<UiAction> {
    if node.style.visibility != Visibility::Visible || !node.enabled {
        return None;
    }

    if matches!(node.kind, WidgetKind::ScrollView { .. }) && !node.bounds.contains(x, y) {
        return None;
    }

    // Prefer the deepest nested ScrollView first.
    for child in node.children.iter_mut().rev() {
        if let Some(action) = handle_scroll(child, x, y, dy) {
            return Some(action);
        }
    }

    if !node.bounds.contains(x, y) {
        return None;
    }

    if let WidgetKind::ScrollView {
        ref mut scroll_y,
        content_height,
    } = node.kind
    {
        let max_scroll = (content_height - node.bounds.height()).max(0);
        *scroll_y = (*scroll_y + dy).clamp(0, max_scroll);
        let new_scroll = *scroll_y;
        let bounds = node.bounds;
        layout_node(node, bounds);
        return Some(UiAction::Scrolled {
            view_id: node.id.clone(),
            scroll_y: new_scroll,
        });
    }

    None
}

fn handle_text_input(node: &mut ViewNode, input: &str) -> Option<UiAction> {
    if node.style.visibility != Visibility::Visible || !node.enabled {
        return None;
    }

    if node.focused {
        if let WidgetKind::EditText {
            ref mut text,
            ref mut cursor_pos,
            ..
        } = node.kind
        {
            let mut chars: Vec<char> = text.chars().collect();
            let mut pos = (*cursor_pos).min(chars.len());
            for ch in input.chars() {
                if ch == '\u{8}' || ch == '\u{7f}' {
                    if pos > 0 {
                        pos -= 1;
                        chars.remove(pos);
                    }
                } else {
                    chars.insert(pos, ch);
                    pos += 1;
                }
            }
            *text = chars.into_iter().collect();
            *cursor_pos = pos;
            return Some(UiAction::TextChanged {
                view_id: node.id.clone(),
                text: text.clone(),
            });
        }
    }

    for child in &mut node.children {
        if let Some(action) = handle_text_input(child, input) {
            return Some(action);
        }
    }
    None
}

fn handle_key(root: &mut ViewNode, keycode: i32, down: bool) -> Option<UiAction> {
    if down {
        match keycode {
            KEYCODE_BACK => return Some(UiAction::NavigateBack),
            KEYCODE_HOME => return Some(UiAction::NavigateHome),
            KEYCODE_DEL => {
                if let Some(action) = handle_text_input(root, "\u{8}") {
                    return Some(action);
                }
            }
            _ => {}
        }
    }
    Some(UiAction::KeyEvent { keycode, down })
}

fn set_button_pressed(node: &mut ViewNode, x: i32, y: i32, pressed: bool) {
    if let WidgetKind::Button {
        pressed: ref mut p, ..
    } = node.kind
    {
        *p = pressed && node.bounds.contains(x, y);
    }
    for child in &mut node.children {
        set_button_pressed(child, x, y, pressed);
    }
}
