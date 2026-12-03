//! Clean-room Android 14 View, Layout, Canvas, Input, and Accessibility subsystem for Zydra.
//!
//! Emits [`zydra_abi::DrawCommand`] lists for Zydra's pure-Rust 2D renderer and
//! [`zydra_types::UiNode`] hierarchies compatible with `uiautomator dump` and MCP automation.

pub mod accessibility;
pub mod input;
pub mod layout;
pub mod paint;
pub mod style;
pub mod view;

pub use accessibility::dump_node_tree;
pub use input::{
    dispatch_input_to_node, UiAction, KEYCODE_BACK, KEYCODE_DEL, KEYCODE_ENTER, KEYCODE_HOME,
};
pub use layout::{compute_launcher_tile_rects, measure_and_layout_root};
pub use paint::{
    build_mini_launcher_root, build_mini_launcher_root_with_icons, render_node_to_commands,
};
pub use style::{EdgeInsets, LayoutSize, Orientation, TextAlign, ThemePalette, ViewStyle, Visibility};
pub use view::{DecodedBitmap, ViewNode, WidgetKind};

use std::collections::HashMap;
use std::sync::Arc;
use zydra_abi::DrawCommand;
use zydra_fw_core::MiniLauncherState;
use zydra_types::{DeviceIdentity, InputEvent, UiNode};

/// High-level stateful Android View tree owning a root [`ViewNode`] and viewport dimensions.
#[derive(Debug, Clone)]
pub struct ViewTree {
    pub root: ViewNode,
    pub width: i32,
    pub height: i32,
}

impl ViewTree {
    pub fn new(root: ViewNode, width: i32, height: i32) -> Self {
        let mut tree = Self {
            root,
            width,
            height,
        };
        tree.measure_and_layout(width, height);
        tree
    }

    /// Construct and lay out Zydra's built-in Android 14 Mini-Launcher screen.
    pub fn mini_launcher(
        width: i32,
        height: i32,
        state: &MiniLauncherState,
        identity: &DeviceIdentity,
    ) -> Self {
        let root = build_mini_launcher_root(state, identity);
        Self::new(root, width, height)
    }

    /// Construct and lay out Zydra's Android 14 Mini-Launcher with real decoded APK icons.
    pub fn mini_launcher_with_icons(
        width: i32,
        height: i32,
        state: &MiniLauncherState,
        identity: &DeviceIdentity,
        icons: HashMap<String, Arc<DecodedBitmap>>,
    ) -> Self {
        let root = build_mini_launcher_root_with_icons(state, identity, icons);
        Self::new(root, width, height)
    }

    pub fn measure_and_layout(&mut self, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.root.measure_and_layout(width, height);
    }

    pub fn render_to_commands(&self) -> Vec<DrawCommand> {
        self.root.render_to_commands()
    }

    pub fn dispatch_input(&mut self, event: &InputEvent) -> Option<UiAction> {
        self.root.dispatch_input(event)
    }

    pub fn dump_ui_tree(&self, package: &str) -> UiNode {
        self.root.dump_ui_tree(package)
    }

    pub fn find_by_id(&self, id: &str) -> Option<&ViewNode> {
        self.root.find_by_id(id)
    }

    pub fn find_by_id_mut(&mut self, id: &str) -> Option<&mut ViewNode> {
        self.root.find_by_id_mut(id)
    }

    pub fn focused_view_id(&self) -> Option<&str> {
        self.root.focused_view_id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use zydra_fw_core::{PackageRegistry, MINI_LAUNCHER_PACKAGE};
    use zydra_types::{DeviceIdentity, InstalledPackage, InstanceProfile, Rect};

    fn sample_pkg(pkg: &str, label: &str) -> InstalledPackage {
        let installed_at = InstanceProfile::new("test", PathBuf::from("/tmp")).created_at;
        InstalledPackage {
            package_name: pkg.to_string(),
            label: label.to_string(),
            version_name: "1.0".to_string(),
            version_code: 1,
            main_activity: Some(".MainActivity".to_string()),
            split_apks: Vec::new(),
            has_native_arm64: false,
            install_dir: PathBuf::from(format!("/data/app/{pkg}")),
            size_bytes: 512_000,
            installed_at,
        }
    }

    #[test]
    fn linear_layout_weights_padding_and_gap_compute_exact_bounds() {
        let root = ViewNode::linear_layout("root", Orientation::Vertical)
            .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
            .with_padding(EdgeInsets::all(20))
            .with_gap(10)
            .with_child(
                ViewNode::text_view("header", "Welcome")
                    .with_size(LayoutSize::MatchParent, LayoutSize::Exact(100)),
            )
            .with_child(
                ViewNode::linear_layout("row", Orientation::Horizontal)
                    .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
                    .with_weight(1.0)
                    .with_gap(20)
                    .with_child(
                        ViewNode::button("btn_left", "Cancel")
                            .with_size(LayoutSize::Exact(0), LayoutSize::MatchParent)
                            .with_weight(1.0),
                    )
                    .with_child(
                        ViewNode::button("btn_right", "Confirm")
                            .with_size(LayoutSize::Exact(0), LayoutSize::MatchParent)
                            .with_weight(3.0),
                    ),
            );

        let tree = ViewTree::new(root, 1040, 640);
        // Inner box: x in [20, 1020] (w=1000), y in [20, 620] (h=600)
        assert_eq!(tree.root.bounds, Rect::new(0, 0, 1040, 640));
        assert_eq!(
            tree.find_by_id("header").unwrap().bounds,
            Rect::new(20, 20, 1020, 120)
        );
        // Remaining vertical height = 600 - 100 - 10 = 490 -> row y in [130, 620]
        assert_eq!(
            tree.find_by_id("row").unwrap().bounds,
            Rect::new(20, 130, 1020, 620)
        );
        // Row horizontal remaining = 1000 - 20(gap) = 980 -> 1:3 split => 245 & 735
        assert_eq!(
            tree.find_by_id("btn_left").unwrap().bounds,
            Rect::new(20, 130, 265, 620)
        );
        assert_eq!(
            tree.find_by_id("btn_right").unwrap().bounds,
            Rect::new(285, 130, 1020, 620)
        );
    }

    #[test]
    fn hit_test_button_tap_edit_text_typing_and_scroll_swipe() {
        let mut list = ViewNode::linear_layout("list", Orientation::Vertical)
            .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
            .with_gap(16);
        for i in 0..10 {
            list = list.with_child(
                ViewNode::button(format!("item_{i}"), format!("Row {i}"))
                    .with_size(LayoutSize::MatchParent, LayoutSize::Exact(120)),
            );
        }

        let root = ViewNode::linear_layout("login_root", Orientation::Vertical)
            .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
            .with_padding(EdgeInsets::all(24))
            .with_gap(20)
            .with_child(
                ViewNode::edit_text("input_email", "Email address")
                    .with_size(LayoutSize::MatchParent, LayoutSize::Exact(100)),
            )
            .with_child(
                ViewNode::button("btn_submit", "Sign In")
                    .with_size(LayoutSize::MatchParent, LayoutSize::Exact(100)),
            )
            .with_child(
                ViewNode::scroll_view("items_scroll")
                    .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
                    .with_weight(1.0)
                    .with_child(list),
            );

        let mut tree = ViewTree::new(root, 1080, 900);

        // Tap EditText -> focuses it
        let email_bounds = tree.find_by_id("input_email").unwrap().bounds;
        let focus_action = tree.dispatch_input(&InputEvent::Tap {
            x: (email_bounds.left + 40) as f32,
            y: (email_bounds.top + 40) as f32,
        });
        assert_eq!(
            focus_action,
            Some(UiAction::FocusChanged {
                view_id: "input_email".into()
            })
        );
        assert_eq!(tree.focused_view_id(), Some("input_email"));

        // Type text + backspace into focused EditText
        let typed = tree.dispatch_input(&InputEvent::Text {
            text: "dev@zydra.io!".into(),
        });
        assert_eq!(
            typed,
            Some(UiAction::TextChanged {
                view_id: "input_email".into(),
                text: "dev@zydra.io!".into(),
            })
        );
        let after_del = tree.dispatch_input(&InputEvent::Key {
            keycode: KEYCODE_DEL,
            down: true,
        });
        assert_eq!(
            after_del,
            Some(UiAction::TextChanged {
                view_id: "input_email".into(),
                text: "dev@zydra.io".into(),
            })
        );

        // Tap Submit button -> emits Click and clears focus
        let btn_bounds = tree.find_by_id("btn_submit").unwrap().bounds;
        let click = tree.dispatch_input(&InputEvent::Tap {
            x: ((btn_bounds.left + btn_bounds.right) / 2) as f32,
            y: ((btn_bounds.top + btn_bounds.bottom) / 2) as f32,
        });
        assert_eq!(
            click,
            Some(UiAction::Click {
                view_id: "btn_submit".into(),
                text: "Sign In".into(),
            })
        );
        assert_eq!(tree.focused_view_id(), None);

        // Swipe up inside ScrollView -> scrolls down
        let scroll_bounds = tree.find_by_id("items_scroll").unwrap().bounds;
        let scroll_action = tree.dispatch_input(&InputEvent::Swipe {
            x1: (scroll_bounds.left + 100) as f32,
            y1: (scroll_bounds.bottom - 50) as f32,
            x2: (scroll_bounds.left + 100) as f32,
            y2: (scroll_bounds.top + 50) as f32,
            duration_ms: 150,
        });
        match scroll_action {
            Some(UiAction::Scrolled { view_id, scroll_y }) => {
                assert_eq!(view_id, "items_scroll");
                assert!(scroll_y > 0);
            }
            other => panic!("expected Scrolled action, got {other:?}"),
        }

        // System Back & Home events
        assert_eq!(
            tree.dispatch_input(&InputEvent::Back),
            Some(UiAction::NavigateBack)
        );
        assert_eq!(
            tree.dispatch_input(&InputEvent::Home),
            Some(UiAction::NavigateHome)
        );
    }

    #[test]
    fn mini_launcher_renders_draw_commands_launches_app_and_dumps_uiautomator_xml() {
        let mut registry = PackageRegistry::new();
        registry.register_package(sample_pkg("com.example.chat", "ChatApp"));
        registry.register_package(sample_pkg("com.example.maps", "Maps"));
        let launcher_state = MiniLauncherState::from_registry(&registry);
        let identity = DeviceIdentity::default();

        let mut tree = ViewTree::mini_launcher(1080, 2400, &launcher_state, &identity);

        // DrawCommand generation succeeds with Clear + RoundRect + Text + ClipRect commands
        let cmds = tree.render_to_commands();
        assert!(cmds.len() > 15);
        assert!(matches!(cmds[0], DrawCommand::Clear { .. }));
        assert!(cmds.iter().any(|c| matches!(c, DrawCommand::RoundRect { .. })));
        assert!(cmds
            .iter()
            .any(|c| matches!(c, DrawCommand::Text { text, .. } if text.contains("Mini Launcher"))));

        // Export to uiautomator XML and locate the "ChatApp" tile bounds
        let ui_tree = tree.dump_ui_tree(MINI_LAUNCHER_PACKAGE);
        let xml = ui_tree.to_uiautomator_xml();
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<hierarchy rotation=\"0\">"));
        assert!(xml.contains("text=\"ChatApp\""));
        assert!(xml.contains("resource-id=\"dev.zydra.minilauncher:id/launcher_search\""));
        assert!(xml.contains("class=\"android.widget.EditText\""));

        // Find ChatApp node in UiNode tree and tap its exact center!
        fn find_by_text<'a>(node: &'a UiNode, target: &str) -> Option<&'a UiNode> {
            if node.text == target {
                return Some(node);
            }
            for child in &node.children {
                if let Some(found) = find_by_text(child, target) {
                    return Some(found);
                }
            }
            None
        }

        let chat_node = find_by_text(&ui_tree, "ChatApp").expect("ChatApp tile in UiNode tree");
        assert!(chat_node.clickable);
        let cx = ((chat_node.bounds.left + chat_node.bounds.right) / 2) as f32;
        let cy = ((chat_node.bounds.top + chat_node.bounds.bottom) / 2) as f32;

        let launch_action = tree.dispatch_input(&InputEvent::Tap { x: cx, y: cy });
        assert_eq!(
            launch_action,
            Some(UiAction::LaunchPackage {
                package_name: "com.example.chat".into(),
            })
        );
    }

    #[test]
    fn frame_layout_image_webview_and_gone_visibility_work_cleanly() {
        let root = ViewNode::frame_layout("frame_root")
            .with_padding(EdgeInsets::all(16))
            .with_child(
                ViewNode::linear_layout("col", Orientation::Vertical)
                    .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
                    .with_gap(12)
                    .with_child(
                        ViewNode::image_view("avatar", "User Avatar")
                            .with_text("IMG"),
                    )
                    .with_child(
                        ViewNode::text_view("hidden_banner", "Hidden")
                            .with_visibility(Visibility::Gone),
                    )
                    .with_child(
                        ViewNode::web_view_placeholder("browser", "https://zydra.dev")
                            .with_weight(1.0),
                    ),
            );

        let tree = ViewTree::new(root, 800, 1200);
        assert_eq!(
            tree.find_by_id("hidden_banner").unwrap().bounds,
            Rect::new(0, 0, 0, 0)
        );
        let web_bounds = tree.find_by_id("browser").unwrap().bounds;
        assert!(web_bounds.height() > 900);

        let cmds = tree.render_to_commands();
        assert!(cmds.iter().any(|c| matches!(c, DrawCommand::Circle { .. })));
        assert!(cmds
            .iter()
            .any(|c| matches!(c, DrawCommand::Text { text, .. } if text.contains("https://zydra.dev"))));

        let ui = tree.dump_ui_tree("com.example.demo");
        let xml = ui.to_uiautomator_xml();
        assert!(xml.contains("class=\"android.webkit.WebView\""));
        assert!(xml.contains("class=\"android.widget.ImageView\""));
        assert!(!xml.contains("hidden_banner"));
    }

    #[test]
    fn checkbox_toggle_progressbar_and_bitmap_image_draw_commands_work() {
        let bmp = Arc::new(DecodedBitmap::new(4, 4, vec![255u8; 64]).unwrap());
        let root = ViewNode::linear_layout("root", Orientation::Vertical)
            .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
            .with_padding(EdgeInsets::all(20))
            .with_gap(16)
            .with_child(
                ViewNode::image_view("logo", "App Logo")
                    .with_size(LayoutSize::Exact(120), LayoutSize::Exact(120))
                    .with_bitmap(Arc::clone(&bmp)),
            )
            .with_child(ViewNode::check_box("opt_agree", "Accept terms", false))
            .with_child(ViewNode::progress_bar("load_bar", 65, 100));

        let mut tree = ViewTree::new(root, 600, 800);
        let cmds = tree.render_to_commands();
        assert!(
            cmds.iter().any(|c| matches!(c, DrawCommand::Image { width: 4, height: 4, .. })),
            "expected DrawCommand::Image for bitmap ImageView"
        );

        let cb_bounds = tree.find_by_id("opt_agree").unwrap().bounds;
        assert!(!tree.find_by_id("opt_agree").unwrap().checked);
        let action = tree.dispatch_input(&InputEvent::Tap {
            x: ((cb_bounds.left + cb_bounds.right) / 2) as f32,
            y: ((cb_bounds.top + cb_bounds.bottom) / 2) as f32,
        });
        assert_eq!(
            action,
            Some(UiAction::Click {
                view_id: "opt_agree".into(),
                text: "Accept terms".into(),
            })
        );
        assert!(tree.find_by_id("opt_agree").unwrap().checked);

        // Mini-launcher with decoded icon emits DrawCommand::Image
        let mut registry = PackageRegistry::new();
        registry.register_package(sample_pkg("com.example.iconapp", "IconApp"));
        let launcher_state = MiniLauncherState::from_registry(&registry);
        let mut icons = HashMap::new();
        icons.insert("com.example.iconapp".to_string(), bmp);
        let ml = ViewTree::mini_launcher_with_icons(
            1080,
            2400,
            &launcher_state,
            &DeviceIdentity::default(),
            icons,
        );
        let ml_cmds = ml.render_to_commands();
        assert!(ml_cmds.iter().any(|c| matches!(c, DrawCommand::Image { .. })));
        let ui = ml.dump_ui_tree(MINI_LAUNCHER_PACKAGE);
        assert_eq!(ui.class_name, "android.widget.FrameLayout");
    }
}
