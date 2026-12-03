//! Clean-room DEX 035–041 binary emitter (`DexBuilder`) for unit and integration testing.

use crate::bytecode::{encode_instructions, Instruction};
use crate::encoding::{adler32, encode_mutf8, sha1, write_sleb128, write_uleb128};
use crate::model::{AccessFlags, ENDIAN_CONSTANT, NO_INDEX, STANDARD_HEADER_SIZE};
use std::collections::BTreeMap;
use zydra_types::{ZydraError, ZydraResult};

// Standard DEX map_list item type codes.
const TYPE_HEADER_ITEM: u16 = 0x0000;
const TYPE_STRING_ID_ITEM: u16 = 0x0001;
const TYPE_TYPE_ID_ITEM: u16 = 0x0002;
const TYPE_PROTO_ID_ITEM: u16 = 0x0003;
const TYPE_FIELD_ID_ITEM: u16 = 0x0004;
const TYPE_METHOD_ID_ITEM: u16 = 0x0005;
const TYPE_CLASS_DEF_ITEM: u16 = 0x0006;
const TYPE_MAP_LIST: u16 = 0x1000;
const TYPE_TYPE_LIST: u16 = 0x1001;
const TYPE_CLASS_DATA_ITEM: u16 = 0x2000;
const TYPE_CODE_ITEM: u16 = 0x2001;
const TYPE_STRING_DATA_ITEM: u16 = 0x2002;

/// Exception handler specification for `MethodBuilder`.
#[derive(Debug, Clone)]
pub struct TryCatchSpec {
    pub start_addr: u32,
    pub insn_count: u16,
    /// Pairs of `(exception_type_descriptor, handler_addr)`.
    pub catches: Vec<(String, u32)>,
    pub catch_all_addr: Option<u32>,
}

/// Code specification for `MethodBuilder`.
#[derive(Debug, Clone)]
pub struct MethodCodeSpec {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub insns: Vec<u16>,
    pub try_catches: Vec<TryCatchSpec>,
}

/// Builder for a single method inside a `ClassBuilder`.
#[derive(Debug, Clone)]
pub struct MethodBuilder {
    pub name: String,
    pub return_type: String,
    pub params: Vec<String>,
    pub access_flags: AccessFlags,
    pub code: Option<MethodCodeSpec>,
}

impl MethodBuilder {
    pub fn new(name: impl Into<String>, return_type: impl Into<String>, params: &[&str]) -> Self {
        Self {
            name: name.into(),
            return_type: return_type.into(),
            params: params.iter().map(|s| (*s).to_string()).collect(),
            access_flags: AccessFlags::PUBLIC,
            code: None,
        }
    }

    pub fn access_flags(mut self, flags: AccessFlags) -> Self {
        self.access_flags = flags;
        self
    }

    pub fn code(
        mut self,
        registers_size: u16,
        ins_size: u16,
        outs_size: u16,
        insns: Vec<u16>,
    ) -> Self {
        self.code = Some(MethodCodeSpec {
            registers_size,
            ins_size,
            outs_size,
            insns,
            try_catches: Vec::new(),
        });
        self
    }

    pub fn instructions(
        mut self,
        registers_size: u16,
        ins_size: u16,
        outs_size: u16,
        instructions: &[Instruction],
    ) -> ZydraResult<Self> {
        let insns = encode_instructions(instructions)?;
        self.code = Some(MethodCodeSpec {
            registers_size,
            ins_size,
            outs_size,
            insns,
            try_catches: Vec::new(),
        });
        Ok(self)
    }

    pub fn try_catch(mut self, spec: TryCatchSpec) -> Self {
        if let Some(code) = &mut self.code {
            code.try_catches.push(spec);
        }
        self
    }
}

/// Field specification inside a `ClassBuilder`.
#[derive(Debug, Clone)]
pub struct FieldBuilder {
    pub name: String,
    pub type_descriptor: String,
    pub access_flags: AccessFlags,
}

/// Builder for a single class definition inside `DexBuilder`.
#[derive(Debug, Clone)]
pub struct ClassBuilder {
    pub descriptor: String,
    pub access_flags: AccessFlags,
    pub superclass: Option<String>,
    pub interfaces: Vec<String>,
    pub source_file: Option<String>,
    pub static_fields: Vec<FieldBuilder>,
    pub instance_fields: Vec<FieldBuilder>,
    pub direct_methods: Vec<MethodBuilder>,
    pub virtual_methods: Vec<MethodBuilder>,
}

impl ClassBuilder {
    pub fn new(descriptor: impl Into<String>) -> Self {
        Self {
            descriptor: descriptor.into(),
            access_flags: AccessFlags::PUBLIC,
            superclass: Some("Ljava/lang/Object;".to_string()),
            interfaces: Vec::new(),
            source_file: None,
            static_fields: Vec::new(),
            instance_fields: Vec::new(),
            direct_methods: Vec::new(),
            virtual_methods: Vec::new(),
        }
    }

    pub fn access_flags(mut self, flags: AccessFlags) -> Self {
        self.access_flags = flags;
        self
    }

    pub fn superclass(mut self, descriptor: Option<&str>) -> Self {
        self.superclass = descriptor.map(ToString::to_string);
        self
    }

    pub fn interface(mut self, descriptor: impl Into<String>) -> Self {
        self.interfaces.push(descriptor.into());
        self
    }

    pub fn source_file(mut self, file: impl Into<String>) -> Self {
        self.source_file = Some(file.into());
        self
    }

    pub fn static_field(
        mut self,
        name: impl Into<String>,
        type_descriptor: impl Into<String>,
        access_flags: AccessFlags,
    ) -> Self {
        self.static_fields.push(FieldBuilder {
            name: name.into(),
            type_descriptor: type_descriptor.into(),
            access_flags,
        });
        self
    }

    pub fn instance_field(
        mut self,
        name: impl Into<String>,
        type_descriptor: impl Into<String>,
        access_flags: AccessFlags,
    ) -> Self {
        self.instance_fields.push(FieldBuilder {
            name: name.into(),
            type_descriptor: type_descriptor.into(),
            access_flags,
        });
        self
    }

    pub fn direct_method(mut self, method: MethodBuilder) -> Self {
        self.direct_methods.push(method);
        self
    }

    pub fn virtual_method(mut self, method: MethodBuilder) -> Self {
        self.virtual_methods.push(method);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ProtoKey {
    shorty_idx: u32,
    return_type_idx: u32,
    param_type_idxs: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FieldKey {
    class_idx: u16,
    type_idx: u16,
    name_idx: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MethodKey {
    class_idx: u16,
    proto_idx: u16,
    name_idx: u32,
}

/// Clean-room DEX binary builder emitting valid DEX 035–041 files with valid SHA-1 & Adler-32.
///
/// Indices returned by `add_string`, `add_type`, `add_proto`, `add_field`, and `add_method`
/// are preserved verbatim in the emitted binary so bytecode instructions can embed them directly.
#[derive(Debug, Clone)]
pub struct DexBuilder {
    version: u32,
    strings: Vec<String>,
    string_map: BTreeMap<String, u32>,
    types: Vec<u32>,
    type_map: BTreeMap<u32, u32>,
    protos: Vec<ProtoKey>,
    proto_map: BTreeMap<ProtoKey, u32>,
    fields: Vec<FieldKey>,
    field_map: BTreeMap<FieldKey, u32>,
    methods: Vec<MethodKey>,
    method_map: BTreeMap<MethodKey, u32>,
    classes: Vec<ClassBuilder>,
}

impl Default for DexBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DexBuilder {
    /// Create a new DEX 035 builder.
    pub fn new() -> Self {
        Self {
            version: 35,
            strings: Vec::new(),
            string_map: BTreeMap::new(),
            types: Vec::new(),
            type_map: BTreeMap::new(),
            protos: Vec::new(),
            proto_map: BTreeMap::new(),
            fields: Vec::new(),
            field_map: BTreeMap::new(),
            methods: Vec::new(),
            method_map: BTreeMap::new(),
            classes: Vec::new(),
        }
    }

    /// Override DEX format version (35..=41). Defaults to 35.
    pub fn with_version(mut self, version: u32) -> ZydraResult<Self> {
        if !(35..=41).contains(&version) {
            return Err(ZydraError::Format(format!(
                "unsupported DEX builder version {version} (must be 35..=41)"
            )));
        }
        self.version = version;
        Ok(self)
    }

    /// Intern a string and return its `string_ids` index.
    pub fn add_string(&mut self, value: impl Into<String>) -> u32 {
        let s = value.into();
        if let Some(&idx) = self.string_map.get(&s) {
            return idx;
        }
        let idx = self.strings.len() as u32;
        self.string_map.insert(s.clone(), idx);
        self.strings.push(s);
        idx
    }

    /// Intern a type descriptor (e.g. `"Ljava/lang/Object;"`, `"I"`) and return its `type_ids` index.
    pub fn add_type(&mut self, descriptor: impl Into<String>) -> u32 {
        let str_idx = self.add_string(descriptor);
        if let Some(&idx) = self.type_map.get(&str_idx) {
            return idx;
        }
        let idx = self.types.len() as u32;
        self.type_map.insert(str_idx, idx);
        self.types.push(str_idx);
        idx
    }

    /// Intern a method prototype and return its `proto_ids` index.
    pub fn add_proto(&mut self, return_type: &str, params: &[&str]) -> u32 {
        let shorty = compute_shorty(return_type, params);
        let shorty_idx = self.add_string(shorty);
        let return_type_idx = self.add_type(return_type);
        let param_type_idxs: Vec<u32> = params.iter().map(|p| self.add_type(*p)).collect();

        let key = ProtoKey {
            shorty_idx,
            return_type_idx,
            param_type_idxs,
        };
        if let Some(&idx) = self.proto_map.get(&key) {
            return idx;
        }
        let idx = self.protos.len() as u32;
        self.proto_map.insert(key.clone(), idx);
        self.protos.push(key);
        idx
    }

    /// Intern a field reference and return its `field_ids` index.
    pub fn add_field(&mut self, class_desc: &str, name: &str, field_type: &str) -> u32 {
        let class_idx = self.add_type(class_desc) as u16;
        let type_idx = self.add_type(field_type) as u16;
        let name_idx = self.add_string(name);
        let key = FieldKey {
            class_idx,
            type_idx,
            name_idx,
        };
        if let Some(&idx) = self.field_map.get(&key) {
            return idx;
        }
        let idx = self.fields.len() as u32;
        self.field_map.insert(key, idx);
        self.fields.push(key);
        idx
    }

    /// Intern a method reference and return its `method_ids` index.
    pub fn add_method(
        &mut self,
        class_desc: &str,
        name: &str,
        return_type: &str,
        params: &[&str],
    ) -> u32 {
        let class_idx = self.add_type(class_desc) as u16;
        let proto_idx = self.add_proto(return_type, params) as u16;
        let name_idx = self.add_string(name);
        let key = MethodKey {
            class_idx,
            proto_idx,
            name_idx,
        };
        if let Some(&idx) = self.method_map.get(&key) {
            return idx;
        }
        let idx = self.methods.len() as u32;
        self.method_map.insert(key, idx);
        self.methods.push(key);
        idx
    }

    /// Register a class definition (and intern all its referenced types, fields, and methods).
    pub fn add_class(&mut self, class: ClassBuilder) -> &mut Self {
        self.add_type(&class.descriptor);
        if let Some(sup) = &class.superclass {
            self.add_type(sup);
        }
        for iface in &class.interfaces {
            self.add_type(iface);
        }
        if let Some(sf) = &class.source_file {
            self.add_string(sf);
        }
        for f in class.static_fields.iter().chain(class.instance_fields.iter()) {
            self.add_field(&class.descriptor, &f.name, &f.type_descriptor);
        }
        for m in class.direct_methods.iter().chain(class.virtual_methods.iter()) {
            let param_refs: Vec<&str> = m.params.iter().map(String::as_str).collect();
            self.add_method(&class.descriptor, &m.name, &m.return_type, &param_refs);
            if let Some(code) = &m.code {
                for tc in &code.try_catches {
                    for (exc_desc, _) in &tc.catches {
                        self.add_type(exc_desc);
                    }
                }
            }
        }
        self.classes.push(class);
        self
    }

    /// Build a complete, valid binary DEX buffer with SHA-1 signature and Adler-32 checksum.
    pub fn build(&mut self) -> Vec<u8> {
        // Pre-resolve class metadata so no new strings/types are added during layout.
        let resolved_classes: Vec<ResolvedClassSpec> = self
            .classes
            .clone()
            .into_iter()
            .map(|c| {
                let class_idx = self.add_type(&c.descriptor);
                let superclass_idx = c.superclass.as_deref().map(|s| self.add_type(s));
                let interfaces: Vec<u32> = c.interfaces.iter().map(|i| self.add_type(i)).collect();
                let source_file_idx = c.source_file.as_deref().map(|s| self.add_string(s));

                let mut static_fields: Vec<(u32, AccessFlags)> = c
                    .static_fields
                    .iter()
                    .map(|f| (self.add_field(&c.descriptor, &f.name, &f.type_descriptor), f.access_flags))
                    .collect();
                static_fields.sort_by_key(|(idx, _)| *idx);

                let mut instance_fields: Vec<(u32, AccessFlags)> = c
                    .instance_fields
                    .iter()
                    .map(|f| (self.add_field(&c.descriptor, &f.name, &f.type_descriptor), f.access_flags))
                    .collect();
                instance_fields.sort_by_key(|(idx, _)| *idx);

                let resolve_method_list = |list: &[MethodBuilder], this: &mut Self| {
                    let mut out: Vec<ResolvedMethodSpec> = list
                        .iter()
                        .map(|m| {
                            let param_refs: Vec<&str> = m.params.iter().map(String::as_str).collect();
                            let method_idx = this.add_method(
                                &c.descriptor,
                                &m.name,
                                &m.return_type,
                                &param_refs,
                            );
                            let code = m.code.as_ref().map(|cs| {
                                let resolved_tcs = cs
                                    .try_catches
                                    .iter()
                                    .map(|tc| ResolvedTryCatch {
                                        start_addr: tc.start_addr,
                                        insn_count: tc.insn_count,
                                        catches: tc
                                            .catches
                                            .iter()
                                            .map(|(desc, addr)| (this.add_type(desc), *addr))
                                            .collect(),
                                        catch_all_addr: tc.catch_all_addr,
                                    })
                                    .collect();
                                ResolvedCodeSpec {
                                    registers_size: cs.registers_size,
                                    ins_size: cs.ins_size,
                                    outs_size: cs.outs_size,
                                    insns: cs.insns.clone(),
                                    try_catches: resolved_tcs,
                                }
                            });
                            ResolvedMethodSpec {
                                method_idx,
                                access_flags: m.access_flags,
                                code,
                            }
                        })
                        .collect();
                    out.sort_by_key(|m| m.method_idx);
                    out
                };

                let direct_methods = resolve_method_list(&c.direct_methods, self);
                let virtual_methods = resolve_method_list(&c.virtual_methods, self);

                ResolvedClassSpec {
                    class_idx,
                    access_flags: c.access_flags,
                    superclass_idx,
                    interfaces,
                    source_file_idx,
                    static_fields,
                    instance_fields,
                    direct_methods,
                    virtual_methods,
                }
            })
            .collect();

        // Fixed header + ID tables layout.
        let header_size = STANDARD_HEADER_SIZE as usize;
        let string_ids_off = if self.strings.is_empty() { 0 } else { header_size };
        let mut cursor = header_size + self.strings.len() * 4;

        let type_ids_off = if self.types.is_empty() { 0 } else { cursor };
        cursor += self.types.len() * 4;

        let proto_ids_off = if self.protos.is_empty() { 0 } else { cursor };
        cursor += self.protos.len() * 12;

        let field_ids_off = if self.fields.is_empty() { 0 } else { cursor };
        cursor += self.fields.len() * 8;

        let method_ids_off = if self.methods.is_empty() { 0 } else { cursor };
        cursor += self.methods.len() * 8;

        let class_defs_off = if resolved_classes.is_empty() { 0 } else { cursor };
        cursor += resolved_classes.len() * 32;

        let data_off = align4(cursor);
        let mut buf = vec![0u8; data_off];

        let mut map_entries: Vec<(u16, u32, u32)> = Vec::new();
        map_entries.push((TYPE_HEADER_ITEM, 1, 0));
        if !self.strings.is_empty() {
            map_entries.push((TYPE_STRING_ID_ITEM, self.strings.len() as u32, string_ids_off as u32));
        }
        if !self.types.is_empty() {
            map_entries.push((TYPE_TYPE_ID_ITEM, self.types.len() as u32, type_ids_off as u32));
        }
        if !self.protos.is_empty() {
            map_entries.push((TYPE_PROTO_ID_ITEM, self.protos.len() as u32, proto_ids_off as u32));
        }
        if !self.fields.is_empty() {
            map_entries.push((TYPE_FIELD_ID_ITEM, self.fields.len() as u32, field_ids_off as u32));
        }
        if !self.methods.is_empty() {
            map_entries.push((TYPE_METHOD_ID_ITEM, self.methods.len() as u32, method_ids_off as u32));
        }
        if !resolved_classes.is_empty() {
            map_entries.push((TYPE_CLASS_DEF_ITEM, resolved_classes.len() as u32, class_defs_off as u32));
        }

        // 1. Emit type_lists (proto parameter lists + class interface lists), 4-byte aligned.
        let type_lists_start = buf.len() as u32;
        let mut type_lists_count: u32 = 0;

        let mut proto_param_offs = Vec::with_capacity(self.protos.len());
        for proto in &self.protos {
            if proto.param_type_idxs.is_empty() {
                proto_param_offs.push(0u32);
            } else {
                pad4(&mut buf);
                let off = buf.len() as u32;
                buf.extend_from_slice(&(proto.param_type_idxs.len() as u32).to_le_bytes());
                for &ti in &proto.param_type_idxs {
                    buf.extend_from_slice(&(ti as u16).to_le_bytes());
                }
                proto_param_offs.push(off);
                type_lists_count += 1;
            }
        }

        let mut class_iface_offs = Vec::with_capacity(resolved_classes.len());
        for c in &resolved_classes {
            if c.interfaces.is_empty() {
                class_iface_offs.push(0u32);
            } else {
                pad4(&mut buf);
                let off = buf.len() as u32;
                buf.extend_from_slice(&(c.interfaces.len() as u32).to_le_bytes());
                for &ti in &c.interfaces {
                    buf.extend_from_slice(&(ti as u16).to_le_bytes());
                }
                class_iface_offs.push(off);
                type_lists_count += 1;
            }
        }
        if type_lists_count > 0 {
            map_entries.push((TYPE_TYPE_LIST, type_lists_count, type_lists_start));
        }

        // 2. Emit code_items (4-byte aligned).
        pad4(&mut buf);
        let code_items_start = buf.len() as u32;
        let mut code_items_count: u32 = 0;
        let mut class_method_code_offs: Vec<(Vec<u32>, Vec<u32>)> =
            Vec::with_capacity(resolved_classes.len());

        for c in &resolved_classes {
            let mut direct_offs = Vec::with_capacity(c.direct_methods.len());
            for m in &c.direct_methods {
                if let Some(code) = &m.code {
                    pad4(&mut buf);
                    let off = buf.len() as u32;
                    emit_code_item(code, &mut buf);
                    direct_offs.push(off);
                    code_items_count += 1;
                } else {
                    direct_offs.push(0);
                }
            }
            let mut virtual_offs = Vec::with_capacity(c.virtual_methods.len());
            for m in &c.virtual_methods {
                if let Some(code) = &m.code {
                    pad4(&mut buf);
                    let off = buf.len() as u32;
                    emit_code_item(code, &mut buf);
                    virtual_offs.push(off);
                    code_items_count += 1;
                } else {
                    virtual_offs.push(0);
                }
            }
            class_method_code_offs.push((direct_offs, virtual_offs));
        }
        if code_items_count > 0 {
            map_entries.push((TYPE_CODE_ITEM, code_items_count, code_items_start));
        }

        // 3. Emit string_data_items.
        let string_data_start = buf.len() as u32;
        let mut string_data_offs = Vec::with_capacity(self.strings.len());
        for s in &self.strings {
            let off = buf.len() as u32;
            let utf16_len = s.encode_utf16().count() as u32;
            write_uleb128(utf16_len, &mut buf);
            buf.extend_from_slice(&encode_mutf8(s));
            buf.push(0);
            string_data_offs.push(off);
        }
        if !self.strings.is_empty() {
            map_entries.push((TYPE_STRING_DATA_ITEM, self.strings.len() as u32, string_data_start));
        }

        // 4. Emit class_data_items.
        let class_data_start = buf.len() as u32;
        let mut class_data_count: u32 = 0;
        let mut class_data_offs = Vec::with_capacity(resolved_classes.len());

        for (ci, c) in resolved_classes.iter().enumerate() {
            let has_data = !c.static_fields.is_empty()
                || !c.instance_fields.is_empty()
                || !c.direct_methods.is_empty()
                || !c.virtual_methods.is_empty();
            if !has_data {
                class_data_offs.push(0u32);
                continue;
            }
            let off = buf.len() as u32;
            write_uleb128(c.static_fields.len() as u32, &mut buf);
            write_uleb128(c.instance_fields.len() as u32, &mut buf);
            write_uleb128(c.direct_methods.len() as u32, &mut buf);
            write_uleb128(c.virtual_methods.len() as u32, &mut buf);

            emit_encoded_fields(&c.static_fields, &mut buf);
            emit_encoded_fields(&c.instance_fields, &mut buf);
            emit_encoded_methods(&c.direct_methods, &class_method_code_offs[ci].0, &mut buf);
            emit_encoded_methods(&c.virtual_methods, &class_method_code_offs[ci].1, &mut buf);

            class_data_offs.push(off);
            class_data_count += 1;
        }
        if class_data_count > 0 {
            map_entries.push((TYPE_CLASS_DATA_ITEM, class_data_count, class_data_start));
        }

        // 5. Emit map_list (4-byte aligned).
        pad4(&mut buf);
        let map_off = buf.len() as u32;
        map_entries.push((TYPE_MAP_LIST, 1, map_off));
        buf.extend_from_slice(&(map_entries.len() as u32).to_le_bytes());
        for &(item_type, size, offset) in &map_entries {
            buf.extend_from_slice(&item_type.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&size.to_le_bytes());
            buf.extend_from_slice(&offset.to_le_bytes());
        }

        // Align total file size to 4 bytes.
        pad4(&mut buf);
        let file_size = buf.len() as u32;
        let data_size = file_size - data_off as u32;

        // 6. Populate ID tables & class_defs.
        for (i, &off) in string_data_offs.iter().enumerate() {
            write_u32_at(&mut buf, string_ids_off + i * 4, off);
        }
        for (i, &desc_idx) in self.types.iter().enumerate() {
            write_u32_at(&mut buf, type_ids_off + i * 4, desc_idx);
        }
        for (i, proto) in self.protos.iter().enumerate() {
            let base = proto_ids_off + i * 12;
            write_u32_at(&mut buf, base, proto.shorty_idx);
            write_u32_at(&mut buf, base + 4, proto.return_type_idx);
            write_u32_at(&mut buf, base + 8, proto_param_offs[i]);
        }
        for (i, field) in self.fields.iter().enumerate() {
            let base = field_ids_off + i * 8;
            write_u16_at(&mut buf, base, field.class_idx);
            write_u16_at(&mut buf, base + 2, field.type_idx);
            write_u32_at(&mut buf, base + 4, field.name_idx);
        }
        for (i, method) in self.methods.iter().enumerate() {
            let base = method_ids_off + i * 8;
            write_u16_at(&mut buf, base, method.class_idx);
            write_u16_at(&mut buf, base + 2, method.proto_idx);
            write_u32_at(&mut buf, base + 4, method.name_idx);
        }
        for (i, c) in resolved_classes.iter().enumerate() {
            let base = class_defs_off + i * 32;
            write_u32_at(&mut buf, base, c.class_idx);
            write_u32_at(&mut buf, base + 4, c.access_flags.bits());
            write_u32_at(&mut buf, base + 8, c.superclass_idx.unwrap_or(NO_INDEX));
            write_u32_at(&mut buf, base + 12, class_iface_offs[i]);
            write_u32_at(&mut buf, base + 16, c.source_file_idx.unwrap_or(NO_INDEX));
            write_u32_at(&mut buf, base + 20, 0);
            write_u32_at(&mut buf, base + 24, class_data_offs[i]);
            write_u32_at(&mut buf, base + 28, 0);
        }

        // 7. Populate DEX header.
        let magic_str = format!("dex\n{:03}\0", self.version);
        buf[0..8].copy_from_slice(magic_str.as_bytes());
        write_u32_at(&mut buf, 32, file_size);
        write_u32_at(&mut buf, 36, STANDARD_HEADER_SIZE);
        write_u32_at(&mut buf, 40, ENDIAN_CONSTANT);
        write_u32_at(&mut buf, 44, 0); // link_size
        write_u32_at(&mut buf, 48, 0); // link_off
        write_u32_at(&mut buf, 52, map_off);
        write_u32_at(&mut buf, 56, self.strings.len() as u32);
        write_u32_at(&mut buf, 60, string_ids_off as u32);
        write_u32_at(&mut buf, 64, self.types.len() as u32);
        write_u32_at(&mut buf, 68, type_ids_off as u32);
        write_u32_at(&mut buf, 72, self.protos.len() as u32);
        write_u32_at(&mut buf, 76, proto_ids_off as u32);
        write_u32_at(&mut buf, 80, self.fields.len() as u32);
        write_u32_at(&mut buf, 84, field_ids_off as u32);
        write_u32_at(&mut buf, 88, self.methods.len() as u32);
        write_u32_at(&mut buf, 92, method_ids_off as u32);
        write_u32_at(&mut buf, 96, resolved_classes.len() as u32);
        write_u32_at(&mut buf, 100, class_defs_off as u32);
        write_u32_at(&mut buf, 104, data_size);
        write_u32_at(&mut buf, 108, data_off as u32);

        // 8. Compute SHA-1 signature over bytes [32..] and Adler-32 checksum over bytes [12..].
        let sig = sha1(&buf[32..]);
        buf[12..32].copy_from_slice(&sig);
        let csum = adler32(&buf[12..]);
        write_u32_at(&mut buf, 8, csum);

        buf
    }
}

struct ResolvedTryCatch {
    start_addr: u32,
    insn_count: u16,
    catches: Vec<(u32, u32)>,
    catch_all_addr: Option<u32>,
}

struct ResolvedCodeSpec {
    registers_size: u16,
    ins_size: u16,
    outs_size: u16,
    insns: Vec<u16>,
    try_catches: Vec<ResolvedTryCatch>,
}

struct ResolvedMethodSpec {
    method_idx: u32,
    access_flags: AccessFlags,
    code: Option<ResolvedCodeSpec>,
}

struct ResolvedClassSpec {
    class_idx: u32,
    access_flags: AccessFlags,
    superclass_idx: Option<u32>,
    interfaces: Vec<u32>,
    source_file_idx: Option<u32>,
    static_fields: Vec<(u32, AccessFlags)>,
    instance_fields: Vec<(u32, AccessFlags)>,
    direct_methods: Vec<ResolvedMethodSpec>,
    virtual_methods: Vec<ResolvedMethodSpec>,
}

fn emit_code_item(code: &ResolvedCodeSpec, out: &mut Vec<u8>) {
    out.extend_from_slice(&code.registers_size.to_le_bytes());
    out.extend_from_slice(&code.ins_size.to_le_bytes());
    out.extend_from_slice(&code.outs_size.to_le_bytes());
    out.extend_from_slice(&(code.try_catches.len() as u16).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // debug_info_off
    out.extend_from_slice(&(code.insns.len() as u32).to_le_bytes());
    for &unit in &code.insns {
        out.extend_from_slice(&unit.to_le_bytes());
    }

    if !code.try_catches.is_empty() {
        if (code.insns.len() % 2) == 1 {
            out.extend_from_slice(&0u16.to_le_bytes()); // 4-byte alignment padding before tries
        }
        // Encode catch handler list first so we know exact relative byte offsets for each try_item.
        let mut handler_buf = Vec::new();
        write_uleb128(code.try_catches.len() as u32, &mut handler_buf);
        let mut handler_offs = Vec::with_capacity(code.try_catches.len());

        for tc in &code.try_catches {
            handler_offs.push(handler_buf.len() as u16);
            let count = tc.catches.len() as i32;
            let signed_size = if tc.catch_all_addr.is_some() {
                -count
            } else {
                count
            };
            write_sleb128(signed_size, &mut handler_buf);
            for &(type_idx, addr) in &tc.catches {
                write_uleb128(type_idx, &mut handler_buf);
                write_uleb128(addr, &mut handler_buf);
            }
            if let Some(catch_all) = tc.catch_all_addr {
                write_uleb128(catch_all, &mut handler_buf);
            }
        }

        for (tc, handler_off) in code.try_catches.iter().zip(handler_offs) {
            out.extend_from_slice(&tc.start_addr.to_le_bytes());
            out.extend_from_slice(&tc.insn_count.to_le_bytes());
            out.extend_from_slice(&handler_off.to_le_bytes());
        }
        out.extend_from_slice(&handler_buf);
    }
}

fn emit_encoded_fields(fields: &[(u32, AccessFlags)], out: &mut Vec<u8>) {
    let mut prev = 0u32;
    for (i, &(idx, flags)) in fields.iter().enumerate() {
        let diff = if i == 0 { idx } else { idx - prev };
        write_uleb128(diff, out);
        write_uleb128(flags.bits(), out);
        prev = idx;
    }
}

fn emit_encoded_methods(methods: &[ResolvedMethodSpec], code_offs: &[u32], out: &mut Vec<u8>) {
    let mut prev = 0u32;
    for (i, m) in methods.iter().enumerate() {
        let diff = if i == 0 {
            m.method_idx
        } else {
            m.method_idx - prev
        };
        write_uleb128(diff, out);
        write_uleb128(m.access_flags.bits(), out);
        write_uleb128(code_offs[i], out);
        prev = m.method_idx;
    }
}

fn compute_shorty(return_type: &str, params: &[&str]) -> String {
    let mut out = String::with_capacity(1 + params.len());
    out.push(shorty_char(return_type));
    for p in params {
        out.push(shorty_char(p));
    }
    out
}

fn shorty_char(desc: &str) -> char {
    match desc.as_bytes().first().copied() {
        Some(b'L') | Some(b'[') => 'L',
        Some(c) => c as char,
        None => 'V',
    }
}

#[inline]
fn align4(n: usize) -> usize {
    (n + 3) & !3
}

#[inline]
fn pad4(buf: &mut Vec<u8>) {
    while (buf.len() & 3) != 0 {
        buf.push(0);
    }
}

#[inline]
fn write_u16_at(buf: &mut [u8], offset: usize, val: u16) {
    buf[offset..offset + 2].copy_from_slice(&val.to_le_bytes());
}

#[inline]
fn write_u32_at(buf: &mut [u8], offset: usize, val: u32) {
    buf[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
}
