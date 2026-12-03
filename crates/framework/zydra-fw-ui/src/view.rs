//! Android View node definitions and widget builders.

use crate::style::{EdgeInsets, LayoutSize, Orientation, TextAlign, ThemePalette, ViewStyle, Visibility};
use std::collections::HashMap;
use std::sync::Arc;
use zydra_fw_core::LauncherAppEntry;
use zydra_types::{ColorRgba, Rect};

/// Decoded straight RGBA8 image bitmap (e.g. APK launcher icon or drawable PNG/JPEG).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl DecodedBitmap {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if width == 0 || height == 0 || rgba.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }
}

/// Built-in Android widget primitives supported by `zydra-fw-ui`.
#[derive(Debug, Clone, PartialEq)]
pub enum WidgetKind {
    FrameLayout,
    LinearLayout {
        orientation: Orientation,
    },
    ScrollView {
        scroll_y: i32,
        content_height: i32,
    },
    TextView {
        text: String,
        align: TextAlign,
    },
    Button {
        text: String,
        pressed: bool,
    },
    EditText {
        text: String,
        hint: String,
        cursor_pos: usize,
    },
    CheckBox {
        text: String,
    },
    ProgressBar {
        progress: i32,
        max: i32,
    },
    ImageView {
        tint: Option<ColorRgba>,
        placeholder_label: Option<String>,
        bitmap: Option<Arc<DecodedBitmap>>,
    },
    WebViewPlaceholder {
        url: String,
        title: String,
        loading_progress: f32,
    },
    MiniLauncherGrid {
        apps: Vec<LauncherAppEntry>,
        columns: usize,
        icons: HashMap<String, Arc<DecodedBitmap>>,
    },
}

/// Node in an Android View hierarchy with layout bounds, interaction state, and children.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewNode {
    pub id: String,
    pub kind: WidgetKind,
    pub style: ViewStyle,
    pub content_desc: String,
    pub clickable: bool,
    pub focusable: bool,
    pub focused: bool,
    pub enabled: bool,
    pub checked: bool,
    pub tag: Option<String>,
    pub bounds: Rect,
    pub children: Vec<ViewNode>,
}

impl ViewNode {
    fn new(id: impl Into<String>, kind: WidgetKind) -> Self {
        Self {
            id: id.into(),
            kind,
            style: ViewStyle::default(),
            content_desc: String::new(),
            clickable: false,
            focusable: false,
            focused: false,
            enabled: true,
            checked: false,
            tag: None,
            bounds: Rect::default(),
            children: Vec::new(),
        }
    }

    pub fn frame_layout(id: impl Into<String>) -> Self {
        let mut node = Self::new(id, WidgetKind::FrameLayout);
        node.style.width = LayoutSize::MatchParent;
        node.style.height = LayoutSize::MatchParent;
        node
    }

    pub fn linear_layout(id: impl Into<String>, orientation: Orientation) -> Self {
        let mut node = Self::new(id, WidgetKind::LinearLayout { orientation });
        node.style.width = LayoutSize::MatchParent;
        node.style.height = match orientation {
            Orientation::Vertical => LayoutSize::WrapContent,
            Orientation::Horizontal => LayoutSize::WrapContent,
        };
        node
    }

    pub fn scroll_view(id: impl Into<String>) -> Self {
        let mut node = Self::new(
            id,
            WidgetKind::ScrollView {
                scroll_y: 0,
                content_height: 0,
            },
        );
        node.style.width = LayoutSize::MatchParent;
        node.style.height = LayoutSize::MatchParent;
        node
    }

    pub fn text_view(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new(
            id,
            WidgetKind::TextView {
                text: text.into(),
                align: TextAlign::Start,
            },
        )
    }

    pub fn button(id: impl Into<String>, text: impl Into<String>) -> Self {
        let palette = ThemePalette::android14_dark();
        let mut node = Self::new(
            id,
            WidgetKind::Button {
                text: text.into(),
                pressed: false,
            },
        );
        node.clickable = true;
        node.focusable = true;
        node.style.background = Some(palette.primary);
        node.style.text_color = palette.on_primary;
        node.style.bold = true;
        node.style.font_size = 32.0;
        node.style.corner_radius = 28.0;
        node.style.padding = EdgeInsets::symmetric(40, 24);
        node
    }

    pub fn edit_text(id: impl Into<String>, hint: impl Into<String>) -> Self {
        let palette = ThemePalette::android14_dark();
        let mut node = Self::new(
            id,
            WidgetKind::EditText {
                text: String::new(),
                hint: hint.into(),
                cursor_pos: 0,
            },
        );
        node.clickable = true;
        node.focusable = true;
        node.style.width = LayoutSize::MatchParent;
        node.style.background = Some(palette.surface_container);
        node.style.border_color = Some(palette.outline);
        node.style.border_width = 2.0;
        node.style.corner_radius = 24.0;
        node.style.padding = EdgeInsets::symmetric(28, 22);
        node.style.text_color = palette.on_surface;
        node.style.font_size = 32.0;
        node
    }

    pub fn check_box(id: impl Into<String>, text: impl Into<String>, checked: bool) -> Self {
        let palette = ThemePalette::android14_dark();
        let mut node = Self::new(id, WidgetKind::CheckBox { text: text.into() });
        node.clickable = true;
        node.focusable = true;
        node.checked = checked;
        node.style.text_color = palette.on_surface;
        node.style.font_size = 30.0;
        node.style.padding = EdgeInsets::symmetric(12, 14);
        node
    }

    pub fn progress_bar(id: impl Into<String>, progress: i32, max: i32) -> Self {
        let palette = ThemePalette::android14_dark();
        let mut node = Self::new(
            id,
            WidgetKind::ProgressBar {
                progress: progress.max(0),
                max: max.max(1),
            },
        );
        node.style.width = LayoutSize::MatchParent;
        node.style.height = LayoutSize::Exact(24);
        node.style.background = Some(palette.surface_variant);
        node.style.text_color = palette.primary;
        node.style.corner_radius = 12.0;
        node
    }

    pub fn image_view(id: impl Into<String>, content_desc: impl Into<String>) -> Self {
        let palette = ThemePalette::android14_dark();
        let mut node = Self::new(
            id,
            WidgetKind::ImageView {
                tint: Some(palette.primary),
                placeholder_label: None,
                bitmap: None,
            },
        );
        node.content_desc = content_desc.into();
        node.style.width = LayoutSize::Exact(160);
        node.style.height = LayoutSize::Exact(160);
        node.style.background = Some(palette.surface_variant);
        node.style.corner_radius = 24.0;
        node
    }

    pub fn web_view_placeholder(id: impl Into<String>, url: impl Into<String>) -> Self {
        let palette = ThemePalette::android14_dark();
        let url_str = url.into();
        let mut node = Self::new(
            id,
            WidgetKind::WebViewPlaceholder {
                title: url_str.clone(),
                url: url_str,
                loading_progress: 1.0,
            },
        );
        node.style.width = LayoutSize::MatchParent;
        node.style.height = LayoutSize::MatchParent;
        node.style.background = Some(palette.surface);
        node.style.border_color = Some(palette.outline);
        node.style.border_width = 1.5;
        node.style.corner_radius = 16.0;
        node
    }

    pub fn mini_launcher_grid(id: impl Into<String>, apps: Vec<LauncherAppEntry>) -> Self {
        let mut node = Self::new(
            id,
            WidgetKind::MiniLauncherGrid {
                apps,
                columns: 4,
                icons: HashMap::new(),
            },
        );
        node.style.width = LayoutSize::MatchParent;
        node.style.height = LayoutSize::WrapContent;
        node.style.padding = EdgeInsets::symmetric(24, 16);
        node.style.gap = 24;
        node
    }

    // --- Fluent builder methods ---

    pub fn with_size(mut self, width: LayoutSize, height: LayoutSize) -> Self {
        self.style.width = width;
        self.style.height = height;
        self
    }

    pub fn with_padding(mut self, padding: EdgeInsets) -> Self {
        self.style.padding = padding;
        self
    }

    pub fn with_margin(mut self, margin: EdgeInsets) -> Self {
        self.style.margin = margin;
        self
    }

    pub fn with_weight(mut self, weight: f32) -> Self {
        self.style.weight = weight;
        self
    }

    pub fn with_gap(mut self, gap: i32) -> Self {
        self.style.gap = gap;
        self
    }

    pub fn with_background(mut self, color: ColorRgba) -> Self {
        self.style.background = Some(color);
        self
    }

    pub fn with_border(mut self, color: ColorRgba, width: f32) -> Self {
        self.style.border_color = Some(color);
        self.style.border_width = width;
        self
    }

    pub fn with_corner_radius(mut self, radius: f32) -> Self {
        self.style.corner_radius = radius;
        self
    }

    pub fn with_text_color(mut self, color: ColorRgba) -> Self {
        self.style.text_color = color;
        self
    }

    pub fn with_font_size(mut self, size: f32) -> Self {
        self.style.font_size = size;
        self
    }

    pub fn with_bold(mut self, bold: bool) -> Self {
        self.style.bold = bold;
        self
    }

    pub fn with_align(mut self, align: TextAlign) -> Self {
        if let WidgetKind::TextView {
            align: ref mut current,
            ..
        } = self.kind
        {
            *current = align;
        }
        self
    }

    pub fn with_visibility(mut self, visibility: Visibility) -> Self {
        self.style.visibility = visibility;
        self
    }

    pub fn with_clickable(mut self, clickable: bool) -> Self {
        self.clickable = clickable;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn with_content_desc(mut self, desc: impl Into<String>) -> Self {
        self.content_desc = desc.into();
        self
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    pub fn with_columns(mut self, columns: usize) -> Self {
        if let WidgetKind::MiniLauncherGrid {
            columns: ref mut c, ..
        } = self.kind
        {
            *c = columns.max(1);
        }
        self
    }

    pub fn with_icons(mut self, icons: HashMap<String, Arc<DecodedBitmap>>) -> Self {
        if let WidgetKind::MiniLauncherGrid {
            icons: ref mut map, ..
        } = self.kind
        {
            *map = icons;
        }
        self
    }

    pub fn with_bitmap(mut self, bitmap: Arc<DecodedBitmap>) -> Self {
        if let WidgetKind::ImageView {
            bitmap: ref mut slot,
            ..
        } = self.kind
        {
            *slot = Some(bitmap);
        }
        self
    }

    pub fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        let text = text.into();
        match &mut self.kind {
            WidgetKind::TextView { text: t, .. }
            | WidgetKind::Button { text: t, .. }
            | WidgetKind::CheckBox { text: t } => {
                *t = text;
            }
            WidgetKind::EditText {
                text: t,
                cursor_pos,
                ..
            } => {
                *cursor_pos = text.chars().count();
                *t = text;
            }
            WidgetKind::WebViewPlaceholder { title, .. } => {
                *title = text;
            }
            WidgetKind::ImageView {
                placeholder_label, ..
            } => {
                *placeholder_label = Some(text);
            }
            _ => {}
        }
        self
    }

    pub fn with_child(mut self, child: ViewNode) -> Self {
        self.children.push(child);
        self
    }

    pub fn with_children(mut self, children: Vec<ViewNode>) -> Self {
        self.children.extend(children);
        self
    }

    // --- Inspection helpers ---

    pub fn android_class_name(&self) -> &'static str {
        match self.kind {
            WidgetKind::FrameLayout => "android.widget.FrameLayout",
            WidgetKind::LinearLayout { .. } => "android.widget.LinearLayout",
            WidgetKind::ScrollView { .. } => "android.widget.ScrollView",
            WidgetKind::TextView { .. } => "android.widget.TextView",
            WidgetKind::Button { .. } => "android.widget.Button",
            WidgetKind::EditText { .. } => "android.widget.EditText",
            WidgetKind::CheckBox { .. } => "android.widget.CheckBox",
            WidgetKind::ProgressBar { .. } => "android.widget.ProgressBar",
            WidgetKind::ImageView { .. } => "android.widget.ImageView",
            WidgetKind::WebViewPlaceholder { .. } => "android.webkit.WebView",
            WidgetKind::MiniLauncherGrid { .. } => "android.widget.GridView",
        }
    }

    pub fn text(&self) -> &str {
        match &self.kind {
            WidgetKind::TextView { text, .. }
            | WidgetKind::Button { text, .. }
            | WidgetKind::EditText { text, .. }
            | WidgetKind::CheckBox { text } => text.as_str(),
            WidgetKind::WebViewPlaceholder { title, .. } => title.as_str(),
            _ => "",
        }
    }

    pub fn is_scrollable(&self) -> bool {
        matches!(
            self.kind,
            WidgetKind::ScrollView { .. } | WidgetKind::MiniLauncherGrid { .. }
        )
    }

    pub fn find_by_id(&self, id: &str) -> Option<&ViewNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_id(id) {
                return Some(found);
            }
        }
        None
    }

    pub fn find_by_id_mut(&mut self, id: &str) -> Option<&mut ViewNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &mut self.children {
            if let Some(found) = child.find_by_id_mut(id) {
                return Some(found);
            }
        }
        None
    }

    pub fn focused_view_id(&self) -> Option<&str> {
        if self.focused {
            return Some(self.id.as_str());
        }
        for child in &self.children {
            if let Some(id) = child.focused_view_id() {
                return Some(id);
            }
        }
        None
    }

    pub(crate) fn clear_focus_recursive(&mut self) {
        self.focused = false;
        for child in &mut self.children {
            child.clear_focus_recursive();
        }
    }

    /// Compute and apply layout bounds for this subtree within `(0, 0, width, height)`.
    pub fn measure_and_layout(&mut self, width: i32, height: i32) {
        crate::layout::measure_and_layout_root(self, width, height);
    }

    /// Emit 2D Canvas [`zydra_abi::DrawCommand`]s for this laid-out view subtree.
    pub fn render_to_commands(&self) -> Vec<zydra_abi::DrawCommand> {
        crate::paint::render_node_to_commands(self)
    }

    /// Dispatch a user [`zydra_types::InputEvent`] (Tap, Swipe, Text, Back, Home, Key).
    pub fn dispatch_input(
        &mut self,
        event: &zydra_types::InputEvent,
    ) -> Option<crate::input::UiAction> {
        crate::input::dispatch_input_to_node(self, event)
    }

    /// Export this view subtree into a `uiautomator`-compatible [`zydra_types::UiNode`] tree.
    pub fn dump_ui_tree(&self, package: &str) -> zydra_types::UiNode {
        crate::accessibility::dump_node_tree(self, package, 0)
    }
}
