//! Clean-room Binary Android XML (`AndroidManifest.xml` AXML) parser, manifest extractor,
//! and binary AXML encoder.

use crate::arsc::ResourceTable;
use crate::chunk::{
    read_i32_le, read_u16_le, read_u32_le, ChunkHeader, StringPool, TypedValue,
    RES_STRING_POOL_TYPE, RES_XML_CDATA_TYPE, RES_XML_END_ELEMENT_TYPE,
    RES_XML_END_NAMESPACE_TYPE, RES_XML_RESOURCE_MAP_TYPE, RES_XML_START_ELEMENT_TYPE,
    RES_XML_START_NAMESPACE_TYPE, RES_XML_TYPE, TYPE_ATTRIBUTE, TYPE_DIMENSION, TYPE_FLOAT,
    TYPE_FRACTION, TYPE_INT_BOOLEAN, TYPE_INT_COLOR_ARGB4, TYPE_INT_COLOR_ARGB8,
    TYPE_INT_COLOR_RGB4, TYPE_INT_COLOR_RGB8, TYPE_INT_DEC, TYPE_INT_HEX, TYPE_NULL,
    TYPE_REFERENCE, TYPE_STRING,
};
use serde::{Deserialize, Serialize};
use zydra_types::{ZydraError, ZydraResult};

/// Canonical Android XML namespace URI.
pub const ANDROID_NS_URI: &str = "http://schemas.android.com/apk/res/android";

/// Android framework attribute resource IDs (`android.R.attr.*`).
pub mod attr_ids {
    pub const THEME: u32 = 0x0101_0000;
    pub const LABEL: u32 = 0x0101_0001;
    pub const ICON: u32 = 0x0101_0002;
    pub const NAME: u32 = 0x0101_0003;
    pub const ENABLED: u32 = 0x0101_000e;
    pub const DEBUGGABLE: u32 = 0x0101_000f;
    pub const EXPORTED: u32 = 0x0101_0010;
    pub const TEXT_SIZE: u32 = 0x0101_0095;
    pub const TEXT_STYLE: u32 = 0x0101_0097;
    pub const TEXT_COLOR: u32 = 0x0101_0098;
    pub const GRAVITY: u32 = 0x0101_00af;
    pub const LAYOUT_GRAVITY: u32 = 0x0101_00b3;
    pub const ORIENTATION: u32 = 0x0101_00c4;
    pub const ID: u32 = 0x0101_00d0;
    pub const BACKGROUND: u32 = 0x0101_00d4;
    pub const PADDING: u32 = 0x0101_00d5;
    pub const PADDING_LEFT: u32 = 0x0101_00d6;
    pub const PADDING_TOP: u32 = 0x0101_00d7;
    pub const PADDING_RIGHT: u32 = 0x0101_00d8;
    pub const PADDING_BOTTOM: u32 = 0x0101_00d9;
    pub const VISIBILITY: u32 = 0x0101_00dc;
    pub const CLICKABLE: u32 = 0x0101_00e5;
    pub const LAYOUT: u32 = 0x0101_00f2;
    pub const LAYOUT_WIDTH: u32 = 0x0101_00f4;
    pub const LAYOUT_HEIGHT: u32 = 0x0101_00f5;
    pub const LAYOUT_MARGIN: u32 = 0x0101_00f6;
    pub const LAYOUT_MARGIN_LEFT: u32 = 0x0101_00f7;
    pub const LAYOUT_MARGIN_TOP: u32 = 0x0101_00f8;
    pub const LAYOUT_MARGIN_RIGHT: u32 = 0x0101_00f9;
    pub const LAYOUT_MARGIN_BOTTOM: u32 = 0x0101_00fa;
    pub const CHECKED: u32 = 0x0101_0106;
    pub const SRC: u32 = 0x0101_0119;
    pub const TINT: u32 = 0x0101_0121;
    pub const MAX: u32 = 0x0101_0136;
    pub const PROGRESS: u32 = 0x0101_0137;
    pub const TEXT: u32 = 0x0101_014f;
    pub const HINT: u32 = 0x0101_0150;
    pub const WIDTH: u32 = 0x0101_0159;
    pub const LAYOUT_WEIGHT: u32 = 0x0101_0181;
    pub const DRAWABLE: u32 = 0x0101_0199;
    pub const COLOR: u32 = 0x0101_01a5;
    pub const RADIUS: u32 = 0x0101_01a8;
    pub const TITLE: u32 = 0x0101_01e1;
    pub const MIN_SDK_VERSION: u32 = 0x0101_020c;
    pub const VERSION_CODE: u32 = 0x0101_021b;
    pub const VERSION_NAME: u32 = 0x0101_021c;
    pub const TARGET_SDK_VERSION: u32 = 0x0101_0270;
    pub const CONTENT_DESCRIPTION: u32 = 0x0101_0273;
    pub const PADDING_START: u32 = 0x0101_03b3;
    pub const PADDING_END: u32 = 0x0101_03b4;
    pub const LAYOUT_MARGIN_START: u32 = 0x0101_03b5;
    pub const LAYOUT_MARGIN_END: u32 = 0x0101_03b6;
    pub const TARGET_ACTIVITY: u32 = 0x0101_0402;
    pub const VERSION_CODE_MAJOR: u32 = 0x0101_0576;
}

/// Intent action / category constants for launcher activity resolution.
pub const ACTION_MAIN: &str = "android.intent.action.MAIN";
pub const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";

/// Single XML attribute parsed from an AXML `START_ELEMENT` chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxmlAttribute {
    pub namespace: Option<String>,
    pub name: String,
    pub resource_id: Option<u32>,
    pub raw_value: Option<String>,
    pub value: TypedValue,
}

impl AxmlAttribute {
    pub fn as_str(&self) -> Option<&str> {
        self.value.as_str().or(self.raw_value.as_deref())
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.value
            .as_i64()
            .or_else(|| self.as_str().and_then(|s| s.parse::<i64>().ok()))
    }

    pub fn as_u32(&self) -> Option<u32> {
        self.as_i64().and_then(|v| u32::try_from(v).ok())
    }

    pub fn as_bool(&self) -> Option<bool> {
        self.value.as_bool().or_else(|| {
            self.as_str().and_then(|s| match s {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            })
        })
    }

    pub fn as_reference(&self) -> Option<u32> {
        self.value.as_reference()
    }
}

/// Element node in a parsed AXML document tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxmlElement {
    pub namespace: Option<String>,
    pub name: String,
    pub attributes: Vec<AxmlAttribute>,
    pub children: Vec<AxmlElement>,
    pub text: Option<String>,
}

impl AxmlElement {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            namespace: None,
            name: name.into(),
            attributes: Vec::new(),
            children: Vec::new(),
            text: None,
        }
    }

    /// Find an attribute by name or Android attribute resource ID.
    pub fn attr(&self, name: &str, res_id: Option<u32>) -> Option<&AxmlAttribute> {
        if let Some(id) = res_id {
            if let Some(found) = self.attributes.iter().find(|a| a.resource_id == Some(id)) {
                return Some(found);
            }
        }
        self.attributes.iter().find(|a| a.name == name)
    }

    /// Iterate direct child elements with a specific tag name.
    pub fn children_named<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a AxmlElement> {
        self.children.iter().filter(move |c| c.name == tag)
    }
}

/// Parsed Binary Android XML document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AxmlDocument {
    pub strings: Vec<String>,
    pub resource_map: Vec<u32>,
    pub root: AxmlElement,
}

impl AxmlDocument {
    /// Parse a binary Android XML (`RES_XML_TYPE`) buffer into an `AxmlDocument`.
    pub fn parse(data: &[u8]) -> ZydraResult<Self> {
        let root_hdr = ChunkHeader::parse(data, 0)?;
        if root_hdr.chunk_type != RES_XML_TYPE {
            return Err(ZydraError::Format(format!(
                "expected RES_XML_TYPE (0x0003), got 0x{:04x}",
                root_hdr.chunk_type
            )));
        }

        let doc_end = root_hdr.chunk_size as usize;
        let mut string_pool = StringPool::default();
        let mut resource_map: Vec<u32> = Vec::new();
        let mut stack: Vec<AxmlElement> = Vec::new();
        let mut finished_root: Option<AxmlElement> = None;

        let mut cursor = usize::from(root_hdr.header_size);
        while cursor + 8 <= doc_end {
            let hdr = ChunkHeader::parse(data, cursor)?;
            let chunk_end = cursor + hdr.chunk_size as usize;
            let chunk = &data[cursor..chunk_end];

            match hdr.chunk_type {
                RES_STRING_POOL_TYPE => {
                    string_pool = StringPool::parse(chunk)?;
                }
                RES_XML_RESOURCE_MAP_TYPE => {
                    let body_start = usize::from(hdr.header_size);
                    let count = (chunk.len().saturating_sub(body_start)) / 4;
                    resource_map.clear();
                    resource_map.reserve(count);
                    for i in 0..count {
                        resource_map.push(read_u32_le(chunk, body_start + i * 4)?);
                    }
                }
                RES_XML_START_NAMESPACE_TYPE | RES_XML_END_NAMESPACE_TYPE => {
                    // Namespace bindings; full namespace URIs are directly indexed in element/attr ns.
                }
                RES_XML_START_ELEMENT_TYPE => {
                    let body = usize::from(hdr.header_size);
                    if body + 20 > chunk.len() {
                        return Err(ZydraError::Format(
                            "truncated RES_XML_START_ELEMENT_TYPE chunk".to_string(),
                        ));
                    }
                    let ns_idx = read_i32_le(chunk, body)?;
                    let name_idx = read_i32_le(chunk, body + 4)?;
                    let attr_start = usize::from(read_u16_le(chunk, body + 8)?);
                    let attr_size = usize::from(read_u16_le(chunk, body + 10)?);
                    let attr_count = usize::from(read_u16_le(chunk, body + 12)?);

                    let name = string_pool
                        .get_signed(name_idx)
                        .ok_or_else(|| {
                            ZydraError::Format(format!(
                                "invalid element name string index {name_idx}"
                            ))
                        })?
                        .to_string();
                    let namespace = string_pool.get_signed(ns_idx).map(ToString::to_string);

                    let mut attributes = Vec::with_capacity(attr_count);
                    if attr_count > 0 {
                        if attr_size < 20 {
                            return Err(ZydraError::Format(format!(
                                "invalid AXML attribute_size {attr_size} < 20"
                            )));
                        }
                        for i in 0..attr_count {
                            let pos = body
                                .checked_add(attr_start)
                                .and_then(|b| b.checked_add(i * attr_size))
                                .ok_or_else(|| {
                                    ZydraError::Format("AXML attribute offset overflow".into())
                                })?;
                            if pos + 20 > chunk.len() {
                                return Err(ZydraError::Format(format!(
                                    "truncated AXML attribute {i} on element <{name}>"
                                )));
                            }
                            let a_ns_idx = read_i32_le(chunk, pos)?;
                            let a_name_idx = read_i32_le(chunk, pos + 4)?;
                            let a_raw_idx = read_i32_le(chunk, pos + 8)?;
                            let value = TypedValue::parse(chunk, pos + 12, &string_pool)?;

                            let a_name = string_pool
                                .get_signed(a_name_idx)
                                .unwrap_or_default()
                                .to_string();
                            let a_ns = string_pool.get_signed(a_ns_idx).map(ToString::to_string);
                            let a_raw = string_pool.get_signed(a_raw_idx).map(ToString::to_string);
                            let resource_id = if a_name_idx >= 0 {
                                resource_map.get(a_name_idx as usize).copied()
                            } else {
                                None
                            };

                            attributes.push(AxmlAttribute {
                                namespace: a_ns,
                                name: a_name,
                                resource_id,
                                raw_value: a_raw,
                                value,
                            });
                        }
                    }

                    stack.push(AxmlElement {
                        namespace,
                        name,
                        attributes,
                        children: Vec::new(),
                        text: None,
                    });
                }
                RES_XML_END_ELEMENT_TYPE => {
                    let elem = stack.pop().ok_or_else(|| {
                        ZydraError::Format("unbalanced RES_XML_END_ELEMENT_TYPE".to_string())
                    })?;
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(elem);
                    } else if finished_root.is_none() {
                        finished_root = Some(elem);
                    }
                }
                RES_XML_CDATA_TYPE => {
                    let body = usize::from(hdr.header_size);
                    if body + 4 <= chunk.len() {
                        let data_idx = read_i32_le(chunk, body)?;
                        if let (Some(text), Some(top)) =
                            (string_pool.get_signed(data_idx), stack.last_mut())
                        {
                            top.text.get_or_insert_with(String::new).push_str(text);
                        }
                    }
                }
                _ => {
                    // Ignore unknown XML chunk types cleanly.
                }
            }

            if hdr.chunk_size == 0 {
                break;
            }
            cursor = chunk_end;
        }

        // Flush any unclosed root if truncated slightly at EOF.
        let root = finished_root
            .or_else(|| {
                while stack.len() > 1 {
                    let child = stack.pop().unwrap();
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(child);
                    }
                }
                stack.pop()
            })
            .ok_or_else(|| ZydraError::Format("AXML document contains no root element".into()))?;

        Ok(Self {
            strings: string_pool.strings,
            resource_map,
            root,
        })
    }
}

/// Parsed `<application>` metadata from `AndroidManifest.xml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationInfo {
    pub name: Option<String>,
    pub label: Option<String>,
    pub label_res_id: Option<u32>,
    pub icon_res_id: Option<u32>,
    pub debuggable: Option<bool>,
}

/// Parsed `<intent-filter>` actions and categories.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentFilter {
    pub actions: Vec<String>,
    pub categories: Vec<String>,
}

impl IntentFilter {
    pub fn is_main_launcher(&self) -> bool {
        self.actions.iter().any(|a| a == ACTION_MAIN)
            && self.categories.iter().any(|c| c == CATEGORY_LAUNCHER)
    }
}

/// Parsed `<activity>` or `<activity-alias>` entry from `AndroidManifest.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityInfo {
    /// Fully qualified Java class name (e.g. `"com.example.app.MainActivity"`).
    pub name: String,
    /// Raw `android:name` attribute value as written in the manifest.
    pub raw_name: String,
    pub label: Option<String>,
    pub label_res_id: Option<u32>,
    pub exported: Option<bool>,
    pub intent_filters: Vec<IntentFilter>,
    pub is_launcher: bool,
    /// Present for `<activity-alias>` entries pointing to a target activity.
    pub target_activity: Option<String>,
}

/// Structured Android manifest parsed from binary `AndroidManifest.xml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidManifest {
    pub package: String,
    pub split: Option<String>,
    pub version_code: i64,
    pub version_name: String,
    pub min_sdk_version: Option<u32>,
    pub target_sdk_version: Option<u32>,
    pub uses_permissions: Vec<String>,
    pub application: ApplicationInfo,
    pub activities: Vec<ActivityInfo>,
    pub main_activity: Option<String>,
    #[serde(default)]
    pub providers: Vec<String>,
}

impl AndroidManifest {
    /// Parse a binary AXML `AndroidManifest.xml` buffer into `AndroidManifest`.
    pub fn parse(data: &[u8]) -> ZydraResult<Self> {
        let doc = AxmlDocument::parse(data)?;
        Self::from_axml(&doc)
    }

    /// Extract structured manifest fields from an already-parsed `AxmlDocument`.
    pub fn from_axml(doc: &AxmlDocument) -> ZydraResult<Self> {
        let root = &doc.root;
        if root.name != "manifest" {
            return Err(ZydraError::Format(format!(
                "expected <manifest> root element, got <{}>",
                root.name
            )));
        }

        let package = root
            .attr("package", None)
            .and_then(AxmlAttribute::as_str)
            .ok_or_else(|| ZydraError::Format("<manifest> is missing 'package' attribute".into()))?
            .to_string();

        let split = root
            .attr("split", None)
            .and_then(AxmlAttribute::as_str)
            .map(ToString::to_string);

        let version_code_low = root
            .attr("versionCode", Some(attr_ids::VERSION_CODE))
            .and_then(AxmlAttribute::as_i64)
            .unwrap_or(0);
        let version_code_major = root
            .attr("versionCodeMajor", Some(attr_ids::VERSION_CODE_MAJOR))
            .and_then(AxmlAttribute::as_i64)
            .unwrap_or(0);
        let version_code = (version_code_major << 32) | (version_code_low & 0xFFFF_FFFF);

        let version_name = root
            .attr("versionName", Some(attr_ids::VERSION_NAME))
            .and_then(AxmlAttribute::as_str)
            .unwrap_or_default()
            .to_string();

        let mut min_sdk_version = None;
        let mut target_sdk_version = None;
        for uses_sdk in root.children_named("uses-sdk") {
            if let Some(v) = uses_sdk
                .attr("minSdkVersion", Some(attr_ids::MIN_SDK_VERSION))
                .and_then(AxmlAttribute::as_u32)
            {
                min_sdk_version = Some(v);
            }
            if let Some(v) = uses_sdk
                .attr("targetSdkVersion", Some(attr_ids::TARGET_SDK_VERSION))
                .and_then(AxmlAttribute::as_u32)
            {
                target_sdk_version = Some(v);
            }
        }

        let mut uses_permissions = Vec::new();
        for perm in root
            .children_named("uses-permission")
            .chain(root.children_named("uses-permission-sdk-23"))
        {
            if let Some(name) = perm
                .attr("name", Some(attr_ids::NAME))
                .and_then(AxmlAttribute::as_str)
            {
                if !uses_permissions.iter().any(|p| p == name) {
                    uses_permissions.push(name.to_string());
                }
            }
        }

        let mut application = ApplicationInfo::default();
        let mut activities = Vec::new();
        let mut providers = Vec::new();

        if let Some(app_elem) = root.children_named("application").next() {
            application.name = app_elem
                .attr("name", Some(attr_ids::NAME))
                .and_then(AxmlAttribute::as_str)
                .map(|raw| qualify_class_name(&package, raw));

            if let Some(lbl_attr) = app_elem.attr("label", Some(attr_ids::LABEL)) {
                application.label = lbl_attr.as_str().map(ToString::to_string);
                application.label_res_id = lbl_attr.as_reference();
            }
            application.icon_res_id = app_elem
                .attr("icon", Some(attr_ids::ICON))
                .and_then(AxmlAttribute::as_reference);
            application.debuggable = app_elem
                .attr("debuggable", Some(attr_ids::DEBUGGABLE))
                .and_then(AxmlAttribute::as_bool);

            for act_elem in app_elem
                .children_named("activity")
                .chain(app_elem.children_named("activity-alias"))
            {
                if let Some(info) = parse_activity_element(&package, act_elem) {
                    activities.push(info);
                }
            }

            for prov_elem in app_elem.children_named("provider") {
                if let Some(raw_name) = prov_elem
                    .attr("name", Some(attr_ids::NAME))
                    .and_then(AxmlAttribute::as_str)
                {
                    let qualified = qualify_class_name(&package, raw_name);
                    if !providers.contains(&qualified) {
                        providers.push(qualified);
                    }
                }
            }
        }

        let main_activity = activities.iter().find(|a| a.is_launcher).map(|a| {
            a.target_activity
                .clone()
                .unwrap_or_else(|| a.name.clone())
        });

        Ok(Self {
            package,
            split,
            version_code,
            version_name,
            min_sdk_version,
            target_sdk_version,
            uses_permissions,
            application,
            activities,
            main_activity,
            providers,
        })
    }

    /// Resolve `@string/...` resource IDs (such as `application.label` and activity labels)
    /// using a parsed `ResourceTable`.
    pub fn resolve_resources(&mut self, table: &ResourceTable) {
        if self.application.label.is_none() {
            if let Some(id) = self.application.label_res_id {
                if let Some(resolved) = table.get_string(id) {
                    self.application.label = Some(resolved.to_string());
                }
            }
        }
        for act in &mut self.activities {
            if act.label.is_none() {
                if let Some(id) = act.label_res_id {
                    if let Some(resolved) = table.get_string(id) {
                        act.label = Some(resolved.to_string());
                    }
                }
            }
        }
    }
}

fn parse_activity_element(package: &str, elem: &AxmlElement) -> Option<ActivityInfo> {
    let raw_name = elem
        .attr("name", Some(attr_ids::NAME))
        .and_then(AxmlAttribute::as_str)?
        .to_string();
    let name = qualify_class_name(package, &raw_name);
    let target_activity = elem
        .attr("targetActivity", Some(attr_ids::TARGET_ACTIVITY))
        .and_then(AxmlAttribute::as_str)
        .map(|t| qualify_class_name(package, t));

    let (label, label_res_id) = match elem.attr("label", Some(attr_ids::LABEL)) {
        Some(a) => (a.as_str().map(ToString::to_string), a.as_reference()),
        None => (None, None),
    };
    let exported = elem
        .attr("exported", Some(attr_ids::EXPORTED))
        .and_then(AxmlAttribute::as_bool);

    let mut intent_filters = Vec::new();
    for filter_elem in elem.children_named("intent-filter") {
        let mut actions = Vec::new();
        let mut categories = Vec::new();
        for action in filter_elem.children_named("action") {
            if let Some(n) = action
                .attr("name", Some(attr_ids::NAME))
                .and_then(AxmlAttribute::as_str)
            {
                actions.push(n.to_string());
            }
        }
        for cat in filter_elem.children_named("category") {
            if let Some(n) = cat
                .attr("name", Some(attr_ids::NAME))
                .and_then(AxmlAttribute::as_str)
            {
                categories.push(n.to_string());
            }
        }
        intent_filters.push(IntentFilter { actions, categories });
    }

    let is_launcher = intent_filters.iter().any(IntentFilter::is_main_launcher);

    Some(ActivityInfo {
        name,
        raw_name,
        label,
        label_res_id,
        exported,
        intent_filters,
        is_launcher,
        target_activity,
    })
}

/// Qualify an Android manifest class name relative to the manifest `package`.
pub fn qualify_class_name(package: &str, raw: &str) -> String {
    if raw.starts_with('.') {
        format!("{package}{raw}")
    } else if raw.contains('.') {
        raw.to_string()
    } else {
        format!("{package}.{raw}")
    }
}

/// Binary AXML encoder emitting real Android binary XML (`RES_XML_TYPE`) buffers.
#[derive(Debug, Clone)]
pub struct AxmlBuilder {
    utf8_pool: bool,
}

impl Default for AxmlBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl AxmlBuilder {
    pub fn new() -> Self {
        Self { utf8_pool: true }
    }

    /// Encode the string pool using UTF-16LE instead of UTF-8.
    pub fn with_utf16_pool(mut self) -> Self {
        self.utf8_pool = false;
        self
    }

    /// Encode an `AxmlElement` tree into a valid binary AXML (`RES_XML_TYPE`) byte buffer.
    pub fn encode(&self, root: &AxmlElement) -> Vec<u8> {
        let mut strings: Vec<String> = Vec::new();
        let mut res_ids: Vec<u32> = Vec::new();

        // First intern attributes that have Android resource IDs so they occupy indices 0..res_ids.len(),
        // matching Android's `RES_XML_RESOURCE_MAP_TYPE` table convention.
        collect_resource_mapped_names(root, &mut strings, &mut res_ids);

        let intern = |pool: &mut Vec<String>, s: &str| -> i32 {
            if let Some(idx) = pool.iter().position(|x| x == s) {
                idx as i32
            } else {
                let idx = pool.len() as i32;
                pool.push(s.to_string());
                idx
            }
        };

        let prefix_idx = intern(&mut strings, "android");
        let uri_idx = intern(&mut strings, ANDROID_NS_URI);

        let mut body_chunks = Vec::new();
        // START_NAMESPACE
        emit_namespace_chunk(RES_XML_START_NAMESPACE_TYPE, prefix_idx, uri_idx, &mut body_chunks);
        // Element tree
        emit_element_chunks(root, &mut strings, &mut body_chunks);
        // END_NAMESPACE
        emit_namespace_chunk(RES_XML_END_NAMESPACE_TYPE, prefix_idx, uri_idx, &mut body_chunks);

        let pool_chunk = StringPool::encode(&strings, self.utf8_pool);

        let mut res_map_chunk = Vec::new();
        if !res_ids.is_empty() {
            let chunk_size = (8 + res_ids.len() * 4) as u32;
            res_map_chunk.extend_from_slice(&RES_XML_RESOURCE_MAP_TYPE.to_le_bytes());
            res_map_chunk.extend_from_slice(&8u16.to_le_bytes());
            res_map_chunk.extend_from_slice(&chunk_size.to_le_bytes());
            for id in &res_ids {
                res_map_chunk.extend_from_slice(&id.to_le_bytes());
            }
        }

        let total_size = (8 + pool_chunk.len() + res_map_chunk.len() + body_chunks.len()) as u32;
        let mut out = Vec::with_capacity(total_size as usize);
        out.extend_from_slice(&RES_XML_TYPE.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&total_size.to_le_bytes());
        out.extend_from_slice(&pool_chunk);
        out.extend_from_slice(&res_map_chunk);
        out.extend_from_slice(&body_chunks);
        out
    }
}

fn collect_resource_mapped_names(
    elem: &AxmlElement,
    strings: &mut Vec<String>,
    res_ids: &mut Vec<u32>,
) {
    for attr in &elem.attributes {
        if let Some(id) = attr.resource_id {
            if !strings.iter().any(|s| s == &attr.name) {
                strings.push(attr.name.clone());
                res_ids.push(id);
            }
        }
    }
    for child in &elem.children {
        collect_resource_mapped_names(child, strings, res_ids);
    }
}

fn intern_str(pool: &mut Vec<String>, s: &str) -> i32 {
    if let Some(pos) = pool.iter().position(|x| x == s) {
        pos as i32
    } else {
        let idx = pool.len() as i32;
        pool.push(s.to_string());
        idx
    }
}

fn emit_namespace_chunk(chunk_type: u16, prefix_idx: i32, uri_idx: i32, out: &mut Vec<u8>) {
    out.extend_from_slice(&chunk_type.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // line_number
    out.extend_from_slice(&(-1i32).to_le_bytes()); // comment
    out.extend_from_slice(&prefix_idx.to_le_bytes());
    out.extend_from_slice(&uri_idx.to_le_bytes());
}

fn emit_element_chunks(elem: &AxmlElement, pool: &mut Vec<String>, out: &mut Vec<u8>) {
    let ns_idx = elem
        .namespace
        .as_deref()
        .map_or(-1, |ns| intern_str(pool, ns));
    let name_idx = intern_str(pool, &elem.name);

    let attr_count = elem.attributes.len();
    let chunk_size = (16 + 20 + attr_count * 20) as u32;
    out.extend_from_slice(&RES_XML_START_ELEMENT_TYPE.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&chunk_size.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // line_number
    out.extend_from_slice(&(-1i32).to_le_bytes()); // comment
    out.extend_from_slice(&ns_idx.to_le_bytes());
    out.extend_from_slice(&name_idx.to_le_bytes());
    out.extend_from_slice(&20u16.to_le_bytes()); // attr_start
    out.extend_from_slice(&20u16.to_le_bytes()); // attr_size
    out.extend_from_slice(&(attr_count as u16).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // id_index
    out.extend_from_slice(&0u16.to_le_bytes()); // class_index
    out.extend_from_slice(&0u16.to_le_bytes()); // style_index

    for attr in &elem.attributes {
        let a_ns = attr
            .namespace
            .as_deref()
            .map_or(-1, |ns| intern_str(pool, ns));
        let a_name = intern_str(pool, &attr.name);

        let (raw_idx, data_type, data) = match &attr.value {
            TypedValue::String(s) => {
                let si = intern_str(pool, s);
                (si, TYPE_STRING, si as u32)
            }
            TypedValue::Reference(id) => (-1, TYPE_REFERENCE, *id),
            TypedValue::Attribute(id) => (-1, TYPE_ATTRIBUTE, *id),
            TypedValue::Float(v) => (-1, TYPE_FLOAT, v.to_bits()),
            TypedValue::Dimension(v) => (-1, TYPE_DIMENSION, *v),
            TypedValue::Fraction(v) => (-1, TYPE_FRACTION, *v),
            TypedValue::IntDec(v) => (-1, TYPE_INT_DEC, *v as u32),
            TypedValue::IntHex(v) => (-1, TYPE_INT_HEX, *v),
            TypedValue::Boolean(b) => (-1, TYPE_INT_BOOLEAN, if *b { 0xFFFF_FFFF } else { 0 }),
            TypedValue::ColorArgb8(c) => (-1, TYPE_INT_COLOR_ARGB8, *c),
            TypedValue::ColorRgb8(c) => (-1, TYPE_INT_COLOR_RGB8, *c),
            TypedValue::ColorArgb4(c) => (-1, TYPE_INT_COLOR_ARGB4, *c),
            TypedValue::ColorRgb4(c) => (-1, TYPE_INT_COLOR_RGB4, *c),
            TypedValue::Null => (-1, TYPE_NULL, 0),
            TypedValue::Raw { data_type, data } => (-1, *data_type, *data),
        };

        out.extend_from_slice(&a_ns.to_le_bytes());
        out.extend_from_slice(&a_name.to_le_bytes());
        out.extend_from_slice(&raw_idx.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes()); // Res_value.size
        out.push(0); // res0
        out.push(data_type);
        out.extend_from_slice(&data.to_le_bytes());
    }

    for child in &elem.children {
        emit_element_chunks(child, pool, out);
    }

    // END_ELEMENT
    out.extend_from_slice(&RES_XML_END_ELEMENT_TYPE.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes()); // line_number
    out.extend_from_slice(&(-1i32).to_le_bytes()); // comment
    out.extend_from_slice(&ns_idx.to_le_bytes());
    out.extend_from_slice(&name_idx.to_le_bytes());
}
