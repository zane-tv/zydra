//! Activity screen ViewTree builders supplementing `zydra-fw-ui`'s built-in Mini-Launcher.
//!
//! Supports BOTH:
//! 1. Real binary AXML (`res/layout/*.xml`) inflated view hierarchies wrapped in Android 14
//!    system chrome (`status_bar` + `nav_bar`), AND
//! 2. Rich APK-branded fallback Activity surfaces (for Flutter / React Native / Unity / WebView /
//!    Compose / minimal DEX APKs without XML layouts) displaying the APK's real decoded icon,
//!    theme colors, extracted `resources.arsc` strings, WebView HTML preview, native ARM64 libs,
//!    and interactive controls.

use crate::inflater::DetectedAppFramework;
use std::sync::Arc;
use zydra_apk::AppThemeColors;
use zydra_fw_ui::{
    DecodedBitmap, EdgeInsets, LayoutSize, Orientation, ThemePalette, ViewNode, ViewTree,
    WidgetKind,
};
use zydra_types::{ColorRgba, DeviceIdentity, GpsPoint, SensorState};

/// Dynamic state rendered on an active Android Activity surface.
#[derive(Debug, Clone)]
pub struct ActivityViewParams<'a> {
    pub package_name: &'a str,
    pub activity_name: &'a str,
    pub app_label: &'a str,
    pub version_name: &'a str,
    pub dex_method_count: usize,
    pub native_lib_count: usize,
    pub tap_count: u64,
    pub last_action_text: &'a str,
    pub identity: &'a DeviceIdentity,
    pub gps: GpsPoint,
    pub sensors: SensorState,
    pub ssl_pinning_bypass: bool,
    pub privileged_mode: bool,
    pub app_icon: Option<Arc<DecodedBitmap>>,
    pub theme_colors: AppThemeColors,
    pub framework: Option<&'a DetectedAppFramework>,
    pub native_lib_names: &'a [String],
    pub display_strings: &'a [(String, String)],
    pub layout_count: usize,
    pub res_file_count: usize,
}

fn build_status_bar(
    palette: &ThemePalette,
    params: &ActivityViewParams<'_>,
    brand_override: Option<String>,
) -> ViewNode {
    let brand = brand_override.unwrap_or_else(|| "ZYDRA  •  Android 14".to_string());
    ViewNode::linear_layout("status_bar", Orientation::Horizontal)
        .with_size(LayoutSize::MatchParent, LayoutSize::Exact(84))
        .with_padding(EdgeInsets::symmetric(36, 20))
        .with_background(palette.surface)
        .with_child(
            ViewNode::text_view("status_brand", brand)
                .with_size(LayoutSize::WrapContent, LayoutSize::WrapContent)
                .with_weight(1.0)
                .with_font_size(24.0)
                .with_bold(true)
                .with_text_color(palette.on_surface),
        )
        .with_child(
            ViewNode::text_view(
                "status_device",
                format!(
                    "{}  API {}  {}%",
                    params.identity.model, params.identity.sdk_int, params.sensors.battery_level
                ),
            )
            .with_font_size(22.0)
            .with_text_color(palette.on_surface_muted),
        )
}

fn build_nav_bar(palette: &ThemePalette, primary: ColorRgba) -> ViewNode {
    ViewNode::linear_layout("nav_bar", Orientation::Horizontal)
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
                .with_text_color(primary)
                .with_tag("system:home"),
        )
        .with_child(
            ViewNode::button("nav_recents", "Recents")
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(84))
                .with_weight(1.0)
                .with_background(palette.surface_container)
                .with_text_color(palette.on_surface)
                .with_tag("system:recents"),
        )
}

/// Wrap a real binary AXML inflated layout subtree inside Android 14 status bar + app bar +
/// scrollable viewport + 3-button system navigation bar.
pub fn build_inflated_activity_view_tree(
    width: i32,
    height: i32,
    layout_name: &str,
    mut inflated_root: ViewNode,
    params: &ActivityViewParams<'_>,
) -> ViewTree {
    let palette = ThemePalette::android14_dark();
    let primary = params
        .theme_colors
        .primary
        .map(ColorRgba::from_argb)
        .unwrap_or(palette.primary);
    let content_bg = inflated_root
        .style
        .background
        .or_else(|| params.theme_colors.background.map(ColorRgba::from_argb))
        .unwrap_or(palette.background);

    let status_bar = build_status_bar(
        &palette,
        params,
        Some(format!("{}  •  @layout/{layout_name}", params.app_label)),
    );

    // Compact Android ActionBar showing real app icon + label + live interaction feedback.
    let mut app_bar = ViewNode::linear_layout("activity_app_bar", Orientation::Horizontal)
        .with_size(LayoutSize::MatchParent, LayoutSize::Exact(112))
        .with_padding(EdgeInsets::symmetric(28, 16))
        .with_gap(18)
        .with_background(primary);

    let app_bar_fg = if is_light_color(primary) {
        ColorRgba::from_argb(0xFF_0A_0A_0A)
    } else {
        ColorRgba::from_argb(0xFF_FF_FF_FF)
    };

    if let Some(icon) = &params.app_icon {
        app_bar = app_bar.with_child(
            ViewNode::image_view("app_bar_icon", params.app_label)
                .with_size(LayoutSize::Exact(76), LayoutSize::Exact(76))
                .with_corner_radius(18.0)
                .with_bitmap(Arc::clone(icon)),
        );
    }

    let title_col = ViewNode::linear_layout("app_bar_titles", Orientation::Vertical)
        .with_size(LayoutSize::WrapContent, LayoutSize::WrapContent)
        .with_weight(1.0)
        .with_gap(4)
        .with_child(
            ViewNode::text_view("activity_title", params.app_label)
                .with_font_size(32.0)
                .with_bold(true)
                .with_text_color(app_bar_fg),
        )
        .with_child(
            ViewNode::text_view("activity_last_action", params.last_action_text)
                .with_font_size(20.0)
                .with_text_color(ColorRgba::rgba(
                    app_bar_fg.r,
                    app_bar_fg.g,
                    app_bar_fg.b,
                    200,
                )),
        );
    app_bar = app_bar.with_child(title_col);

    // Ensure inflated root fills width and scrolls cleanly if taller than the viewport.
    inflated_root.style.width = LayoutSize::MatchParent;
    let body = if matches!(inflated_root.kind, WidgetKind::ScrollView { .. }) {
        inflated_root
            .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
            .with_weight(1.0)
    } else {
        inflated_root.style.height = LayoutSize::WrapContent;
        ViewNode::scroll_view("inflated_scroll")
            .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
            .with_weight(1.0)
            .with_background(content_bg)
            .with_child(inflated_root)
    };

    let nav_bar = build_nav_bar(&palette, primary);

    let column = ViewNode::linear_layout("activity_root", Orientation::Vertical)
        .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
        .with_background(content_bg)
        .with_child(status_bar)
        .with_child(app_bar)
        .with_child(body)
        .with_child(nav_bar);

    let root = ViewNode::frame_layout("android:id/content")
        .with_background(content_bg)
        .with_child(column);

    ViewTree::new(root, width.max(1), height.max(1))
}

/// Build an interactive Android 14 Material 3 Activity [`ViewTree`] for a launched package
/// that does not ship pre-compiled native XML layouts (e.g. Flutter, React Native, Unity,
/// WebView HTML5, Jetpack Compose, or minimal DEX test APKs).
pub fn build_activity_view_tree(
    width: i32,
    height: i32,
    params: &ActivityViewParams<'_>,
) -> ViewTree {
    let palette = ThemePalette::android14_dark();
    let primary = params
        .theme_colors
        .primary
        .map(ColorRgba::from_argb)
        .unwrap_or(palette.primary);
    let primary_fg = if is_light_color(primary) {
        ColorRgba::from_argb(0xFF_0A_0A_0A)
    } else {
        ColorRgba::from_argb(0xFF_FF_FF_FF)
    };
    let short_activity = params
        .activity_name
        .rsplit('.')
        .next()
        .unwrap_or(params.activity_name);

    let status_bar = build_status_bar(&palette, params, None);

    // Header card featuring the APK's real decoded launcher icon, app label, and engine badge.
    let mut header_row = ViewNode::linear_layout("activity_header_row", Orientation::Horizontal)
        .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
        .with_gap(24);

    if let Some(icon) = &params.app_icon {
        header_row = header_row.with_child(
            ViewNode::image_view("activity_app_icon", params.app_label)
                .with_size(LayoutSize::Exact(124), LayoutSize::Exact(124))
                .with_corner_radius(28.0)
                .with_bitmap(Arc::clone(icon)),
        );
    }

    let engine_badge = params
        .framework
        .map(DetectedAppFramework::badge_label)
        .unwrap_or("Android 14 · DEX");

    let header_titles = ViewNode::linear_layout("activity_header_titles", Orientation::Vertical)
        .with_size(LayoutSize::WrapContent, LayoutSize::WrapContent)
        .with_weight(1.0)
        .with_gap(8)
        .with_child(
            ViewNode::text_view("activity_title", params.app_label)
                .with_font_size(38.0)
                .with_bold(true)
                .with_text_color(palette.on_surface),
        )
        .with_child(
            ViewNode::text_view(
                "activity_subtitle",
                format!(
                    "{}  •  {}  •  v{}",
                    params.package_name, short_activity, params.version_name
                ),
            )
            .with_font_size(22.0)
            .with_text_color(palette.on_surface_muted),
        )
        .with_child(
            ViewNode::text_view(
                "activity_engine_badge",
                format!(
                    "{engine_badge}  •  {} layouts  •  {} res files",
                    params.layout_count, params.res_file_count
                ),
            )
            .with_font_size(20.0)
            .with_bold(true)
            .with_text_color(primary),
        );

    header_row = header_row.with_child(header_titles);

    let header_card = ViewNode::linear_layout("activity_header", Orientation::Vertical)
        .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
        .with_margin(EdgeInsets::symmetric(28, 18))
        .with_padding(EdgeInsets::symmetric(26, 22))
        .with_gap(10)
        .with_background(palette.surface_container)
        .with_border(palette.outline, 1.0)
        .with_corner_radius(28.0)
        .with_child(header_row);

    let runtime_summary = format!(
        "DEX methods: {}  •  ARM64 libs: {}  •  Taps: {}",
        params.dex_method_count, params.native_lib_count, params.tap_count
    );

    let flags_summary = format!(
        "GPS ({:.4}, {:.4})  •  SSL Bypass: {}  •  Root: {}",
        params.gps.latitude,
        params.gps.longitude,
        if params.ssl_pinning_bypass { "ON" } else { "OFF" },
        if params.privileged_mode { "ON" } else { "OFF" }
    );

    let mut content_col = ViewNode::linear_layout("activity_content", Orientation::Vertical)
        .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
        .with_margin(EdgeInsets::symmetric(28, 8))
        .with_padding(EdgeInsets::symmetric(26, 22))
        .with_gap(20)
        .with_background(palette.surface_container)
        .with_border(palette.outline, 1.0)
        .with_corner_radius(28.0)
        .with_child(
            ViewNode::text_view("activity_status", runtime_summary)
                .with_font_size(26.0)
                .with_bold(true)
                .with_text_color(palette.on_surface),
        )
        .with_child(
            ViewNode::text_view("activity_last_action", params.last_action_text)
                .with_font_size(22.0)
                .with_text_color(palette.on_surface_muted),
        );

    // If the APK ships a WebView HTML5 bundle, preview its actual extracted title & lines.
    if let Some(DetectedAppFramework::WebView {
        entry_html,
        title,
        preview_lines,
    }) = params.framework
    {
        content_col = content_col.with_child(
            ViewNode::web_view_placeholder("activity_webview", format!("file:///android_asset/{entry_html}"))
                .with_text(title.clone())
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(110)),
        );
        for (idx, line) in preview_lines.iter().take(4).enumerate() {
            content_col = content_col.with_child(
                ViewNode::text_view(format!("webview_line_{idx}"), line.clone())
                    .with_font_size(22.0)
                    .with_text_color(palette.on_surface),
            );
        }
    }

    // Show real extracted app strings from `resources.arsc` when available.
    if !params.display_strings.is_empty() {
        let mut res_card = ViewNode::linear_layout("apk_resources_card", Orientation::Vertical)
            .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
            .with_padding(EdgeInsets::symmetric(20, 16))
            .with_gap(10)
            .with_background(palette.surface)
            .with_border(palette.outline, 1.0)
            .with_corner_radius(20.0)
            .with_child(
                ViewNode::text_view("apk_strings_heading", "APK Resources (resources.arsc)")
                    .with_font_size(22.0)
                    .with_bold(true)
                    .with_text_color(primary),
            );
        for (idx, (key, val)) in params.display_strings.iter().take(6).enumerate() {
            res_card = res_card.with_child(
                ViewNode::text_view(format!("apk_str_{idx}"), format!("{key}: {val}"))
                    .with_font_size(21.0)
                    .with_text_color(palette.on_surface),
            );
        }
        content_col = content_col.with_child(res_card);
    }

    // Show real ARM64 native shared libraries shipped inside `lib/arm64-v8a/`.
    if !params.native_lib_names.is_empty() {
        let libs_preview: Vec<&str> = params
            .native_lib_names
            .iter()
            .take(6)
            .map(String::as_str)
            .collect();
        let extra = params.native_lib_names.len().saturating_sub(libs_preview.len());
        let suffix = if extra > 0 {
            format!(" (+{extra} more)")
        } else {
            String::new()
        };
        content_col = content_col.with_child(
            ViewNode::text_view(
                "apk_native_libs",
                format!("ARM64 .so: {}{suffix}", libs_preview.join(", ")),
            )
            .with_font_size(20.0)
            .with_text_color(palette.on_surface_muted),
        );
    }

    content_col = content_col
        .with_child(
            ViewNode::edit_text("activity_input", "Enter text input...")
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(96))
                .with_content_desc("Activity text input"),
        )
        .with_child(
            ViewNode::button("activity_primary_btn", "Run Action")
                .with_size(LayoutSize::MatchParent, LayoutSize::Exact(104))
                .with_background(primary)
                .with_text_color(primary_fg)
                .with_content_desc("Primary activity action button"),
        )
        .with_child(
            ViewNode::text_view("activity_telemetry", flags_summary)
                .with_font_size(20.0)
                .with_text_color(palette.on_surface_muted),
        );

    let scroll = ViewNode::scroll_view("activity_scroll")
        .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
        .with_weight(1.0)
        .with_child(content_col);

    let nav_bar = build_nav_bar(&palette, primary);

    let column = ViewNode::linear_layout("activity_root", Orientation::Vertical)
        .with_size(LayoutSize::MatchParent, LayoutSize::MatchParent)
        .with_background(palette.background)
        .with_child(status_bar)
        .with_child(header_card)
        .with_child(scroll)
        .with_child(nav_bar);

    let root = ViewNode::frame_layout("android:id/content")
        .with_background(palette.background)
        .with_child(column);

    ViewTree::new(root, width.max(1), height.max(1))
}

fn is_light_color(c: ColorRgba) -> bool {
    let lum = 0.299 * f32::from(c.r) + 0.587 * f32::from(c.g) + 0.114 * f32::from(c.b);
    lum >= 155.0
}
