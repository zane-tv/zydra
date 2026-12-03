//! Real Android Binary AXML (`res/layout/*.xml`) layout inflater, `resources.arsc`
//! attribute/string/color/dimen/drawable resolver, DEX `setContentView` layout scanner,
//! and APK icon/drawable PNG/JPEG decoder.

use image::imageops::FilterType;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use zydra_apk::{
    attr_ids, ApkBundle, AppThemeColors, AxmlAttribute, AxmlDocument, AxmlElement, ResourceTable,
    TypedValue,
};
use zydra_dex::{DexFile, DexParseOptions};
use zydra_fw_ui::{
    DecodedBitmap, EdgeInsets, LayoutSize, Orientation, TextAlign, ThemePalette, ViewNode,
    Visibility,
};
use zydra_types::ColorRgba;

/// Maximum pixel dimension for decoded APK icons/drawables so rendering stays crisp and fast.
const MAX_DECODED_BITMAP_DIM: u32 = 512;
const MAX_INCLUDE_DEPTH: usize = 8;

/// Detected UI runtime stack shipped inside an APK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectedAppFramework {
    /// Standard Android Views defined via binary AXML `res/layout/*.xml`.
    NativeXml {
        layout_name: String,
        layout_path: String,
    },
    /// Flutter AOT/JIT ARM64 engine (`libflutter.so` / `assets/flutter_assets`).
    Flutter,
    /// React Native JS/Hermes runtime (`libreactnativejni.so` / `assets/index.android.bundle`).
    ReactNative,
    /// Hybrid WebView / Capacitor / Cordova HTML app (`assets/www/index.html` etc.).
    WebView {
        entry_html: String,
        title: String,
        preview_lines: Vec<String>,
    },
    /// Unity ARM64 native engine (`libunity.so`).
    Unity,
    /// Jetpack Compose UI runtime.
    JetpackCompose,
    /// Pure DEX / Android Activity without pre-compiled XML layouts.
    PureDex,
}

impl DetectedAppFramework {
    pub fn badge_label(&self) -> &'static str {
        match self {
            Self::NativeXml { .. } => "Android XML UI",
            Self::Flutter => "Flutter · ARM64",
            Self::ReactNative => "React Native · ARM64",
            Self::WebView { .. } => "WebView · HTML5",
            Self::Unity => "Unity · ARM64",
            Self::JetpackCompose => "Jetpack Compose",
            Self::PureDex => "Android 14 · DEX",
        }
    }
}

/// Compact UI/resource cache for an installed APK (excludes heavy `.dex` / `.so` blobs to
/// keep per-instance RAM well below the `< 500 MB` budget).
#[derive(Debug, Clone)]
pub struct CachedApkVisuals {
    pub package_name: String,
    pub app_label: String,
    pub version_name: String,
    pub application_name: Option<String>,
    pub providers: Vec<String>,
    pub icon: Option<Arc<DecodedBitmap>>,
    pub theme_colors: AppThemeColors,
    pub framework: DetectedAppFramework,
    pub activities: Vec<String>,
    pub native_lib_names: Vec<String>,
    pub display_strings: Vec<(String, String)>,
    pub dex_count: usize,
    pub layout_count: usize,
    pub res_file_count: usize,
    pub resources: ResourceTable,
    pub res_files: BTreeMap<String, Vec<u8>>,
    /// Map from fully qualified activity class name to referenced `R.layout.*` resource IDs
    /// discovered by scanning DEX bytecode (`const vX, 0x7f......`).
    pub dex_layout_hints: HashMap<String, Vec<u32>>,
}

impl CachedApkVisuals {
    /// Build a compact visual & layout resource cache from a parsed [`ApkBundle`].
    pub fn from_bundle(bundle: &ApkBundle) -> Self {
        let icon = bundle
            .app_icon_bytes()
            .and_then(|(_, bytes)| decode_bitmap_bytes(bytes, 256));
        let theme_colors = bundle.app_theme_colors();
        let dex_layout_hints = scan_dex_layout_hints(bundle);
        let activities: Vec<String> = bundle
            .manifest
            .activities
            .iter()
            .map(|a| a.name.clone())
            .collect();
        let native_lib_names: Vec<String> = bundle
            .native_libs_arm64
            .iter()
            .map(|l| l.soname.clone())
            .collect();
        let display_strings = bundle.extract_display_strings(16);
        let layouts = bundle.layout_resources();
        let layout_count = layouts.len();
        let res_file_count = bundle.res_files.len();

        let framework = detect_app_framework(bundle, &dex_layout_hints, &native_lib_names);

        Self {
            package_name: bundle.manifest.package.clone(),
            app_label: bundle.app_label(),
            version_name: bundle.manifest.version_name.clone(),
            application_name: bundle.manifest.application.name.clone(),
            providers: bundle.manifest.providers.clone(),
            icon,
            theme_colors,
            framework,
            activities,
            native_lib_names,
            display_strings,
            dex_count: bundle.dex_files.len(),
            layout_count,
            res_file_count,
            resources: bundle.resources.clone(),
            res_files: bundle.res_files.clone(),
            dex_layout_hints,
        }
    }

    /// Select and inflate the best binary AXML layout for `activity_class`, if the APK ships
    /// a real non-library Android XML layout.
    pub fn inflate_activity_layout(
        &self,
        activity_class: &str,
        density_dpi: u32,
    ) -> Option<(String, ViewNode)> {
        // For Flutter / Unity / React Native / WebView apps, only inflate an XML layout if the
        // activity itself explicitly references an `R.layout.*` ID in DEX bytecode — never
        // accidentally inflate an embedded third-party SDK/ad dialog XML.
        let is_non_xml_engine = matches!(
            self.framework,
            DetectedAppFramework::Flutter
                | DetectedAppFramework::Unity
                | DetectedAppFramework::ReactNative
                | DetectedAppFramework::WebView { .. }
        );
        if is_non_xml_engine && !self.dex_layout_hints.contains_key(activity_class) {
            return None;
        }

        let (layout_name, layout_path) = select_activity_layout_path(
            activity_class,
            &self.resources,
            &self.res_files,
            &self.dex_layout_hints,
        )?;
        let raw_xml = self.res_files.get(&layout_path)?;
        let doc = AxmlDocument::parse(raw_xml).ok()?;

        let mut inflater = LayoutInflater::new(
            &self.resources,
            &self.res_files,
            &self.theme_colors,
            density_dpi,
        );
        let root = inflater.inflate_element(&doc.root, 0, None)?;
        if !has_renderable_content(&root) {
            return None;
        }
        Some((layout_name, root))
    }
}

/// Decode encoded PNG/JPEG bytes into a straight RGBA8 [`DecodedBitmap`], scaling oversized
/// images cleanly down to `max_dim` while preserving aspect ratio.
pub fn decode_bitmap_bytes(bytes: &[u8], max_dim: u32) -> Option<Arc<DecodedBitmap>> {
    let img = image::load_from_memory(bytes).ok()?;
    let limit = max_dim.max(16);
    let resized = if img.width() > limit || img.height() > limit {
        img.resize(limit, limit, FilterType::Triangle)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    DecodedBitmap::new(w, h, rgba.into_raw()).map(Arc::new)
}

/// Detect the primary UI framework used by an APK.
fn detect_app_framework(
    bundle: &ApkBundle,
    dex_layout_hints: &HashMap<String, Vec<u32>>,
    native_libs: &[String],
) -> DetectedAppFramework {
    let main_act = bundle.main_activity().unwrap_or("");
    let has_flutter = native_libs.iter().any(|l| l == "libflutter.so")
        || bundle.assets.keys().any(|k| k.starts_with("flutter_assets/"));
    let has_unity = native_libs.iter().any(|l| l == "libunity.so");
    let has_rn = native_libs
        .iter()
        .any(|l| l.contains("reactnative") || l == "libhermes.so")
        || bundle.assets.contains_key("index.android.bundle");

    // Check for hybrid WebView HTML entrypoints under `assets/`.
    let html_entry = [
        "www/index.html",
        "public/index.html",
        "index.html",
        "web/index.html",
    ]
    .into_iter()
    .find(|k| bundle.assets.contains_key(*k));

    if has_flutter {
        return DetectedAppFramework::Flutter;
    }
    if has_unity {
        return DetectedAppFramework::Unity;
    }
    if has_rn {
        return DetectedAppFramework::ReactNative;
    }
    if let Some(entry_html) = html_entry {
        if let Some(raw) = bundle.assets.get(entry_html) {
            let html = String::from_utf8_lossy(raw);
            let (title, preview_lines) = extract_html_preview(&html, &bundle.app_label());
            return DetectedAppFramework::WebView {
                entry_html: entry_html.to_string(),
                title,
                preview_lines,
            };
        }
    }

    if let Some((layout_name, layout_path)) = select_activity_layout_path(
        main_act,
        &bundle.resources,
        &bundle.res_files,
        dex_layout_hints,
    ) {
        return DetectedAppFramework::NativeXml {
            layout_name,
            layout_path,
        };
    }

    // Check if any DEX class references Jetpack Compose.
    for dex in &bundle.dex_files {
        if let Ok(parsed) = DexFile::parse_with_options(
            &dex.bytes,
            DexParseOptions {
                verify_checksum: false,
                verify_signature: false,
            },
        ) {
            if parsed
                .strings
                .iter()
                .any(|s| s.contains("androidx/compose/") || s.contains("androidx.compose."))
            {
                return DetectedAppFramework::JetpackCompose;
            }
        }
    }

    DetectedAppFramework::PureDex
}

/// Scan DEX bytecode of declared Activity classes for 32-bit `const` literals (`0x14`)
/// matching `R.layout.*` resource IDs in `resources.arsc`.
fn scan_dex_layout_hints(bundle: &ApkBundle) -> HashMap<String, Vec<u32>> {
    let layout_ids: HashSet<u32> = bundle
        .resources
        .entries_by_type("layout")
        .into_iter()
        .map(|e| e.res_id)
        .collect();
    if layout_ids.is_empty() {
        return HashMap::new();
    }

    let activity_descriptors: HashMap<String, String> = bundle
        .manifest
        .activities
        .iter()
        .map(|a| {
            let desc = format!("L{};", a.name.replace('.', "/"));
            (desc, a.name.clone())
        })
        .collect();

    let mut hints: HashMap<String, Vec<u32>> = HashMap::new();
    let opts = DexParseOptions {
        verify_checksum: false,
        verify_signature: false,
    };

    for dex in &bundle.dex_files {
        let Ok(parsed) = DexFile::parse_with_options(&dex.bytes, opts) else {
            continue;
        };
        for cls in &parsed.class_defs {
            let Some(desc) = parsed.type_descriptor(cls.class_idx) else {
                continue;
            };
            let Some(act_name) = activity_descriptors.get(desc) else {
                continue;
            };
            let Some(class_data) = &cls.class_data else {
                continue;
            };
            let mut found = Vec::new();
            for method in class_data
                .virtual_methods
                .iter()
                .chain(class_data.direct_methods.iter())
            {
                let Some(code) = &method.code else {
                    continue;
                };
                let insns = &code.insns;
                let mut i = 0usize;
                while i + 2 < insns.len() {
                    let op = (insns[i] & 0x00FF) as u8;
                    if op == 0x14 {
                        // Dalvik `const vAA, #+BBBBBBBB` (format 31i)
                        let imm = u32::from(insns[i + 1]) | (u32::from(insns[i + 2]) << 16);
                        if layout_ids.contains(&imm) && !found.contains(&imm) {
                            found.push(imm);
                        }
                        i += 3;
                    } else {
                        i += 1;
                    }
                }
            }
            if !found.is_empty() {
                hints.entry(act_name.clone()).or_default().extend(found);
            }
        }
    }

    hints
}

fn select_activity_layout_path(
    activity_class: &str,
    resources: &ResourceTable,
    res_files: &BTreeMap<String, Vec<u8>>,
    dex_layout_hints: &HashMap<String, Vec<u32>>,
) -> Option<(String, String)> {
    // 1. Exact DEX `setContentView(R.layout.*)` hint for this activity.
    if let Some(hint_ids) = dex_layout_hints.get(activity_class) {
        for &res_id in hint_ids {
            if let Some(entry_name) = resources.get_entry_name(res_id) {
                if is_library_layout_name(entry_name) {
                    continue;
                }
                for (_, path) in resources.get_file_paths(res_id) {
                    if res_files.contains_key(&path) {
                        return Some((entry_name.to_string(), path));
                    }
                }
            }
        }
    }

    // Build catalog of available non-library layouts: (name, path).
    let mut catalog: Vec<(String, String)> = Vec::new();
    let mut seen = BTreeSet::new();

    for entry in resources.entries_by_type("layout") {
        if is_library_layout_name(&entry.entry_name) {
            continue;
        }
        if let Some((_, path)) = resources
            .get_file_paths(entry.res_id)
            .into_iter()
            .find(|(_, p)| res_files.contains_key(p))
        {
            if seen.insert(path.clone()) {
                catalog.push((entry.entry_name.clone(), path));
            }
        }
    }
    for path in res_files.keys() {
        let lower = path.to_ascii_lowercase();
        if lower.starts_with("res/layout") && lower.ends_with(".xml") && seen.insert(path.clone()) {
            let name = path
                .rsplit('/')
                .next()
                .and_then(|s| s.strip_suffix(".xml"))
                .unwrap_or("layout")
                .to_string();
            if !is_library_layout_name(&name) {
                catalog.push((name, path.clone()));
            }
        }
    }

    if catalog.is_empty() {
        return None;
    }

    // 2. Match derived snake_case names for the active activity class.
    let short_cls = activity_class.rsplit('.').next().unwrap_or(activity_class);
    let base_cls = short_cls.strip_suffix("Activity").unwrap_or(short_cls);
    let snake = camel_to_snake(base_cls);
    let candidate_names = [
        format!("activity_{snake}"),
        format!("{snake}_activity"),
        format!("content_{snake}"),
        snake,
        "activity_main".to_string(),
        "main_activity".to_string(),
        "content_main".to_string(),
        "main".to_string(),
        "fragment_main".to_string(),
        "fragment_home".to_string(),
    ];

    for want in &candidate_names {
        if want.is_empty() {
            continue;
        }
        if let Some(found) = catalog.iter().find(|(name, _)| name.eq_ignore_ascii_case(want)) {
            return Some(found.clone());
        }
    }

    // 3. Pick highest-priority app layout (`activity_*` > `fragment_*` > `screen_*` > other).
    catalog.sort_by_key(|(name, _)| {
        if name.starts_with("activity_") {
            0
        } else if name.starts_with("content_") || name.starts_with("screen_") {
            1
        } else if name.starts_with("fragment_") {
            2
        } else {
            3
        }
    });
    catalog.into_iter().next()
}

fn camel_to_snake(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for (i, ch) in s.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_library_layout_name(name: &str) -> bool {
    const LIB_PREFIXES: &[&str] = &[
        "abc_",
        "mtrl_",
        "m3_",
        "material_",
        "design_",
        "notification_",
        "select_dialog",
        "support_",
        "browser_actions_",
        "custom_dialog",
        "ime_",
        "tooltip",
        "test_",
        "preference",
        "exo_",
        "gms_",
        "com_google_",
        "com_facebook_",
        "expand_button",
        "image_frame",
        "launch_background",
        "splash_",
        "admob_",
        "applovin_",
        "mbridge_",
        "max_native_",
        "tt_",
        "vungle_",
        "ironsource_",
        "billing_",
        "consent_",
        "cast_",
        "mr_",
    ];
    let lower = name.to_ascii_lowercase();
    LIB_PREFIXES.iter().any(|p| lower.starts_with(p))
}

/// Binary AXML -> `zydra_fw_ui::ViewNode` layout inflater.
struct LayoutInflater<'a> {
    resources: &'a ResourceTable,
    res_files: &'a BTreeMap<String, Vec<u8>>,
    theme_colors: &'a AppThemeColors,
    density_dpi: u32,
    auto_id_seq: usize,
    decoded_cache: HashMap<u32, Option<Arc<DecodedBitmap>>>,
    visited_layouts: HashSet<String>,
}

#[derive(Debug, Default)]
struct ShapeDrawableStyle {
    fill: Option<ColorRgba>,
    stroke: Option<(ColorRgba, f32)>,
    corner_radius: Option<f32>,
}

impl<'a> LayoutInflater<'a> {
    fn new(
        resources: &'a ResourceTable,
        res_files: &'a BTreeMap<String, Vec<u8>>,
        theme_colors: &'a AppThemeColors,
        density_dpi: u32,
    ) -> Self {
        Self {
            resources,
            res_files,
            theme_colors,
            density_dpi: density_dpi.max(160),
            auto_id_seq: 0,
            decoded_cache: HashMap::new(),
            visited_layouts: HashSet::new(),
        }
    }

    fn next_auto_id(&mut self, prefix: &str) -> String {
        self.auto_id_seq += 1;
        format!("{prefix}_{}", self.auto_id_seq)
    }

    fn dp_to_px(&self, dp: f32) -> i32 {
        (dp * (self.density_dpi as f32 / 160.0)).round() as i32
    }

    fn inflate_element(
        &mut self,
        elem: &AxmlElement,
        depth: usize,
        inherited_light_bg: Option<bool>,
    ) -> Option<ViewNode> {
        if depth > MAX_INCLUDE_DEPTH + 16 {
            return None;
        }

        let short_tag = elem.name.rsplit('.').next().unwrap_or(elem.name.as_str());

        // Handle `<include layout="@layout/..." />`
        if short_tag == "include" {
            let layout_res_id = elem
                .attr("layout", Some(attr_ids::LAYOUT))
                .or_else(|| elem.attr("layout", None))
                .and_then(AxmlAttribute::as_reference)?;
            let (_, path) = self
                .resources
                .get_file_paths(layout_res_id)
                .into_iter()
                .find(|(_, p)| self.res_files.contains_key(p))?;
            if !self.visited_layouts.insert(path.clone()) {
                return None;
            }
            let bytes = self.res_files.get(&path)?;
            let doc = AxmlDocument::parse(bytes).ok()?;
            let node = self.inflate_element(&doc.root, depth + 1, inherited_light_bg);
            self.visited_layouts.remove(&path);
            return node;
        }

        let id = self.resolve_view_id(elem, short_tag);
        let bg_style = self.resolve_background(elem);
        let current_light_bg = bg_style
            .fill
            .map(is_light_color)
            .or(inherited_light_bg);
        let palette = if current_light_bg.unwrap_or(false) {
            ThemePalette::android14_light()
        } else {
            ThemePalette::android14_dark()
        };
        let primary_color = self
            .theme_colors
            .primary
            .map(ColorRgba::from_argb)
            .unwrap_or(palette.primary);

        let mut node = match short_tag {
            "LinearLayout" | "LinearLayoutCompat" | "RadioGroup" | "TableLayout" | "TableRow" => {
                let orientation = match elem
                    .attr("orientation", Some(attr_ids::ORIENTATION))
                    .and_then(AxmlAttribute::as_i64)
                {
                    Some(1) => Orientation::Vertical,
                    Some(0) => Orientation::Horizontal,
                    _ => match short_tag {
                        "TableRow" => Orientation::Horizontal,
                        "TableLayout" | "RadioGroup" => Orientation::Vertical,
                        _ => Orientation::Horizontal,
                    },
                };
                ViewNode::linear_layout(id, orientation).with_gap(self.dp_to_px(8.0))
            }
            "ScrollView" | "NestedScrollView" | "HorizontalScrollView" => {
                ViewNode::scroll_view(id)
            }
            "Toolbar" | "MaterialToolbar" | "ActionBar" => {
                let title = self
                    .resolve_text_attr(elem, "title", Some(attr_ids::TITLE))
                    .unwrap_or_default();
                let mut bar = ViewNode::linear_layout(id, Orientation::Horizontal)
                    .with_size(LayoutSize::MatchParent, LayoutSize::Exact(self.dp_to_px(56.0)))
                    .with_padding(EdgeInsets::symmetric(self.dp_to_px(16.0), self.dp_to_px(12.0)))
                    .with_background(primary_color);
                if !title.is_empty() {
                    bar = bar.with_child(
                        ViewNode::text_view(self.next_auto_id("toolbar_title"), title)
                            .with_font_size(self.dp_to_px(20.0) as f32)
                            .with_bold(true)
                            .with_text_color(ColorRgba::from_argb(0xFF_FF_FF_FF)),
                    );
                }
                bar
            }
            "CardView" | "MaterialCardView" => ViewNode::linear_layout(id, Orientation::Vertical)
                .with_padding(EdgeInsets::all(self.dp_to_px(14.0)))
                .with_gap(self.dp_to_px(8.0))
                .with_background(palette.surface_container)
                .with_border(palette.outline, 1.5)
                .with_corner_radius(self.dp_to_px(12.0) as f32),
            "ConstraintLayout"
            | "RelativeLayout"
            | "CoordinatorLayout"
            | "AppBarLayout"
            | "CollapsingToolbarLayout"
            | "DrawerLayout"
            | "FragmentContainerView"
            | "ViewPager"
            | "ViewPager2"
            | "TextInputLayout"
            | "merge" => ViewNode::linear_layout(id, Orientation::Vertical)
                .with_gap(self.dp_to_px(10.0)),
            "FrameLayout" => ViewNode::frame_layout(id),
            "TextView"
            | "AppCompatTextView"
            | "MaterialTextView"
            | "CheckedTextView"
            | "AutoCompleteTextView" => {
                let text = self
                    .resolve_text_attr(elem, "text", Some(attr_ids::TEXT))
                    .or_else(|| self.resolve_tools_text(elem))
                    .unwrap_or_default();
                let align = resolve_text_align(elem);
                ViewNode::text_view(id, text)
                    .with_align(align)
                    .with_text_color(palette.on_surface)
                    .with_font_size(self.dp_to_px(16.0) as f32)
            }
            "Button"
            | "AppCompatButton"
            | "MaterialButton"
            | "FloatingActionButton"
            | "ExtendedFloatingActionButton"
            | "Chip" => {
                let text = self
                    .resolve_text_attr(elem, "text", Some(attr_ids::TEXT))
                    .or_else(|| {
                        self.resolve_text_attr(
                            elem,
                            "contentDescription",
                            Some(attr_ids::CONTENT_DESCRIPTION),
                        )
                    })
                    .unwrap_or_else(|| "Action".to_string());
                ViewNode::button(id, text)
                    .with_background(primary_color)
                    .with_text_color(if is_light_color(primary_color) {
                        ColorRgba::from_argb(0xFF_0A_0A_0A)
                    } else {
                        ColorRgba::from_argb(0xFF_FF_FF_FF)
                    })
            }
            "EditText" | "AppCompatEditText" | "TextInputEditText" | "SearchView" => {
                let hint = self
                    .resolve_text_attr(elem, "hint", Some(attr_ids::HINT))
                    .unwrap_or_else(|| "Enter text...".to_string());
                let text = self
                    .resolve_text_attr(elem, "text", Some(attr_ids::TEXT))
                    .unwrap_or_default();
                ViewNode::edit_text(id, hint)
                    .with_text(text)
                    .with_background(palette.surface_container)
                    .with_border(palette.outline, 2.0)
                    .with_text_color(palette.on_surface)
            }
            "CheckBox"
            | "AppCompatCheckBox"
            | "MaterialCheckBox"
            | "Switch"
            | "SwitchCompat"
            | "SwitchMaterial"
            | "ToggleButton"
            | "RadioButton" => {
                let text = self
                    .resolve_text_attr(elem, "text", Some(attr_ids::TEXT))
                    .unwrap_or_default();
                let checked = elem
                    .attr("checked", Some(attr_ids::CHECKED))
                    .and_then(AxmlAttribute::as_bool)
                    .unwrap_or(false);
                ViewNode::check_box(id, text, checked).with_text_color(palette.on_surface)
            }
            "ProgressBar" | "SeekBar" | "LinearProgressIndicator" => {
                let max = (elem
                    .attr("max", Some(attr_ids::MAX))
                    .and_then(AxmlAttribute::as_i64)
                    .unwrap_or(100) as i32)
                    .max(1);
                let progress = (elem
                    .attr("progress", Some(attr_ids::PROGRESS))
                    .and_then(AxmlAttribute::as_i64)
                    .unwrap_or_else(|| i64::from(max / 2)) as i32)
                    .clamp(0, max);
                ViewNode::progress_bar(id, progress, max).with_text_color(primary_color)
            }
            "ImageView" | "AppCompatImageView" | "ShapeableImageView" | "ImageButton"
            | "AppCompatImageButton" => {
                let desc = self
                    .resolve_text_attr(
                        elem,
                        "contentDescription",
                        Some(attr_ids::CONTENT_DESCRIPTION),
                    )
                    .unwrap_or_else(|| short_tag.to_string());
                let mut img_node = ViewNode::image_view(id, desc);
                if short_tag.contains("Button") {
                    img_node.clickable = true;
                }
                if let Some(bmp) = self.resolve_image_src(elem) {
                    img_node = img_node.with_bitmap(bmp);
                    img_node.style.background = None;
                }
                if let Some(tint) = self.resolve_color_attr(elem, "tint", Some(attr_ids::TINT)) {
                    if let zydra_fw_ui::WidgetKind::ImageView {
                        tint: ref mut t, ..
                    } = img_node.kind
                    {
                        *t = Some(tint);
                    }
                }
                img_node
            }
            "WebView" => ViewNode::web_view_placeholder(id, "about:blank"),
            "RecyclerView" | "ListView" | "GridView" => {
                let mut list = ViewNode::linear_layout(
                    self.next_auto_id("list_content"),
                    Orientation::Vertical,
                )
                .with_gap(self.dp_to_px(8.0));
                if let Some(item_ref) = elem
                    .attributes
                    .iter()
                    .find(|a| a.name == "listitem")
                    .and_then(AxmlAttribute::as_reference)
                {
                    if let Some((_, path)) = self
                        .resources
                        .get_file_paths(item_ref)
                        .into_iter()
                        .find(|(_, p)| self.res_files.contains_key(p))
                    {
                        if self.visited_layouts.insert(path.clone()) {
                            if let Some(bytes) = self.res_files.get(&path) {
                                if let Ok(doc) = AxmlDocument::parse(bytes) {
                                    for _ in 0..3 {
                                        if let Some(item_node) = self.inflate_element(
                                            &doc.root,
                                            depth + 1,
                                            current_light_bg,
                                        ) {
                                            list.children.push(item_node);
                                        }
                                    }
                                }
                            }
                            self.visited_layouts.remove(&path);
                        }
                    }
                }
                ViewNode::scroll_view(id).with_child(list)
            }
            "View" | "Space" => {
                let mut spacer = ViewNode::frame_layout(id);
                spacer.style.width = LayoutSize::MatchParent;
                spacer.style.height = LayoutSize::Exact(self.dp_to_px(2.0).max(2));
                spacer
            }
            _ => {
                // Unknown custom view: if it has children treat as vertical container; else label/box.
                if !elem.children.is_empty() {
                    ViewNode::linear_layout(id, Orientation::Vertical).with_gap(self.dp_to_px(8.0))
                } else if let Some(text) = self.resolve_text_attr(elem, "text", Some(attr_ids::TEXT))
                {
                    ViewNode::text_view(id, text).with_text_color(palette.on_surface)
                } else {
                    ViewNode::frame_layout(id)
                }
            }
        };

        // Apply layout_width / layout_height / layout_weight
        if let Some(w) = self.resolve_layout_size(elem, "layout_width", Some(attr_ids::LAYOUT_WIDTH))
        {
            node.style.width = w;
        }
        if let Some(h) =
            self.resolve_layout_size(elem, "layout_height", Some(attr_ids::LAYOUT_HEIGHT))
        {
            node.style.height = h;
        }
        if let Some(weight) = elem
            .attr("layout_weight", Some(attr_ids::LAYOUT_WEIGHT))
            .and_then(|a| a.value.as_f32())
        {
            if weight > 0.0 {
                node.style.weight = weight;
            }
        }

        // Apply padding & margins
        if let Some(pad) = self.resolve_padding(elem) {
            node.style.padding = pad;
        }
        if let Some(margin) = self.resolve_margin(elem) {
            node.style.margin = margin;
        }

        // Apply background color / <shape> drawable styling
        if let Some(fill) = bg_style.fill {
            node.style.background = Some(fill);
        }
        if let Some((stroke_color, stroke_w)) = bg_style.stroke {
            node.style.border_color = Some(stroke_color);
            node.style.border_width = stroke_w;
        }
        if let Some(radius) = bg_style.corner_radius {
            node.style.corner_radius = radius;
        }

        // Apply text styling
        if let Some(tc) = self.resolve_color_attr(elem, "textColor", Some(attr_ids::TEXT_COLOR)) {
            node.style.text_color = tc;
        }
        if let Some(ts) = self.resolve_dimension_px(elem, "textSize", Some(attr_ids::TEXT_SIZE)) {
            node.style.font_size = ts.clamp(16.0, 96.0);
        }
        if let Some(style_bits) = elem
            .attr("textStyle", Some(attr_ids::TEXT_STYLE))
            .and_then(AxmlAttribute::as_i64)
        {
            node.style.bold = (style_bits & 0x1) != 0;
        }

        // Visibility, clickable, enabled, contentDescription
        if let Some(vis) = elem
            .attr("visibility", Some(attr_ids::VISIBILITY))
            .and_then(AxmlAttribute::as_i64)
        {
            node.style.visibility = match vis {
                0 => Visibility::Visible,
                4 => Visibility::Invisible,
                8 => Visibility::Gone,
                _ => Visibility::Visible,
            };
        }
        if let Some(clickable) = elem
            .attr("clickable", Some(attr_ids::CLICKABLE))
            .and_then(AxmlAttribute::as_bool)
        {
            node.clickable = clickable;
        }
        if let Some(enabled) = elem
            .attr("enabled", Some(attr_ids::ENABLED))
            .and_then(AxmlAttribute::as_bool)
        {
            node.enabled = enabled;
        }
        if let Some(desc) = self.resolve_text_attr(
            elem,
            "contentDescription",
            Some(attr_ids::CONTENT_DESCRIPTION),
        ) {
            node.content_desc = desc;
        }

        // Pass `TextInputLayout` hint down to its child EditText if needed.
        let parent_hint = if short_tag == "TextInputLayout" {
            self.resolve_text_attr(elem, "hint", Some(attr_ids::HINT))
        } else {
            None
        };

        // Inflate children recursively
        for child_elem in &elem.children {
            if let Some(mut child_node) =
                self.inflate_element(child_elem, depth + 1, current_light_bg)
            {
                if let Some(ref hint) = parent_hint {
                    if let zydra_fw_ui::WidgetKind::EditText {
                        hint: ref mut child_hint,
                        ..
                    } = child_node.kind
                    {
                        if child_hint.is_empty() || child_hint == "Enter text..." {
                            *child_hint = hint.clone();
                        }
                    }
                }
                node.children.push(child_node);
            }
        }

        // If `ScrollView` has >1 direct child, wrap children in a vertical LinearLayout so all render.
        if matches!(node.kind, zydra_fw_ui::WidgetKind::ScrollView { .. }) && node.children.len() > 1
        {
            let kids = std::mem::take(&mut node.children);
            let wrapper = ViewNode::linear_layout(
                self.next_auto_id("scroll_inner"),
                Orientation::Vertical,
            )
            .with_size(LayoutSize::MatchParent, LayoutSize::WrapContent)
            .with_gap(self.dp_to_px(8.0))
            .with_children(kids);
            node.children.push(wrapper);
        }

        Some(node)
    }

    fn resolve_view_id(&mut self, elem: &AxmlElement, fallback_tag: &str) -> String {
        if let Some(attr) = elem.attr("id", Some(attr_ids::ID)) {
            if let Some(res_id) = attr.as_reference() {
                if let Some(name) = self.resources.get_entry_name(res_id) {
                    if !name.is_empty() {
                        return name.to_string();
                    }
                }
                return format!("id_{res_id:08x}");
            }
            if let Some(raw) = attr.as_str() {
                let cleaned = raw
                    .trim_start_matches("@+id/")
                    .trim_start_matches("@id/");
                if !cleaned.is_empty() {
                    return cleaned.to_string();
                }
            }
        }
        self.next_auto_id(&fallback_tag.to_ascii_lowercase())
    }

    fn resolve_text_attr(
        &self,
        elem: &AxmlElement,
        name: &str,
        res_id: Option<u32>,
    ) -> Option<String> {
        let attr = elem.attr(name, res_id)?;
        if let Some(id) = attr.as_reference() {
            if let Some(s) = self.resources.get_string(id) {
                return Some(s.to_string());
            }
        }
        attr.as_str().map(ToString::to_string)
    }

    fn resolve_tools_text(&self, elem: &AxmlElement) -> Option<String> {
        elem.attributes
            .iter()
            .find(|a| {
                a.name == "text"
                    && a.namespace
                        .as_deref()
                        .is_some_and(|ns| ns.contains("tools"))
            })
            .and_then(|a| {
                if let Some(id) = a.as_reference() {
                    self.resources.get_string(id).map(ToString::to_string)
                } else {
                    a.as_str().map(ToString::to_string)
                }
            })
    }

    fn resolve_color_attr(
        &self,
        elem: &AxmlElement,
        name: &str,
        res_id: Option<u32>,
    ) -> Option<ColorRgba> {
        let attr = elem.attr(name, res_id)?;
        if let Some(id) = attr.as_reference() {
            return self.resources.get_color(id).map(ColorRgba::from_argb);
        }
        attr.value.as_color_argb().map(ColorRgba::from_argb)
    }

    fn resolve_dimension_px(
        &self,
        elem: &AxmlElement,
        name: &str,
        res_id: Option<u32>,
    ) -> Option<f32> {
        let attr = elem.attr(name, res_id)?;
        if let Some(id) = attr.as_reference() {
            return self.resources.get_dimension_px(id, self.density_dpi);
        }
        attr.value.decode_dimension_px(self.density_dpi)
    }

    fn resolve_layout_size(
        &self,
        elem: &AxmlElement,
        name: &str,
        res_id: Option<u32>,
    ) -> Option<LayoutSize> {
        let attr = elem.attr(name, res_id)?;
        match &attr.value {
            TypedValue::IntDec(-1) | TypedValue::IntHex(0xFFFF_FFFF) => {
                Some(LayoutSize::MatchParent)
            }
            TypedValue::IntDec(-2) | TypedValue::IntHex(0xFFFF_FFFE) => {
                Some(LayoutSize::WrapContent)
            }
            TypedValue::Dimension(_) => attr
                .value
                .decode_dimension_px(self.density_dpi)
                .map(|px| LayoutSize::Exact(px.round().max(0.0) as i32)),
            TypedValue::Reference(id) => self
                .resources
                .get_dimension_px(*id, self.density_dpi)
                .map(|px| LayoutSize::Exact(px.round().max(0.0) as i32)),
            TypedValue::String(s) => match s.as_str() {
                "match_parent" | "fill_parent" => Some(LayoutSize::MatchParent),
                "wrap_content" => Some(LayoutSize::WrapContent),
                _ => attr
                    .value
                    .decode_dimension_px(self.density_dpi)
                    .map(|px| LayoutSize::Exact(px.round().max(0.0) as i32)),
            },
            _ => None,
        }
    }

    fn resolve_padding(&self, elem: &AxmlElement) -> Option<EdgeInsets> {
        let mut any = false;
        let mut pad = EdgeInsets::zero();
        if let Some(all) = self.resolve_dimension_px(elem, "padding", Some(attr_ids::PADDING)) {
            let v = all.round().max(0.0) as i32;
            pad = EdgeInsets::all(v);
            any = true;
        }
        if let Some(h) = self.resolve_dimension_px(elem, "paddingHorizontal", None) {
            let v = h.round().max(0.0) as i32;
            pad.left = v;
            pad.right = v;
            any = true;
        }
        if let Some(v) = self.resolve_dimension_px(elem, "paddingVertical", None) {
            let px = v.round().max(0.0) as i32;
            pad.top = px;
            pad.bottom = px;
            any = true;
        }
        if let Some(l) = self
            .resolve_dimension_px(elem, "paddingLeft", Some(attr_ids::PADDING_LEFT))
            .or_else(|| self.resolve_dimension_px(elem, "paddingStart", Some(attr_ids::PADDING_START)))
        {
            pad.left = l.round().max(0.0) as i32;
            any = true;
        }
        if let Some(t) = self.resolve_dimension_px(elem, "paddingTop", Some(attr_ids::PADDING_TOP))
        {
            pad.top = t.round().max(0.0) as i32;
            any = true;
        }
        if let Some(r) = self
            .resolve_dimension_px(elem, "paddingRight", Some(attr_ids::PADDING_RIGHT))
            .or_else(|| self.resolve_dimension_px(elem, "paddingEnd", Some(attr_ids::PADDING_END)))
        {
            pad.right = r.round().max(0.0) as i32;
            any = true;
        }
        if let Some(b) =
            self.resolve_dimension_px(elem, "paddingBottom", Some(attr_ids::PADDING_BOTTOM))
        {
            pad.bottom = b.round().max(0.0) as i32;
            any = true;
        }
        any.then_some(pad)
    }

    fn resolve_margin(&self, elem: &AxmlElement) -> Option<EdgeInsets> {
        let mut any = false;
        let mut m = EdgeInsets::zero();
        if let Some(all) =
            self.resolve_dimension_px(elem, "layout_margin", Some(attr_ids::LAYOUT_MARGIN))
        {
            let v = all.round().max(0.0) as i32;
            m = EdgeInsets::all(v);
            any = true;
        }
        if let Some(h) = self.resolve_dimension_px(elem, "layout_marginHorizontal", None) {
            let v = h.round().max(0.0) as i32;
            m.left = v;
            m.right = v;
            any = true;
        }
        if let Some(v) = self.resolve_dimension_px(elem, "layout_marginVertical", None) {
            let px = v.round().max(0.0) as i32;
            m.top = px;
            m.bottom = px;
            any = true;
        }
        if let Some(l) = self
            .resolve_dimension_px(elem, "layout_marginLeft", Some(attr_ids::LAYOUT_MARGIN_LEFT))
            .or_else(|| {
                self.resolve_dimension_px(
                    elem,
                    "layout_marginStart",
                    Some(attr_ids::LAYOUT_MARGIN_START),
                )
            })
        {
            m.left = l.round().max(0.0) as i32;
            any = true;
        }
        if let Some(t) =
            self.resolve_dimension_px(elem, "layout_marginTop", Some(attr_ids::LAYOUT_MARGIN_TOP))
        {
            m.top = t.round().max(0.0) as i32;
            any = true;
        }
        if let Some(r) = self
            .resolve_dimension_px(
                elem,
                "layout_marginRight",
                Some(attr_ids::LAYOUT_MARGIN_RIGHT),
            )
            .or_else(|| {
                self.resolve_dimension_px(
                    elem,
                    "layout_marginEnd",
                    Some(attr_ids::LAYOUT_MARGIN_END),
                )
            })
        {
            m.right = r.round().max(0.0) as i32;
            any = true;
        }
        if let Some(b) = self.resolve_dimension_px(
            elem,
            "layout_marginBottom",
            Some(attr_ids::LAYOUT_MARGIN_BOTTOM),
        ) {
            m.bottom = b.round().max(0.0) as i32;
            any = true;
        }
        any.then_some(m)
    }

    fn resolve_background(&self, elem: &AxmlElement) -> ShapeDrawableStyle {
        let Some(attr) = elem.attr("background", Some(attr_ids::BACKGROUND)) else {
            return ShapeDrawableStyle::default();
        };
        if let Some(argb) = attr.value.as_color_argb() {
            return ShapeDrawableStyle {
                fill: Some(ColorRgba::from_argb(argb)),
                ..Default::default()
            };
        }
        if let Some(res_id) = attr.as_reference() {
            if let Some(argb) = self.resources.get_color(res_id) {
                return ShapeDrawableStyle {
                    fill: Some(ColorRgba::from_argb(argb)),
                    ..Default::default()
                };
            }
            // Try parsing a binary AXML `<shape>` drawable!
            for (_, path) in self.resources.get_file_paths(res_id) {
                if path.to_ascii_lowercase().ends_with(".xml") {
                    if let Some(raw) = self.res_files.get(&path) {
                        if let Ok(doc) = AxmlDocument::parse(raw) {
                            if let Some(shape) = self.parse_shape_drawable(&doc.root) {
                                return shape;
                            }
                        }
                    }
                }
            }
        }
        ShapeDrawableStyle::default()
    }

    fn parse_shape_drawable(&self, elem: &AxmlElement) -> Option<ShapeDrawableStyle> {
        let mut style = ShapeDrawableStyle::default();
        let target = if elem.name == "shape" {
            elem
        } else if let Some(child_shape) = elem.children.iter().find(|c| c.name == "shape") {
            child_shape
        } else if let Some(item_shape) = elem
            .children
            .iter()
            .find_map(|c| c.children.iter().find(|g| g.name == "shape"))
        {
            item_shape
        } else {
            return None;
        };

        for child in &target.children {
            match child.name.as_str() {
                "solid" => {
                    if let Some(c) = self.resolve_color_attr(child, "color", Some(attr_ids::COLOR))
                    {
                        style.fill = Some(c);
                    }
                }
                "corners" => {
                    if let Some(r) =
                        self.resolve_dimension_px(child, "radius", Some(attr_ids::RADIUS))
                    {
                        style.corner_radius = Some(r.max(0.0));
                    }
                }
                "stroke" => {
                    let c = self.resolve_color_attr(child, "color", Some(attr_ids::COLOR));
                    let w = self
                        .resolve_dimension_px(child, "width", Some(attr_ids::WIDTH))
                        .unwrap_or(2.0);
                    if let Some(col) = c {
                        style.stroke = Some((col, w.max(1.0)));
                    }
                }
                _ => {}
            }
        }
        (style.fill.is_some() || style.stroke.is_some() || style.corner_radius.is_some())
            .then_some(style)
    }

    fn resolve_image_src(&mut self, elem: &AxmlElement) -> Option<Arc<DecodedBitmap>> {
        let res_id = elem
            .attr("src", Some(attr_ids::SRC))
            .or_else(|| elem.attr("srcCompat", None))
            .and_then(AxmlAttribute::as_reference)?;
        if let Some(cached) = self.decoded_cache.get(&res_id) {
            return cached.clone();
        }
        let decoded = self
            .resolve_drawable_bytes_from_parts(res_id, 0)
            .and_then(|bytes| decode_bitmap_bytes(bytes, MAX_DECODED_BITMAP_DIM));
        self.decoded_cache.insert(res_id, decoded.clone());
        decoded
    }

    fn resolve_drawable_bytes_from_parts(&self, res_id: u32, depth: usize) -> Option<&'a [u8]> {
        if depth > 4 || res_id == 0 {
            return None;
        }
        let mut best_raster: Option<(i32, &'a [u8])> = None;
        let mut xml_paths = Vec::new();
        for (density, path) in self.resources.get_file_paths(res_id) {
            let Some(bytes) = self.res_files.get(&path) else {
                continue;
            };
            let lower = path.to_ascii_lowercase();
            if lower.ends_with(".png")
                || lower.ends_with(".webp")
                || lower.ends_with(".jpg")
                || lower.ends_with(".jpeg")
            {
                let mut score = if density > 0 && density < 0xFFFE {
                    i32::from(density)
                } else {
                    200
                };
                if lower.ends_with(".png") || lower.ends_with(".webp") {
                    score += 20;
                }
                if lower.ends_with(".9.png") {
                    score -= 100;
                }
                if best_raster.is_none_or(|(b, _)| score > b) {
                    best_raster = Some((score, bytes.as_slice()));
                }
            } else if lower.ends_with(".xml") {
                xml_paths.push(path);
            }
        }
        if let Some((_, bytes)) = best_raster {
            return Some(bytes);
        }
        for xml_path in xml_paths {
            let Some(raw) = self.res_files.get(&xml_path) else {
                continue;
            };
            let Ok(doc) = AxmlDocument::parse(raw) else {
                continue;
            };
            for child in &doc.root.children {
                if let Some(next_id) = child
                    .attr("drawable", Some(attr_ids::DRAWABLE))
                    .or_else(|| child.attr("src", Some(attr_ids::SRC)))
                    .and_then(AxmlAttribute::as_reference)
                {
                    if next_id != res_id {
                        if let Some(found) =
                            self.resolve_drawable_bytes_from_parts(next_id, depth + 1)
                        {
                            return Some(found);
                        }
                    }
                }
            }
        }
        None
    }
}

fn resolve_text_align(elem: &AxmlElement) -> TextAlign {
    let Some(g) = elem
        .attr("gravity", Some(attr_ids::GRAVITY))
        .and_then(AxmlAttribute::as_i64)
    else {
        return TextAlign::Start;
    };
    let h_bits = g & 0x07;
    if h_bits == 0x01 || (g & 0x11) == 0x11 {
        TextAlign::Center
    } else if h_bits == 0x05 {
        TextAlign::End
    } else {
        TextAlign::Start
    }
}

fn is_light_color(c: ColorRgba) -> bool {
    if c.a < 64 {
        return false;
    }
    let lum = 0.299 * f32::from(c.r) + 0.587 * f32::from(c.g) + 0.114 * f32::from(c.b);
    lum >= 150.0
}

fn has_renderable_content(node: &ViewNode) -> bool {
    match &node.kind {
        zydra_fw_ui::WidgetKind::TextView { text, .. } => !text.trim().is_empty(),
        zydra_fw_ui::WidgetKind::Button { .. }
        | zydra_fw_ui::WidgetKind::EditText { .. }
        | zydra_fw_ui::WidgetKind::CheckBox { .. }
        | zydra_fw_ui::WidgetKind::ProgressBar { .. }
        | zydra_fw_ui::WidgetKind::WebViewPlaceholder { .. } => true,
        zydra_fw_ui::WidgetKind::ImageView { bitmap, .. } => bitmap.is_some(),
        _ => node.children.iter().any(has_renderable_content),
    }
}

fn extract_html_preview(html: &str, fallback_title: &str) -> (String, Vec<String>) {
    let lower = html.to_ascii_lowercase();
    let title = if let Some(start) = lower.find("<title>") {
        let content_start = start + 7;
        lower
            .get(content_start..)
            .and_then(|rest| rest.find("</title>"))
            .and_then(|rel_end| html.get(content_start..content_start + rel_end))
            .map(str::trim)
            .filter(|inner| !inner.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| fallback_title.to_string())
    } else {
        fallback_title.to_string()
    };

    // Strip `<script>` / `<style>` blocks and tags to extract readable preview text.
    let mut lines = Vec::new();
    let mut in_tag = false;
    let mut buf = String::new();
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                if !buf.trim().is_empty() {
                    let s = buf.trim().to_string();
                    if s.len() >= 2 && s.len() <= 120 && !s.contains('{') && !s.contains("function(")
                    {
                        lines.push(s);
                    }
                    buf.clear();
                }
            }
            '>' => in_tag = false,
            _ if !in_tag => buf.push(ch),
            _ => {}
        }
        if lines.len() >= 8 {
            break;
        }
    }
    (title, lines)
}
