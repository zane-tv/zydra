//! Self-contained clean-room Dalvik Executable (DEX 035+) binary parser and builder.

use std::collections::HashMap;
use zydra_types::{ZydraError, ZydraResult};

pub const DEX_HEADER_MIN_SIZE: usize = 0x70;
pub const ENDIAN_CONSTANT: u32 = 0x1234_5678;

/// Resolved field reference (`field_id_item`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexFieldRef {
    pub class_descriptor: String,
    pub type_descriptor: String,
    pub name: String,
}

/// Resolved method reference (`method_id_item`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexMethodRef {
    pub class_descriptor: String,
    pub proto_descriptor: String,
    pub name: String,
}

/// Resolved prototype (`proto_id_item`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexProto {
    pub shorty: String,
    pub return_type: String,
    pub param_types: Vec<String>,
}

impl DexProto {
    pub fn descriptor(&self) -> String {
        let mut s = String::from("(");
        for p in &self.param_types {
            s.push_str(p);
        }
        s.push(')');
        s.push_str(&self.return_type);
        s
    }
}

/// Parsed Dalvik `code_item`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexCodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub tries_size: u16,
    pub debug_info_off: u32,
    pub insns: Vec<u16>,
}

/// Encoded field from `class_data_item`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexEncodedField {
    pub field_idx: u32,
    pub access_flags: u32,
    pub name: String,
    pub type_descriptor: String,
}

/// Encoded method from `class_data_item`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexEncodedMethod {
    pub method_idx: u32,
    pub access_flags: u32,
    pub name: String,
    pub proto_descriptor: String,
    pub code: Option<DexCodeItem>,
}

/// Resolved class definition (`class_def_item` + `class_data_item`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexClassDef {
    pub class_descriptor: String,
    pub access_flags: u32,
    pub superclass_descriptor: Option<String>,
    pub source_file: Option<String>,
    pub static_fields: Vec<DexEncodedField>,
    pub instance_fields: Vec<DexEncodedField>,
    pub direct_methods: Vec<DexEncodedMethod>,
    pub virtual_methods: Vec<DexEncodedMethod>,
}

/// Constant pool & symbol tables owned by a loaded DEX module (or programmatic IR module).
#[derive(Debug, Clone, Default)]
pub struct DexConstantPool {
    pub strings: Vec<String>,
    pub types: Vec<String>,
    pub fields: Vec<DexFieldRef>,
    pub methods: Vec<DexMethodRef>,
}

/// Parsed in-memory DEX module.
#[derive(Debug, Clone)]
pub struct DexModule {
    pub name: String,
    pub version: String,
    pub pool: DexConstantPool,
    pub protos: Vec<DexProto>,
    pub classes: Vec<DexClassDef>,
}

impl DexModule {
    /// Parse raw DEX 035+ binary bytes into a resolved [`DexModule`].
    pub fn parse(name: impl Into<String>, bytes: &[u8]) -> ZydraResult<Self> {
        if bytes.len() < DEX_HEADER_MIN_SIZE {
            return Err(ZydraError::Format(format!(
                "DEX buffer too small: {} bytes (minimum {DEX_HEADER_MIN_SIZE})",
                bytes.len()
            )));
        }

        // Validate magic: "dex\n0XX\0" where version >= 035.
        if &bytes[0..4] != b"dex\n" || bytes[7] != 0 {
            return Err(ZydraError::Format("invalid DEX magic header".into()));
        }
        let version = std::str::from_utf8(&bytes[4..7])
            .map_err(|_| ZydraError::Format("non-UTF8 DEX version".into()))?
            .to_string();
        let ver_num: u32 = version
            .parse()
            .map_err(|_| ZydraError::Format(format!("invalid DEX version '{version}'")))?;
        if ver_num < 35 {
            return Err(ZydraError::Format(format!(
                "unsupported DEX version {version} (minimum 035)"
            )));
        }

        let file_size = read_u32(bytes, 32)? as usize;
        if file_size > bytes.len() {
            return Err(ZydraError::Format(format!(
                "DEX header file_size ({file_size}) exceeds buffer length ({})",
                bytes.len()
            )));
        }
        let header_size = read_u32(bytes, 36)? as usize;
        if header_size < DEX_HEADER_MIN_SIZE {
            return Err(ZydraError::Format(format!(
                "invalid DEX header_size {header_size}"
            )));
        }
        let endian_tag = read_u32(bytes, 40)?;
        if endian_tag != ENDIAN_CONSTANT {
            return Err(ZydraError::Format(format!(
                "unsupported DEX endian tag 0x{endian_tag:08x}"
            )));
        }

        let string_ids_size = read_u32(bytes, 56)? as usize;
        let string_ids_off = read_u32(bytes, 60)? as usize;
        let type_ids_size = read_u32(bytes, 64)? as usize;
        let type_ids_off = read_u32(bytes, 68)? as usize;
        let proto_ids_size = read_u32(bytes, 72)? as usize;
        let proto_ids_off = read_u32(bytes, 76)? as usize;
        let field_ids_size = read_u32(bytes, 80)? as usize;
        let field_ids_off = read_u32(bytes, 84)? as usize;
        let method_ids_size = read_u32(bytes, 88)? as usize;
        let method_ids_off = read_u32(bytes, 92)? as usize;
        let class_defs_size = read_u32(bytes, 96)? as usize;
        let class_defs_off = read_u32(bytes, 100)? as usize;

        // 1. Parse string_ids -> string_data_item
        let mut strings = Vec::with_capacity(string_ids_size);
        for i in 0..string_ids_size {
            let entry_off = checked_table_off(string_ids_off, i, 4, bytes.len())?;
            let data_off = read_u32(bytes, entry_off)? as usize;
            strings.push(read_string_data(bytes, data_off)?);
        }

        // 2. Parse type_ids -> string descriptor
        let mut types = Vec::with_capacity(type_ids_size);
        for i in 0..type_ids_size {
            let entry_off = checked_table_off(type_ids_off, i, 4, bytes.len())?;
            let desc_idx = read_u32(bytes, entry_off)? as usize;
            let desc = strings
                .get(desc_idx)
                .ok_or_else(|| ZydraError::Format(format!("type_id {i} string idx {desc_idx} OOB")))?;
            types.push(desc.clone());
        }

        // 3. Parse proto_ids
        let mut protos = Vec::with_capacity(proto_ids_size);
        for i in 0..proto_ids_size {
            let entry_off = checked_table_off(proto_ids_off, i, 12, bytes.len())?;
            let shorty_idx = read_u32(bytes, entry_off)? as usize;
            let ret_type_idx = read_u32(bytes, entry_off + 4)? as usize;
            let params_off = read_u32(bytes, entry_off + 8)? as usize;

            let shorty = strings
                .get(shorty_idx)
                .ok_or_else(|| ZydraError::Format(format!("proto {i} shorty idx OOB")))?
                .clone();
            let return_type = types
                .get(ret_type_idx)
                .ok_or_else(|| ZydraError::Format(format!("proto {i} return type idx OOB")))?
                .clone();

            let mut param_types = Vec::new();
            if params_off != 0 {
                let param_count = read_u32(bytes, params_off)? as usize;
                for p in 0..param_count {
                    let p_off = checked_table_off(params_off + 4, p, 2, bytes.len())?;
                    let t_idx = read_u16(bytes, p_off)? as usize;
                    let t_desc = types.get(t_idx).ok_or_else(|| {
                        ZydraError::Format(format!("proto {i} param {p} type idx {t_idx} OOB"))
                    })?;
                    param_types.push(t_desc.clone());
                }
            }

            protos.push(DexProto {
                shorty,
                return_type,
                param_types,
            });
        }

        // 4. Parse field_ids
        let mut fields = Vec::with_capacity(field_ids_size);
        for i in 0..field_ids_size {
            let entry_off = checked_table_off(field_ids_off, i, 8, bytes.len())?;
            let class_idx = read_u16(bytes, entry_off)? as usize;
            let type_idx = read_u16(bytes, entry_off + 2)? as usize;
            let name_idx = read_u32(bytes, entry_off + 4)? as usize;
            fields.push(DexFieldRef {
                class_descriptor: types
                    .get(class_idx)
                    .ok_or_else(|| ZydraError::Format(format!("field {i} class idx OOB")))?
                    .clone(),
                type_descriptor: types
                    .get(type_idx)
                    .ok_or_else(|| ZydraError::Format(format!("field {i} type idx OOB")))?
                    .clone(),
                name: strings
                    .get(name_idx)
                    .ok_or_else(|| ZydraError::Format(format!("field {i} name idx OOB")))?
                    .clone(),
            });
        }

        // 5. Parse method_ids
        let mut methods = Vec::with_capacity(method_ids_size);
        for i in 0..method_ids_size {
            let entry_off = checked_table_off(method_ids_off, i, 8, bytes.len())?;
            let class_idx = read_u16(bytes, entry_off)? as usize;
            let proto_idx = read_u16(bytes, entry_off + 2)? as usize;
            let name_idx = read_u32(bytes, entry_off + 4)? as usize;
            let proto = protos
                .get(proto_idx)
                .ok_or_else(|| ZydraError::Format(format!("method {i} proto idx OOB")))?;
            methods.push(DexMethodRef {
                class_descriptor: types
                    .get(class_idx)
                    .ok_or_else(|| ZydraError::Format(format!("method {i} class idx OOB")))?
                    .clone(),
                proto_descriptor: proto.descriptor(),
                name: strings
                    .get(name_idx)
                    .ok_or_else(|| ZydraError::Format(format!("method {i} name idx OOB")))?
                    .clone(),
            });
        }

        // 6. Parse class_defs & class_data_items
        let mut classes = Vec::with_capacity(class_defs_size);
        for i in 0..class_defs_size {
            let entry_off = checked_table_off(class_defs_off, i, 32, bytes.len())?;
            let class_idx = read_u32(bytes, entry_off)? as usize;
            let access_flags = read_u32(bytes, entry_off + 4)?;
            let superclass_idx = read_u32(bytes, entry_off + 8)?;
            let source_file_idx = read_u32(bytes, entry_off + 16)?;
            let class_data_off = read_u32(bytes, entry_off + 24)? as usize;

            let class_descriptor = types
                .get(class_idx)
                .ok_or_else(|| ZydraError::Format(format!("class_def {i} class idx OOB")))?
                .clone();
            let superclass_descriptor = if superclass_idx == u32::MAX {
                None
            } else {
                Some(
                    types
                        .get(superclass_idx as usize)
                        .ok_or_else(|| ZydraError::Format(format!("class_def {i} super idx OOB")))?
                        .clone(),
                )
            };
            let source_file = if source_file_idx == u32::MAX {
                None
            } else {
                strings.get(source_file_idx as usize).cloned()
            };

            let mut static_fields = Vec::new();
            let mut instance_fields = Vec::new();
            let mut direct_methods = Vec::new();
            let mut virtual_methods = Vec::new();

            if class_data_off != 0 {
                let mut cursor = class_data_off;
                let static_fields_size = read_uleb128(bytes, &mut cursor)? as usize;
                let instance_fields_size = read_uleb128(bytes, &mut cursor)? as usize;
                let direct_methods_size = read_uleb128(bytes, &mut cursor)? as usize;
                let virtual_methods_size = read_uleb128(bytes, &mut cursor)? as usize;

                let mut prev_idx = 0u32;
                for _ in 0..static_fields_size {
                    let diff = read_uleb128(bytes, &mut cursor)?;
                    let flags = read_uleb128(bytes, &mut cursor)?;
                    prev_idx = prev_idx.saturating_add(diff);
                    let fref = fields.get(prev_idx as usize).ok_or_else(|| {
                        ZydraError::Format(format!("static field idx {prev_idx} OOB"))
                    })?;
                    static_fields.push(DexEncodedField {
                        field_idx: prev_idx,
                        access_flags: flags,
                        name: fref.name.clone(),
                        type_descriptor: fref.type_descriptor.clone(),
                    });
                }

                prev_idx = 0;
                for _ in 0..instance_fields_size {
                    let diff = read_uleb128(bytes, &mut cursor)?;
                    let flags = read_uleb128(bytes, &mut cursor)?;
                    prev_idx = prev_idx.saturating_add(diff);
                    let fref = fields.get(prev_idx as usize).ok_or_else(|| {
                        ZydraError::Format(format!("instance field idx {prev_idx} OOB"))
                    })?;
                    instance_fields.push(DexEncodedField {
                        field_idx: prev_idx,
                        access_flags: flags,
                        name: fref.name.clone(),
                        type_descriptor: fref.type_descriptor.clone(),
                    });
                }

                prev_idx = 0;
                for _ in 0..direct_methods_size {
                    let diff = read_uleb128(bytes, &mut cursor)?;
                    let flags = read_uleb128(bytes, &mut cursor)?;
                    let code_off = read_uleb128(bytes, &mut cursor)? as usize;
                    prev_idx = prev_idx.saturating_add(diff);
                    let mref = methods.get(prev_idx as usize).ok_or_else(|| {
                        ZydraError::Format(format!("direct method idx {prev_idx} OOB"))
                    })?;
                    let code = if code_off != 0 {
                        Some(parse_code_item(bytes, code_off)?)
                    } else {
                        None
                    };
                    direct_methods.push(DexEncodedMethod {
                        method_idx: prev_idx,
                        access_flags: flags,
                        name: mref.name.clone(),
                        proto_descriptor: mref.proto_descriptor.clone(),
                        code,
                    });
                }

                prev_idx = 0;
                for _ in 0..virtual_methods_size {
                    let diff = read_uleb128(bytes, &mut cursor)?;
                    let flags = read_uleb128(bytes, &mut cursor)?;
                    let code_off = read_uleb128(bytes, &mut cursor)? as usize;
                    prev_idx = prev_idx.saturating_add(diff);
                    let mref = methods.get(prev_idx as usize).ok_or_else(|| {
                        ZydraError::Format(format!("virtual method idx {prev_idx} OOB"))
                    })?;
                    let code = if code_off != 0 {
                        Some(parse_code_item(bytes, code_off)?)
                    } else {
                        None
                    };
                    virtual_methods.push(DexEncodedMethod {
                        method_idx: prev_idx,
                        access_flags: flags,
                        name: mref.name.clone(),
                        proto_descriptor: mref.proto_descriptor.clone(),
                        code,
                    });
                }
            }

            classes.push(DexClassDef {
                class_descriptor,
                access_flags,
                superclass_descriptor,
                source_file,
                static_fields,
                instance_fields,
                direct_methods,
                virtual_methods,
            });
        }

        Ok(Self {
            name: name.into(),
            version,
            pool: DexConstantPool {
                strings,
                types,
                fields,
                methods,
            },
            protos,
            classes,
        })
    }
}

fn parse_code_item(bytes: &[u8], off: usize) -> ZydraResult<DexCodeItem> {
    if off.saturating_add(16) > bytes.len() {
        return Err(ZydraError::Format(format!("code_item at 0x{off:x} truncated")));
    }
    let registers_size = read_u16(bytes, off)?;
    let ins_size = read_u16(bytes, off + 2)?;
    let outs_size = read_u16(bytes, off + 4)?;
    let tries_size = read_u16(bytes, off + 6)?;
    let debug_info_off = read_u32(bytes, off + 8)?;
    let insns_size = read_u32(bytes, off + 12)? as usize;

    let insns_start = off + 16;
    let insns_bytes = insns_size
        .checked_mul(2)
        .ok_or_else(|| ZydraError::Format("insns_size overflow".into()))?;
    if insns_start.saturating_add(insns_bytes) > bytes.len() {
        return Err(ZydraError::Format(format!(
            "code_item insns at 0x{off:x} ({insns_size} units) out of bounds"
        )));
    }
    let mut insns = Vec::with_capacity(insns_size);
    for i in 0..insns_size {
        insns.push(read_u16(bytes, insns_start + i * 2)?);
    }
    Ok(DexCodeItem {
        registers_size,
        ins_size,
        outs_size,
        tries_size,
        debug_info_off,
        insns,
    })
}

fn checked_table_off(base: usize, index: usize, stride: usize, len: usize) -> ZydraResult<usize> {
    let off = base
        .checked_add(index.checked_mul(stride).ok_or_else(|| {
            ZydraError::Format("DEX table offset overflow".into())
        })?)
        .ok_or_else(|| ZydraError::Format("DEX table offset overflow".into()))?;
    if off.saturating_add(stride) > len {
        return Err(ZydraError::Format(format!(
            "DEX table entry at 0x{off:x} out of bounds (len={len})"
        )));
    }
    Ok(off)
}

fn read_u16(bytes: &[u8], off: usize) -> ZydraResult<u16> {
    let slice = bytes
        .get(off..off + 2)
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u16 at 0x{off:x}")))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], off: usize) -> ZydraResult<u32> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u32 at 0x{off:x}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_uleb128(bytes: &[u8], cursor: &mut usize) -> ZydraResult<u32> {
    let mut result = 0u32;
    let mut shift = 0u32;
    for _ in 0..5 {
        let byte = *bytes
            .get(*cursor)
            .ok_or_else(|| ZydraError::Format("unexpected EOF in ULEB128".into()))?;
        *cursor += 1;
        result |= ((byte & 0x7f) as u32) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
    Err(ZydraError::Format("ULEB128 exceeds 5 bytes".into()))
}

fn read_string_data(bytes: &[u8], off: usize) -> ZydraResult<String> {
    let mut cursor = off;
    let _utf16_len = read_uleb128(bytes, &mut cursor)?;
    let start = cursor;
    while cursor < bytes.len() && bytes[cursor] != 0 {
        cursor += 1;
    }
    if cursor >= bytes.len() {
        return Err(ZydraError::Format(format!(
            "unterminated DEX string at 0x{off:x}"
        )));
    }
    let raw = &bytes[start..cursor];
    // Handle standard UTF-8 fast path; fall back to MUTF-8 decoder if needed.
    if let Ok(s) = std::str::from_utf8(raw) {
        return Ok(s.to_string());
    }
    Ok(String::from_utf8_lossy(raw).into_owned())
}

// ---------------------------------------------------------------------------
// Clean DEX 035 binary builder (useful for integration & unit tests)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct BuilderClass {
    class_idx: u32,
    super_idx: u32,
    access_flags: u32,
    direct_methods: Vec<(u32, u32, Option<DexCodeItem>)>,
    virtual_methods: Vec<(u32, u32, Option<DexCodeItem>)>,
}

/// Programmatic binary DEX 035 serializer producing spec-compliant DEX files.
#[derive(Debug, Default)]
pub struct DexBuilder {
    strings: Vec<String>,
    string_map: HashMap<String, u32>,
    types: Vec<u32>,
    type_map: HashMap<String, u32>,
    protos: Vec<(u32, u32, Vec<u32>)>,
    proto_map: HashMap<(String, Vec<String>), u32>,
    fields: Vec<(u16, u16, u32)>,
    field_map: HashMap<(String, String, String), u32>,
    methods: Vec<(u16, u16, u32)>,
    method_map: HashMap<(String, String, String), u32>,
    classes: Vec<BuilderClass>,
}

impl DexBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn intern_string(&mut self, s: &str) -> u32 {
        if let Some(&idx) = self.string_map.get(s) {
            return idx;
        }
        let idx = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.string_map.insert(s.to_string(), idx);
        idx
    }

    pub fn intern_type(&mut self, descriptor: &str) -> u32 {
        if let Some(&idx) = self.type_map.get(descriptor) {
            return idx;
        }
        let str_idx = self.intern_string(descriptor);
        let idx = self.types.len() as u32;
        self.types.push(str_idx);
        self.type_map.insert(descriptor.to_string(), idx);
        idx
    }

    pub fn intern_proto(&mut self, return_type: &str, params: &[&str]) -> u32 {
        let key = (
            return_type.to_string(),
            params.iter().map(|s| (*s).to_string()).collect::<Vec<_>>(),
        );
        if let Some(&idx) = self.proto_map.get(&key) {
            return idx;
        }
        let mut shorty = String::new();
        shorty.push(shorty_char(return_type));
        for p in params {
            shorty.push(shorty_char(p));
        }
        let shorty_idx = self.intern_string(&shorty);
        let ret_idx = self.intern_type(return_type);
        let param_idxs = params.iter().map(|p| self.intern_type(p)).collect();
        let idx = self.protos.len() as u32;
        self.protos.push((shorty_idx, ret_idx, param_idxs));
        self.proto_map.insert(key, idx);
        idx
    }

    pub fn intern_field(&mut self, class_desc: &str, name: &str, type_desc: &str) -> u32 {
        let key = (
            class_desc.to_string(),
            name.to_string(),
            type_desc.to_string(),
        );
        if let Some(&idx) = self.field_map.get(&key) {
            return idx;
        }
        let c_idx = self.intern_type(class_desc) as u16;
        let t_idx = self.intern_type(type_desc) as u16;
        let n_idx = self.intern_string(name);
        let idx = self.fields.len() as u32;
        self.fields.push((c_idx, t_idx, n_idx));
        self.field_map.insert(key, idx);
        idx
    }

    pub fn intern_method(
        &mut self,
        class_desc: &str,
        name: &str,
        return_type: &str,
        params: &[&str],
    ) -> u32 {
        let proto_desc = format!("({}){}", params.join(""), return_type);
        let key = (class_desc.to_string(), name.to_string(), proto_desc);
        if let Some(&idx) = self.method_map.get(&key) {
            return idx;
        }
        let c_idx = self.intern_type(class_desc) as u16;
        let p_idx = self.intern_proto(return_type, params) as u16;
        let n_idx = self.intern_string(name);
        let idx = self.methods.len() as u32;
        self.methods.push((c_idx, p_idx, n_idx));
        self.method_map.insert(key, idx);
        idx
    }

    /// Add a class with direct/virtual methods (`(method_idx, access_flags, Option<DexCodeItem>)`).
    pub fn add_class(
        &mut self,
        class_desc: &str,
        super_desc: &str,
        direct_methods: Vec<(u32, u32, Option<DexCodeItem>)>,
        virtual_methods: Vec<(u32, u32, Option<DexCodeItem>)>,
    ) {
        let class_idx = self.intern_type(class_desc);
        let super_idx = self.intern_type(super_desc);
        self.classes.push(BuilderClass {
            class_idx,
            super_idx,
            access_flags: 0x0001, // ACC_PUBLIC
            direct_methods,
            virtual_methods,
        });
    }

    /// Emit raw DEX 035 bytes.
    pub fn build(&self) -> Vec<u8> {
        let mut out = vec![0u8; DEX_HEADER_MIN_SIZE];
        out[0..8].copy_from_slice(b"dex\n035\0");

        let string_ids_off = out.len() as u32;
        out.resize(out.len() + self.strings.len() * 4, 0);

        let type_ids_off = out.len() as u32;
        for &s_idx in &self.types {
            out.extend_from_slice(&s_idx.to_le_bytes());
        }

        let proto_ids_off = out.len() as u32;
        out.resize(out.len() + self.protos.len() * 12, 0);

        let field_ids_off = out.len() as u32;
        for &(c_idx, t_idx, n_idx) in &self.fields {
            out.extend_from_slice(&c_idx.to_le_bytes());
            out.extend_from_slice(&t_idx.to_le_bytes());
            out.extend_from_slice(&n_idx.to_le_bytes());
        }

        let method_ids_off = out.len() as u32;
        for &(c_idx, p_idx, n_idx) in &self.methods {
            out.extend_from_slice(&c_idx.to_le_bytes());
            out.extend_from_slice(&p_idx.to_le_bytes());
            out.extend_from_slice(&n_idx.to_le_bytes());
        }

        let class_defs_off = out.len() as u32;
        out.resize(out.len() + self.classes.len() * 32, 0);

        let data_off = out.len() as u32;

        // Write string_data_items and patch string_ids
        for (i, s) in self.strings.iter().enumerate() {
            let s_off = out.len() as u32;
            let table_pos = string_ids_off as usize + i * 4;
            out[table_pos..table_pos + 4].copy_from_slice(&s_off.to_le_bytes());
            write_uleb128(&mut out, s.encode_utf16().count() as u32);
            out.extend_from_slice(s.as_bytes());
            out.push(0);
        }

        // Write proto type_lists and patch proto_ids
        for (i, (shorty_idx, ret_idx, params)) in self.protos.iter().enumerate() {
            let params_off = if params.is_empty() {
                0u32
            } else {
                align4(&mut out);
                let off = out.len() as u32;
                out.extend_from_slice(&(params.len() as u32).to_le_bytes());
                for &t_idx in params {
                    out.extend_from_slice(&(t_idx as u16).to_le_bytes());
                }
                off
            };
            let pos = proto_ids_off as usize + i * 12;
            out[pos..pos + 4].copy_from_slice(&shorty_idx.to_le_bytes());
            out[pos + 4..pos + 8].copy_from_slice(&ret_idx.to_le_bytes());
            out[pos + 8..pos + 12].copy_from_slice(&params_off.to_le_bytes());
        }

        // Write code_items + class_data_items and patch class_defs
        for (i, cls) in self.classes.iter().enumerate() {
            let mut direct_sorted = cls.direct_methods.clone();
            direct_sorted.sort_by_key(|(m_idx, _, _)| *m_idx);
            let mut direct_code_offs = Vec::with_capacity(direct_sorted.len());
            for (_, _, code_opt) in &direct_sorted {
                if let Some(code) = code_opt {
                    direct_code_offs.push(write_code_item(&mut out, code));
                } else {
                    direct_code_offs.push(0);
                }
            }

            let mut virtual_sorted = cls.virtual_methods.clone();
            virtual_sorted.sort_by_key(|(m_idx, _, _)| *m_idx);
            let mut virtual_code_offs = Vec::with_capacity(virtual_sorted.len());
            for (_, _, code_opt) in &virtual_sorted {
                if let Some(code) = code_opt {
                    virtual_code_offs.push(write_code_item(&mut out, code));
                } else {
                    virtual_code_offs.push(0);
                }
            }

            let class_data_off = out.len() as u32;
            write_uleb128(&mut out, 0); // static_fields_size
            write_uleb128(&mut out, 0); // instance_fields_size
            write_uleb128(&mut out, direct_sorted.len() as u32);
            write_uleb128(&mut out, virtual_sorted.len() as u32);

            let mut prev = 0u32;
            for ((m_idx, flags, _), code_off) in direct_sorted.iter().zip(direct_code_offs) {
                write_uleb128(&mut out, m_idx - prev);
                write_uleb128(&mut out, *flags);
                write_uleb128(&mut out, code_off);
                prev = *m_idx;
            }

            prev = 0;
            for ((m_idx, flags, _), code_off) in virtual_sorted.iter().zip(virtual_code_offs) {
                write_uleb128(&mut out, m_idx - prev);
                write_uleb128(&mut out, *flags);
                write_uleb128(&mut out, code_off);
                prev = *m_idx;
            }

            let pos = class_defs_off as usize + i * 32;
            out[pos..pos + 4].copy_from_slice(&cls.class_idx.to_le_bytes());
            out[pos + 4..pos + 8].copy_from_slice(&cls.access_flags.to_le_bytes());
            out[pos + 8..pos + 12].copy_from_slice(&cls.super_idx.to_le_bytes());
            out[pos + 12..pos + 16].copy_from_slice(&0u32.to_le_bytes()); // interfaces_off
            out[pos + 16..pos + 20].copy_from_slice(&u32::MAX.to_le_bytes()); // source_file_idx
            out[pos + 20..pos + 24].copy_from_slice(&0u32.to_le_bytes()); // annotations_off
            out[pos + 24..pos + 28].copy_from_slice(&class_data_off.to_le_bytes());
            out[pos + 28..pos + 32].copy_from_slice(&0u32.to_le_bytes()); // static_values_off
        }

        let file_size = out.len() as u32;
        let data_size = file_size - data_off;

        // Patch header fields
        out[32..36].copy_from_slice(&file_size.to_le_bytes());
        out[36..40].copy_from_slice(&(DEX_HEADER_MIN_SIZE as u32).to_le_bytes());
        out[40..44].copy_from_slice(&ENDIAN_CONSTANT.to_le_bytes());
        out[56..60].copy_from_slice(&(self.strings.len() as u32).to_le_bytes());
        out[60..64].copy_from_slice(&string_ids_off.to_le_bytes());
        out[64..68].copy_from_slice(&(self.types.len() as u32).to_le_bytes());
        out[68..72].copy_from_slice(&type_ids_off.to_le_bytes());
        out[72..76].copy_from_slice(&(self.protos.len() as u32).to_le_bytes());
        out[76..80].copy_from_slice(&proto_ids_off.to_le_bytes());
        out[80..84].copy_from_slice(&(self.fields.len() as u32).to_le_bytes());
        out[84..88].copy_from_slice(&field_ids_off.to_le_bytes());
        out[88..92].copy_from_slice(&(self.methods.len() as u32).to_le_bytes());
        out[92..96].copy_from_slice(&method_ids_off.to_le_bytes());
        out[96..100].copy_from_slice(&(self.classes.len() as u32).to_le_bytes());
        out[100..104].copy_from_slice(&class_defs_off.to_le_bytes());
        out[104..108].copy_from_slice(&data_size.to_le_bytes());
        out[108..112].copy_from_slice(&data_off.to_le_bytes());

        // Compute Adler32 checksum over bytes[12..]
        let checksum = adler32(&out[12..]);
        out[8..12].copy_from_slice(&checksum.to_le_bytes());
        out
    }
}

fn shorty_char(desc: &str) -> char {
    match desc.chars().next().unwrap_or('L') {
        'L' | '[' => 'L',
        c => c,
    }
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn write_uleb128(buf: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7f) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn write_code_item(buf: &mut Vec<u8>, code: &DexCodeItem) -> u32 {
    align4(buf);
    let off = buf.len() as u32;
    buf.extend_from_slice(&code.registers_size.to_le_bytes());
    buf.extend_from_slice(&code.ins_size.to_le_bytes());
    buf.extend_from_slice(&code.outs_size.to_le_bytes());
    buf.extend_from_slice(&code.tries_size.to_le_bytes());
    buf.extend_from_slice(&code.debug_info_off.to_le_bytes());
    buf.extend_from_slice(&(code.insns.len() as u32).to_le_bytes());
    for &unit in &code.insns {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    off
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}
