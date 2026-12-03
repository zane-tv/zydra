//! Clean-room `resources.arsc` (`RES_TABLE_TYPE`) parser and builder.

use crate::chunk::{
    read_u16_le, read_u32_le, read_u8, ChunkHeader, StringPool, TypedValue, RES_STRING_POOL_TYPE,
    RES_TABLE_PACKAGE_TYPE, RES_TABLE_TYPE, RES_TABLE_TYPE_SPEC_TYPE, RES_TABLE_TYPE_TYPE,
    TYPE_DIMENSION, TYPE_INT_BOOLEAN, TYPE_INT_COLOR_ARGB8, TYPE_INT_DEC, TYPE_REFERENCE,
    TYPE_STRING,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zydra_types::{ZydraError, ZydraResult};

const TYPE_FLAG_SPARSE: u8 = 0x01;
const TYPE_FLAG_OFFSET16: u8 = 0x02;

const ENTRY_FLAG_COMPLEX: u16 = 0x0001;
const ENTRY_FLAG_COMPACT: u16 = 0x0008;

/// Value stored in a resource table entry (simple scalar or complex map/bag).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ResourceValue {
    Simple(TypedValue),
    Bag {
        parent: u32,
        items: Vec<(u32, TypedValue)>,
    },
}

/// A single resolved entry inside `ResourceTable` for a specific configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResourceEntry {
    pub res_id: u32,
    pub package_name: String,
    pub type_name: String,
    pub entry_name: String,
    pub is_default_config: bool,
    #[serde(default)]
    pub config_density: u16,
    pub value: ResourceValue,
}

impl ResourceEntry {
    /// Fully qualified Android resource name, e.g. `"com.example.app:string/app_name"`.
    pub fn qualified_name(&self) -> String {
        format!("{}:{}/{}", self.package_name, self.type_name, self.entry_name)
    }
}

/// Summary metadata for a package chunk inside `resources.arsc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourcePackageInfo {
    pub id: u32,
    pub name: String,
    pub type_names: Vec<String>,
    pub key_count: usize,
}

/// Clean-room Android resource table parsed from `resources.arsc`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceTable {
    pub global_strings: Vec<String>,
    pub packages: Vec<ResourcePackageInfo>,
    entries: BTreeMap<u32, Vec<ResourceEntry>>,
}

impl ResourceTable {
    /// Parse a binary `resources.arsc` (`RES_TABLE_TYPE`) buffer.
    pub fn parse(data: &[u8]) -> ZydraResult<Self> {
        let root = ChunkHeader::parse(data, 0)?;
        if root.chunk_type != RES_TABLE_TYPE {
            return Err(ZydraError::Format(format!(
                "expected RES_TABLE_TYPE (0x0002), got 0x{:04x}",
                root.chunk_type
            )));
        }
        if root.header_size < 12 {
            return Err(ZydraError::Format(format!(
                "RES_TABLE_TYPE header_size {} < 12",
                root.header_size
            )));
        }

        let _package_count = read_u32_le(data, 8)?;
        let table_end = root.chunk_size as usize;

        let mut global_pool = StringPool::default();
        let mut packages = Vec::new();
        let mut entries: BTreeMap<u32, Vec<ResourceEntry>> = BTreeMap::new();

        let mut cursor = usize::from(root.header_size);
        while cursor + 8 <= table_end {
            let hdr = ChunkHeader::parse(data, cursor)?;
            let chunk_end = cursor + hdr.chunk_size as usize;
            let chunk_slice = &data[cursor..chunk_end];

            match hdr.chunk_type {
                RES_STRING_POOL_TYPE => {
                    global_pool = StringPool::parse(chunk_slice)?;
                }
                RES_TABLE_PACKAGE_TYPE => {
                    let pkg_info = parse_package_chunk(chunk_slice, &global_pool, &mut entries)?;
                    packages.push(pkg_info);
                }
                _ => {
                    // Skip unrecognized / overlay / library chunks cleanly.
                }
            }

            if hdr.chunk_size == 0 {
                break;
            }
            cursor = chunk_end;
        }

        Ok(Self {
            global_strings: global_pool.strings,
            packages,
            entries,
        })
    }

    /// Number of unique resource IDs indexed in this table.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up the preferred (default-config first) entry for a resource ID (e.g. `0x7f010000`).
    pub fn get(&self, res_id: u32) -> Option<&ResourceEntry> {
        let list = self.entries.get(&res_id)?;
        list.iter().find(|e| e.is_default_config).or_else(|| list.first())
    }

    /// Return all configuration entries recorded for `res_id`.
    pub fn get_all(&self, res_id: u32) -> &[ResourceEntry] {
        self.entries.get(&res_id).map_or(&[], Vec::as_slice)
    }

    /// Resolve a string resource by ID, following up to 8 chained `TYPE_REFERENCE` indirections.
    pub fn get_string(&self, mut res_id: u32) -> Option<&str> {
        for _ in 0..8 {
            let entry = self.get(res_id)?;
            match &entry.value {
                ResourceValue::Simple(TypedValue::String(s)) => return Some(s.as_str()),
                ResourceValue::Simple(TypedValue::Reference(next_id)) if *next_id != res_id => {
                    res_id = *next_id;
                }
                _ => return None,
            }
        }
        None
    }

    /// Return `"<package>:<type>/<name>"` for `res_id`.
    pub fn get_name(&self, res_id: u32) -> Option<String> {
        self.get(res_id).map(ResourceEntry::qualified_name)
    }

    /// Return just the short entry name (e.g. `"activity_main"`, `"btn_login"`) for `res_id`.
    pub fn get_entry_name(&self, res_id: u32) -> Option<&str> {
        self.get(res_id).map(|e| e.entry_name.as_str())
    }

    /// Resolve a color resource ID into 32-bit `0xAARRGGBB`, following up to 8 references.
    pub fn get_color(&self, mut res_id: u32) -> Option<u32> {
        for _ in 0..8 {
            let entry = self.get(res_id)?;
            match &entry.value {
                ResourceValue::Simple(TypedValue::Reference(next_id)) if *next_id != res_id => {
                    res_id = *next_id;
                }
                ResourceValue::Simple(tv) => return tv.as_color_argb(),
                ResourceValue::Bag { .. } => return None,
            }
        }
        None
    }

    /// Resolve a dimension resource ID into pixels at `density_dpi`, following up to 8 references.
    pub fn get_dimension_px(&self, mut res_id: u32, density_dpi: u32) -> Option<f32> {
        for _ in 0..8 {
            let entry = self.get(res_id)?;
            match &entry.value {
                ResourceValue::Simple(TypedValue::Reference(next_id)) if *next_id != res_id => {
                    res_id = *next_id;
                }
                ResourceValue::Simple(tv) => return tv.decode_dimension_px(density_dpi),
                ResourceValue::Bag { .. } => return None,
            }
        }
        None
    }

    /// Collect all file path strings recorded for a resource ID (e.g. drawables/mipmaps/layouts)
    /// across density configurations, following `TYPE_REFERENCE` indirections.
    pub fn get_file_paths(&self, mut res_id: u32) -> Vec<(u16, String)> {
        for _ in 0..8 {
            let entries = self.get_all(res_id);
            if entries.is_empty() {
                return Vec::new();
            }
            let mut paths = Vec::new();
            let mut next_ref = None;
            for entry in entries {
                match &entry.value {
                    ResourceValue::Simple(TypedValue::String(s)) if !s.is_empty() => {
                        paths.push((entry.config_density, s.clone()));
                    }
                    ResourceValue::Simple(TypedValue::Reference(target))
                        if *target != res_id && next_ref.is_none() =>
                    {
                        next_ref = Some(*target);
                    }
                    _ => {}
                }
            }
            if !paths.is_empty() {
                return paths;
            }
            match next_ref {
                Some(target) => res_id = target,
                None => return Vec::new(),
            }
        }
        Vec::new()
    }

    /// Return the preferred (default-config first) entry for every resource of `type_name`
    /// (e.g. `"layout"`, `"string"`, `"color"`, `"drawable"`, `"mipmap"`).
    pub fn entries_by_type(&self, type_name: &str) -> Vec<&ResourceEntry> {
        self.entries
            .values()
            .filter_map(|list| {
                let preferred = list.iter().find(|e| e.is_default_config).or_else(|| list.first())?;
                (preferred.type_name == type_name).then_some(preferred)
            })
            .collect()
    }

    /// Return `(entry_name, value)` pairs for default string resources in this table.
    pub fn all_strings(&self) -> Vec<(&str, &str)> {
        let mut out = Vec::new();
        for entry in self.entries_by_type("string") {
            if let Some(val) = self.get_string(entry.res_id) {
                if !val.trim().is_empty() {
                    out.push((entry.entry_name.as_str(), val));
                }
            }
        }
        out
    }

    /// Find the first resource ID matching `(type_name, entry_name)`, e.g. `("string", "app_name")`.
    pub fn find_by_name(&self, type_name: &str, entry_name: &str) -> Option<u32> {
        self.entries.iter().find_map(|(&id, list)| {
            list.iter()
                .any(|e| e.type_name == type_name && e.entry_name == entry_name)
                .then_some(id)
        })
    }

    /// Merge another `ResourceTable` (e.g. from a split APK) into this table.
    pub fn merge(&mut self, other: ResourceTable) {
        for pkg in other.packages {
            if !self.packages.iter().any(|p| p.id == pkg.id && p.name == pkg.name) {
                self.packages.push(pkg);
            }
        }
        for (res_id, mut list) in other.entries {
            self.entries.entry(res_id).or_default().append(&mut list);
        }
    }
}

fn parse_package_chunk(
    chunk: &[u8],
    global_pool: &StringPool,
    out_entries: &mut BTreeMap<u32, Vec<ResourceEntry>>,
) -> ZydraResult<ResourcePackageInfo> {
    let hdr = ChunkHeader::parse(chunk, 0)?;
    if hdr.header_size < 284 {
        return Err(ZydraError::Format(format!(
            "RES_TABLE_PACKAGE_TYPE header_size {} < 284",
            hdr.header_size
        )));
    }

    let pkg_id = read_u32_le(chunk, 8)?;
    let pkg_name = decode_fixed_utf16(&chunk[12..268]);
    let type_strings_off = read_u32_le(chunk, 268)? as usize;
    let _last_public_type = read_u32_le(chunk, 272)?;
    let key_strings_off = read_u32_le(chunk, 276)? as usize;
    let _last_public_key = read_u32_le(chunk, 280)?;
    let type_id_offset = if hdr.header_size >= 288 {
        read_u32_le(chunk, 284)?
    } else {
        0
    };

    let type_pool = if type_strings_off != 0 && type_strings_off < chunk.len() {
        let th = ChunkHeader::parse(chunk, type_strings_off)?;
        StringPool::parse(&chunk[type_strings_off..type_strings_off + th.chunk_size as usize])?
    } else {
        StringPool::default()
    };

    let key_pool = if key_strings_off != 0 && key_strings_off < chunk.len() {
        let kh = ChunkHeader::parse(chunk, key_strings_off)?;
        StringPool::parse(&chunk[key_strings_off..key_strings_off + kh.chunk_size as usize])?
    } else {
        StringPool::default()
    };

    let mut cursor = usize::from(hdr.header_size);
    while cursor + 8 <= chunk.len() {
        let sub_hdr = ChunkHeader::parse(chunk, cursor)?;
        let sub_end = cursor + sub_hdr.chunk_size as usize;
        let sub_slice = &chunk[cursor..sub_end];

        match sub_hdr.chunk_type {
            RES_TABLE_TYPE_TYPE => {
                parse_type_chunk(
                    sub_slice,
                    pkg_id,
                    &pkg_name,
                    type_id_offset,
                    global_pool,
                    &type_pool,
                    &key_pool,
                    out_entries,
                )?;
            }
            RES_TABLE_TYPE_SPEC_TYPE | RES_STRING_POOL_TYPE => {
                // Already parsed pools via header offsets; type specs are config masks.
            }
            _ => {}
        }

        if sub_hdr.chunk_size == 0 {
            break;
        }
        cursor = sub_end;
    }

    Ok(ResourcePackageInfo {
        id: pkg_id,
        name: pkg_name,
        type_names: type_pool.strings,
        key_count: key_pool.strings.len(),
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_type_chunk(
    chunk: &[u8],
    pkg_id: u32,
    pkg_name: &str,
    type_id_offset: u32,
    global_pool: &StringPool,
    type_pool: &StringPool,
    key_pool: &StringPool,
    out_entries: &mut BTreeMap<u32, Vec<ResourceEntry>>,
) -> ZydraResult<()> {
    let hdr = ChunkHeader::parse(chunk, 0)?;
    if hdr.header_size < 24 {
        return Err(ZydraError::Format(format!(
            "RES_TABLE_TYPE_TYPE header_size {} < 24",
            hdr.header_size
        )));
    }

    let raw_type_id = read_u8(chunk, 8)?;
    if raw_type_id == 0 {
        return Err(ZydraError::Format("RES_TABLE_TYPE_TYPE id is 0".into()));
    }
    let flags = read_u8(chunk, 9)?;
    let entry_count = read_u32_le(chunk, 12)? as usize;
    let entries_start = read_u32_le(chunk, 16)? as usize;

    // Determine if the ResTable_config (starting at byte 20, first 4 bytes = config size) is default.
    let is_default_config = if usize::from(hdr.header_size) >= 24 {
        let cfg_slice = &chunk[24..usize::from(hdr.header_size)];
        cfg_slice.iter().all(|&b| b == 0)
    } else {
        true
    };
    // `ResTable_config.screenType.density` is a u16 LE at offset +14 inside ResTable_config (chunk offset 34..36).
    let config_density = if usize::from(hdr.header_size) >= 36 {
        read_u16_le(chunk, 34).unwrap_or(0)
    } else {
        0
    };

    let effective_type_id = u32::from(raw_type_id) + type_id_offset;
    let type_name = type_pool
        .get(usize::from(raw_type_id - 1))
        .unwrap_or("unknown")
        .to_string();

    let offsets_base = usize::from(hdr.header_size);
    let mut entry_positions: Vec<(u32, usize)> = Vec::with_capacity(entry_count);

    if (flags & TYPE_FLAG_SPARSE) != 0 {
        for i in 0..entry_count {
            let pos = offsets_base + i * 4;
            let idx = u32::from(read_u16_le(chunk, pos)?);
            let off16 = read_u16_le(chunk, pos + 2)?;
            if off16 != 0xFFFF {
                entry_positions.push((idx, entries_start + usize::from(off16) * 4));
            }
        }
    } else if (flags & TYPE_FLAG_OFFSET16) != 0 {
        for i in 0..entry_count {
            let off16 = read_u16_le(chunk, offsets_base + i * 2)?;
            if off16 != 0xFFFF {
                entry_positions.push((i as u32, entries_start + usize::from(off16) * 4));
            }
        }
    } else {
        for i in 0..entry_count {
            let off32 = read_u32_le(chunk, offsets_base + i * 4)?;
            if off32 != 0xFFFF_FFFF {
                entry_positions.push((i as u32, entries_start + off32 as usize));
            }
        }
    }

    for (entry_idx, entry_pos) in entry_positions {
        if entry_pos + 8 > chunk.len() {
            return Err(ZydraError::Format(format!(
                "resource entry {entry_idx} at offset 0x{entry_pos:x} exceeds chunk bounds"
            )));
        }

        let size_or_key = read_u16_le(chunk, entry_pos)?;
        let entry_flags = read_u16_le(chunk, entry_pos + 2)?;

        let (key_idx, value) = if (entry_flags & ENTRY_FLAG_COMPACT) != 0 {
            let key_idx = u32::from(size_or_key);
            let data_type = (entry_flags >> 8) as u8;
            let data = read_u32_le(chunk, entry_pos + 4)?;
            (
                key_idx,
                ResourceValue::Simple(TypedValue::from_raw(data_type, data, global_pool)),
            )
        } else if (entry_flags & ENTRY_FLAG_COMPLEX) != 0 {
            let key_idx = read_u32_le(chunk, entry_pos + 4)?;
            let parent = read_u32_le(chunk, entry_pos + 8)?;
            let count = read_u32_le(chunk, entry_pos + 12)? as usize;
            let mut items = Vec::with_capacity(count);
            let mut map_pos = entry_pos + usize::from(size_or_key);
            for _ in 0..count {
                if map_pos + 12 > chunk.len() {
                    return Err(ZydraError::Format("truncated ResTable_map entry".into()));
                }
                let name = read_u32_le(chunk, map_pos)?;
                let tv = TypedValue::parse(chunk, map_pos + 4, global_pool)?;
                items.push((name, tv));
                map_pos += 12;
            }
            (key_idx, ResourceValue::Bag { parent, items })
        } else {
            let key_idx = read_u32_le(chunk, entry_pos + 4)?;
            let val_pos = entry_pos + usize::from(size_or_key);
            let tv = TypedValue::parse(chunk, val_pos, global_pool)?;
            (key_idx, ResourceValue::Simple(tv))
        };

        let entry_name = key_pool
            .get(key_idx as usize)
            .unwrap_or("unknown")
            .to_string();
        let res_id = ((pkg_id & 0xFF) << 24) | ((effective_type_id & 0xFF) << 16) | (entry_idx & 0xFFFF);

        out_entries.entry(res_id).or_default().push(ResourceEntry {
            res_id,
            package_name: pkg_name.to_string(),
            type_name: type_name.clone(),
            entry_name,
            is_default_config,
            config_density,
            value,
        });
    }

    Ok(())
}

fn decode_fixed_utf16(bytes: &[u8]) -> String {
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let u = u16::from_le_bytes([pair[0], pair[1]]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    String::from_utf16_lossy(&units)
}

/// Clean-room binary `resources.arsc` builder for tests and synthetic APK generation.
#[derive(Debug, Clone)]
pub struct ArscBuilder {
    package_id: u8,
    package_name: String,
    utf8_pools: bool,
    /// Ordered list of `(type_name, entries)` so assigned `0x7fTT_EEEE` IDs never shift.
    types: Vec<(String, Vec<(String, ArscBuildValue)>)>,
}

#[derive(Debug, Clone)]
enum ArscBuildValue {
    String(String),
    Int(i32),
    Bool(bool),
    ColorArgb8(u32),
    Dimension(u32),
    Reference(u32),
}

impl ArscBuilder {
    pub fn new(package_name: impl Into<String>) -> Self {
        Self {
            package_id: 0x7f,
            package_name: package_name.into(),
            utf8_pools: true,
            types: Vec::new(),
        }
    }

    pub fn with_utf16_pools(mut self) -> Self {
        self.utf8_pools = false;
        self
    }

    /// Add a `string` resource and return its assigned `0x7fTT_EEEE` resource ID.
    pub fn add_string(&mut self, name: impl Into<String>, value: impl Into<String>) -> u32 {
        self.add_entry("string", name.into(), ArscBuildValue::String(value.into()))
    }

    /// Add an `integer` resource and return its assigned resource ID.
    pub fn add_integer(&mut self, name: impl Into<String>, value: i32) -> u32 {
        self.add_entry("integer", name.into(), ArscBuildValue::Int(value))
    }

    /// Add a `bool` resource and return its assigned resource ID.
    pub fn add_bool(&mut self, name: impl Into<String>, value: bool) -> u32 {
        self.add_entry("bool", name.into(), ArscBuildValue::Bool(value))
    }

    /// Add a `color` (ARGB8) resource and return its assigned resource ID.
    pub fn add_color(&mut self, name: impl Into<String>, argb: u32) -> u32 {
        self.add_entry("color", name.into(), ArscBuildValue::ColorArgb8(argb))
    }

    /// Add a `dimen` (`TYPE_DIMENSION`) resource and return its assigned resource ID.
    pub fn add_dimen(&mut self, name: impl Into<String>, dimen_raw: u32) -> u32 {
        self.add_entry("dimen", name.into(), ArscBuildValue::Dimension(dimen_raw))
    }

    /// Add a `layout` file path resource (e.g. `"res/layout/activity_main.xml"`).
    pub fn add_layout(&mut self, name: impl Into<String>, res_path: impl Into<String>) -> u32 {
        self.add_entry("layout", name.into(), ArscBuildValue::String(res_path.into()))
    }

    /// Add a `drawable` file path resource (e.g. `"res/drawable/logo.png"`).
    pub fn add_drawable(&mut self, name: impl Into<String>, res_path: impl Into<String>) -> u32 {
        self.add_entry("drawable", name.into(), ArscBuildValue::String(res_path.into()))
    }

    /// Add a `mipmap` file path resource (e.g. `"res/mipmap-xxhdpi/ic_launcher.png"`).
    pub fn add_mipmap(&mut self, name: impl Into<String>, res_path: impl Into<String>) -> u32 {
        self.add_entry("mipmap", name.into(), ArscBuildValue::String(res_path.into()))
    }

    /// Add an `id` resource entry (e.g. `R.id.btn_submit`).
    pub fn add_id(&mut self, name: impl Into<String>) -> u32 {
        self.add_entry("id", name.into(), ArscBuildValue::Bool(false))
    }

    /// Add a reference alias resource (e.g. `@string/alias -> 0x7f...`) and return its assigned ID.
    pub fn add_reference(&mut self, type_name: &str, name: impl Into<String>, target_id: u32) -> u32 {
        self.add_entry(type_name, name.into(), ArscBuildValue::Reference(target_id))
    }

    fn add_entry(&mut self, type_name: &str, name: String, value: ArscBuildValue) -> u32 {
        let type_pos = if let Some(pos) = self.types.iter().position(|(t, _)| t == type_name) {
            pos
        } else {
            let pos = self.types.len();
            self.types.push((type_name.to_string(), Vec::new()));
            pos
        };
        let list = &mut self.types[type_pos].1;
        let entry_idx = list.len() as u32;
        list.push((name, value));
        let type_id = (type_pos + 1) as u32;
        (u32::from(self.package_id) << 24) | (type_id << 16) | entry_idx
    }

    /// Encode this resource table into a valid binary `resources.arsc` buffer.
    pub fn build(&self) -> Vec<u8> {
        let mut global_strings: Vec<String> = Vec::new();
        let mut type_names: Vec<String> = Vec::new();
        let mut key_names: Vec<String> = Vec::new();

        let intern = |pool: &mut Vec<String>, s: &str| -> u32 {
            if let Some(pos) = pool.iter().position(|x| x == s) {
                pos as u32
            } else {
                let idx = pool.len() as u32;
                pool.push(s.to_string());
                idx
            }
        };

        let mut type_chunks: Vec<Vec<u8>> = Vec::new();

        for (type_idx_0, (type_name, entries)) in self.types.iter().enumerate() {
            type_names.push(type_name.clone());
            let type_id = (type_idx_0 + 1) as u8;

            // Emit RES_TABLE_TYPE_SPEC_TYPE (header=16, 4 bytes per entry).
            let spec_size = 16 + entries.len() * 4;
            let mut spec_chunk = Vec::with_capacity(spec_size);
            spec_chunk.extend_from_slice(&RES_TABLE_TYPE_SPEC_TYPE.to_le_bytes());
            spec_chunk.extend_from_slice(&16u16.to_le_bytes());
            spec_chunk.extend_from_slice(&(spec_size as u32).to_le_bytes());
            spec_chunk.push(type_id);
            spec_chunk.push(0);
            spec_chunk.extend_from_slice(&0u16.to_le_bytes());
            spec_chunk.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for _ in entries {
                spec_chunk.extend_from_slice(&0u32.to_le_bytes());
            }
            type_chunks.push(spec_chunk);

            // Emit RES_TABLE_TYPE_TYPE (header=56: 20 fixed + 36-byte zeroed default ResTable_config).
            let type_header_size: u16 = 56;
            let entries_start = usize::from(type_header_size) + entries.len() * 4;
            let mut offsets = Vec::with_capacity(entries.len());
            let mut entry_data = Vec::new();

            for (entry_name, val) in entries {
                let key_idx = intern(&mut key_names, entry_name);
                offsets.push(entry_data.len() as u32);
                // ResTable_entry (8 bytes): size=8, flags=0, key=key_idx
                entry_data.extend_from_slice(&8u16.to_le_bytes());
                entry_data.extend_from_slice(&0u16.to_le_bytes());
                entry_data.extend_from_slice(&key_idx.to_le_bytes());
                // Res_value (8 bytes): size=8, res0=0, data_type, data
                let (dt, raw) = match val {
                    ArscBuildValue::String(s) => (TYPE_STRING, intern(&mut global_strings, s)),
                    ArscBuildValue::Int(v) => (TYPE_INT_DEC, *v as u32),
                    ArscBuildValue::Bool(b) => (TYPE_INT_BOOLEAN, u32::from(*b)),
                    ArscBuildValue::ColorArgb8(c) => (TYPE_INT_COLOR_ARGB8, *c),
                    ArscBuildValue::Dimension(d) => (TYPE_DIMENSION, *d),
                    ArscBuildValue::Reference(id) => (TYPE_REFERENCE, *id),
                };
                entry_data.extend_from_slice(&8u16.to_le_bytes());
                entry_data.push(0);
                entry_data.push(dt);
                entry_data.extend_from_slice(&raw.to_le_bytes());
            }

            let type_chunk_size = (entries_start + entry_data.len()) as u32;
            let mut tchunk = Vec::with_capacity(type_chunk_size as usize);
            tchunk.extend_from_slice(&RES_TABLE_TYPE_TYPE.to_le_bytes());
            tchunk.extend_from_slice(&type_header_size.to_le_bytes());
            tchunk.extend_from_slice(&type_chunk_size.to_le_bytes());
            tchunk.push(type_id);
            tchunk.push(0); // flags
            tchunk.extend_from_slice(&0u16.to_le_bytes()); // reserved
            tchunk.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            tchunk.extend_from_slice(&(entries_start as u32).to_le_bytes());
            // Default 36-byte ResTable_config (size=36, rest zeros).
            tchunk.extend_from_slice(&36u32.to_le_bytes());
            tchunk.extend_from_slice(&[0u8; 32]);
            for off in offsets {
                tchunk.extend_from_slice(&off.to_le_bytes());
            }
            tchunk.extend_from_slice(&entry_data);
            type_chunks.push(tchunk);
        }

        let global_pool_bytes = StringPool::encode(&global_strings, self.utf8_pools);
        let type_pool_bytes = StringPool::encode(&type_names, self.utf8_pools);
        let key_pool_bytes = StringPool::encode(&key_names, self.utf8_pools);

        let pkg_header_size: u16 = 288;
        let type_strings_off = u32::from(pkg_header_size);
        let key_strings_off = type_strings_off + type_pool_bytes.len() as u32;
        let pkg_body_size: usize = type_pool_bytes.len()
            + key_pool_bytes.len()
            + type_chunks.iter().map(Vec::len).sum::<usize>();
        let pkg_chunk_size = (usize::from(pkg_header_size) + pkg_body_size) as u32;

        let mut pkg_chunk = Vec::with_capacity(pkg_chunk_size as usize);
        pkg_chunk.extend_from_slice(&RES_TABLE_PACKAGE_TYPE.to_le_bytes());
        pkg_chunk.extend_from_slice(&pkg_header_size.to_le_bytes());
        pkg_chunk.extend_from_slice(&pkg_chunk_size.to_le_bytes());
        pkg_chunk.extend_from_slice(&u32::from(self.package_id).to_le_bytes());

        let mut name_utf16 = [0u8; 256];
        for (i, unit) in self.package_name.encode_utf16().take(127).enumerate() {
            name_utf16[i * 2..i * 2 + 2].copy_from_slice(&unit.to_le_bytes());
        }
        pkg_chunk.extend_from_slice(&name_utf16);
        pkg_chunk.extend_from_slice(&type_strings_off.to_le_bytes());
        pkg_chunk.extend_from_slice(&(type_names.len() as u32).to_le_bytes());
        pkg_chunk.extend_from_slice(&key_strings_off.to_le_bytes());
        pkg_chunk.extend_from_slice(&(key_names.len() as u32).to_le_bytes());
        pkg_chunk.extend_from_slice(&0u32.to_le_bytes()); // type_id_offset

        pkg_chunk.extend_from_slice(&type_pool_bytes);
        pkg_chunk.extend_from_slice(&key_pool_bytes);
        for tc in type_chunks {
            pkg_chunk.extend_from_slice(&tc);
        }

        let table_header_size: u16 = 12;
        let total_size =
            (usize::from(table_header_size) + global_pool_bytes.len() + pkg_chunk.len()) as u32;
        let mut table = Vec::with_capacity(total_size as usize);
        table.extend_from_slice(&RES_TABLE_TYPE.to_le_bytes());
        table.extend_from_slice(&table_header_size.to_le_bytes());
        table.extend_from_slice(&total_size.to_le_bytes());
        table.extend_from_slice(&1u32.to_le_bytes()); // package_count = 1
        table.extend_from_slice(&global_pool_bytes);
        table.extend_from_slice(&pkg_chunk);
        table
    }
}
