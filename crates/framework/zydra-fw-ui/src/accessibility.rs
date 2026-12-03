//! Accessibility / `uiautomator dump` export converting [`ViewNode`] trees to [`UiNode`].

use crate::layout::compute_launcher_tile_rects;
use crate::style::Visibility;
use crate::view::{ViewNode, WidgetKind};
use zydra_types::UiNode;

fn format_resource_id(package: &str, view_id: &str) -> String {
    if view_id.is_empty() {
        String::new()
    } else if view_id.contains(":id/") {
        view_id.to_string()
    } else {
        format!("{package}:id/{view_id}")
    }
}

/// Convert a laid-out [`ViewNode`] hierarchy into a [`UiNode`] suitable for `uiautomator dump`.
pub fn dump_node_tree(node: &ViewNode, package: &str, index: usize) -> UiNode {
    let mut children = Vec::new();
    let mut child_idx = 0usize;

    for child in &node.children {
        if child.style.visibility == Visibility::Gone {
            continue;
        }
        children.push(dump_node_tree(child, package, child_idx));
        child_idx += 1;
    }

    // Materialize clickable accessibility nodes for each Mini-Launcher app tile so
    // ADB `uiautomator dump` and MCP automation agents can locate & tap apps by label!
    if let WidgetKind::MiniLauncherGrid { apps, columns, .. } = &node.kind {
        let tile_rects = compute_launcher_tile_rects(
            node.bounds,
            node.style.padding,
            node.style.gap,
            *columns,
            apps.len(),
        );
        for (app, tile_bounds) in apps.iter().zip(tile_rects) {
            let safe_id = app.package_name.replace('.', "_");
            children.push(UiNode {
                index: child_idx,
                class_name: "android.widget.TextView".to_string(),
                package: package.to_string(),
                resource_id: format!("{package}:id/app_{safe_id}"),
                text: app.label.clone(),
                content_desc: format!("Launch {} ({})", app.label, app.package_name),
                bounds: tile_bounds,
                clickable: true,
                enabled: true,
                focused: false,
                scrollable: false,
                checked: false,
                children: Vec::new(),
            });
            child_idx += 1;
        }
    }

    let content_desc = if !node.content_desc.is_empty() {
        node.content_desc.clone()
    } else if let WidgetKind::EditText { hint, .. } = &node.kind {
        hint.clone()
    } else {
        String::new()
    };

    UiNode {
        index,
        class_name: node.android_class_name().to_string(),
        package: package.to_string(),
        resource_id: format_resource_id(package, &node.id),
        text: node.text().to_string(),
        content_desc,
        bounds: node.bounds,
        clickable: node.clickable,
        enabled: node.enabled,
        focused: node.focused,
        scrollable: node.is_scrollable(),
        checked: node.checked,
        children,
    }
}
