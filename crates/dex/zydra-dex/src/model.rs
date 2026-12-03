//! DEX 035–041 data model: headers, ID tables, class definitions, code items, and access flags.

use bitflags::bitflags;
use serde::{Deserialize, Serialize};

/// DEX standard little-endian byte order constant (`0x12345678`).
pub const ENDIAN_CONSTANT: u32 = 0x1234_5678;

/// DEX reverse-endian constant (`0x78563412`), rejected by this parser.
pub const REVERSE_ENDIAN_CONSTANT: u32 = 0x7856_3412;

/// Sentinel indicating "no index" in DEX tables.
pub const NO_INDEX: u32 = 0xFFFF_FFFF;

/// Standard DEX header size (112 bytes).
pub const STANDARD_HEADER_SIZE: u32 = 0x70;

bitflags! {
    /// DEX access flags for classes, fields, and methods.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct AccessFlags: u32 {
        const PUBLIC                = 0x0000_0001;
        const PRIVATE               = 0x0000_0002;
        const PROTECTED             = 0x0000_0004;
        const STATIC                = 0x0000_0008;
        const FINAL                 = 0x0000_0010;
        const SYNCHRONIZED          = 0x0000_0020;
        const VOLATILE              = 0x0000_0040;
        const BRIDGE                = 0x0000_0040;
        const TRANSIENT             = 0x0000_0080;
        const VARARGS               = 0x0000_0080;
        const NATIVE                = 0x0000_0100;
        const INTERFACE             = 0x0000_0200;
        const ABSTRACT              = 0x0000_0400;
        const STRICT                = 0x0000_0800;
        const SYNTHETIC             = 0x0000_1000;
        const ANNOTATION            = 0x0000_2000;
        const ENUM                  = 0x0000_4000;
        const CONSTRUCTOR           = 0x0001_0000;
        const DECLARED_SYNCHRONIZED = 0x0002_0000;
    }
}

impl Serialize for AccessFlags {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.bits())
    }
}

impl<'de> Deserialize<'de> for AccessFlags {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bits = u32::deserialize(deserializer)?;
        Ok(AccessFlags::from_bits_truncate(bits))
    }
}

/// Parsed DEX file header (`header_item`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DexHeader {
    pub magic: [u8; 8],
    pub version: u32,
    pub checksum: u32,
    pub signature: [u8; 20],
    pub file_size: u32,
    pub header_size: u32,
    pub endian_tag: u32,
    pub link_size: u32,
    pub link_off: u32,
    pub map_off: u32,
    pub string_ids_size: u32,
    pub string_ids_off: u32,
    pub type_ids_size: u32,
    pub type_ids_off: u32,
    pub proto_ids_size: u32,
    pub proto_ids_off: u32,
    pub field_ids_size: u32,
    pub field_ids_off: u32,
    pub method_ids_size: u32,
    pub method_ids_off: u32,
    pub class_defs_size: u32,
    pub class_defs_off: u32,
    pub data_size: u32,
    pub data_off: u32,
    /// Optional DEX 041 container size field (`header_size >= 0x78`).
    pub container_size: Option<u32>,
    /// Optional DEX 041 header offset field (`header_size >= 0x78`).
    pub header_offset: Option<u32>,
}

/// Entry in the `type_ids` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypeId {
    pub descriptor_idx: u32,
}

/// Entry in the `proto_ids` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtoId {
    pub shorty_idx: u32,
    pub return_type_idx: u32,
    pub parameters_off: u32,
    pub parameter_type_idxs: Vec<u32>,
}

/// Entry in the `field_ids` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldId {
    pub class_idx: u16,
    pub type_idx: u16,
    pub name_idx: u32,
}

/// Entry in the `method_ids` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodId {
    pub class_idx: u16,
    pub proto_idx: u16,
    pub name_idx: u32,
}

/// Entry in the `class_defs` table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassDef {
    pub class_idx: u32,
    pub access_flags: AccessFlags,
    pub superclass_idx: Option<u32>,
    pub interfaces_off: u32,
    pub interfaces: Vec<u32>,
    pub source_file_idx: Option<u32>,
    pub annotations_off: u32,
    pub class_data_off: u32,
    pub static_values_off: u32,
    pub class_data: Option<ClassData>,
}

/// Parsed `class_data_item`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ClassData {
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
}

/// Decoded `encoded_field` inside `class_data_item`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodedField {
    pub field_idx: u32,
    pub access_flags: AccessFlags,
}

/// Decoded `encoded_method` inside `class_data_item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodedMethod {
    pub method_idx: u32,
    pub access_flags: AccessFlags,
    pub code_off: u32,
    pub code: Option<CodeItem>,
}

/// Parsed `code_item`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeItem {
    pub registers_size: u16,
    pub ins_size: u16,
    pub outs_size: u16,
    pub tries_size: u16,
    pub debug_info_off: u32,
    pub insns: Vec<u16>,
    pub tries: Vec<TryItem>,
    pub catch_handlers: Vec<EncodedCatchHandler>,
}

impl CodeItem {
    /// Raw Dalvik 16-bit code units.
    pub fn insns(&self) -> &[u16] {
        &self.insns
    }
}

/// Exception `try_item` inside a `code_item`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TryItem {
    pub start_addr: u32,
    pub insn_count: u16,
    pub handler_off: u16,
    /// Resolved index into `CodeItem::catch_handlers` when parsed cleanly.
    pub handler_idx: Option<usize>,
}

/// Single `(exception_type, handler_addr)` pair inside an `encoded_catch_handler`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchTypeAddr {
    pub type_idx: u32,
    pub addr: u32,
}

/// Parsed `encoded_catch_handler`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodedCatchHandler {
    /// Byte offset from start of `encoded_catch_handler_list` (matches `TryItem::handler_off`).
    pub byte_offset: u16,
    pub handlers: Vec<CatchTypeAddr>,
    pub catch_all_addr: Option<u32>,
}

/// Entry in the DEX `map_list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapItem {
    pub item_type: u16,
    pub size: u32,
    pub offset: u32,
}

/// Human-readable resolved field reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedField<'a> {
    pub class_descriptor: &'a str,
    pub name: &'a str,
    pub type_descriptor: &'a str,
}

/// Human-readable resolved method reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedMethod {
    pub class_descriptor: String,
    pub name: String,
    pub proto_descriptor: String,
    pub return_type: String,
    pub parameter_types: Vec<String>,
}

/// Fully parsed clean-room representation of a DEX 035–041 binary file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DexFile {
    pub header: DexHeader,
    pub strings: Vec<String>,
    pub type_ids: Vec<TypeId>,
    pub proto_ids: Vec<ProtoId>,
    pub field_ids: Vec<FieldId>,
    pub method_ids: Vec<MethodId>,
    pub class_defs: Vec<ClassDef>,
    pub map_items: Vec<MapItem>,
}

impl DexFile {
    /// Lookup a string from `string_ids` by index.
    pub fn string(&self, idx: u32) -> Option<&str> {
        self.strings.get(idx as usize).map(String::as_str)
    }

    /// Lookup a type descriptor string (e.g. `"Ljava/lang/Object;"`) from `type_ids` by index.
    pub fn type_descriptor(&self, idx: u32) -> Option<&str> {
        let type_id = self.type_ids.get(idx as usize)?;
        self.string(type_id.descriptor_idx)
    }

    /// Format a method prototype as JVM/DEX descriptor syntax, e.g. `"(II)I"` or `"()V"`.
    pub fn proto_descriptor(&self, idx: u32) -> Option<String> {
        let proto = self.proto_ids.get(idx as usize)?;
        let ret = self.type_descriptor(proto.return_type_idx)?;
        let mut out = String::from("(");
        for &param_idx in &proto.parameter_type_idxs {
            out.push_str(self.type_descriptor(param_idx)?);
        }
        out.push(')');
        out.push_str(ret);
        Some(out)
    }

    /// Resolve a `field_ids` entry into class, name, and type descriptors.
    pub fn resolve_field(&self, idx: u32) -> Option<ResolvedField<'_>> {
        let field = self.field_ids.get(idx as usize)?;
        Some(ResolvedField {
            class_descriptor: self.type_descriptor(u32::from(field.class_idx))?,
            name: self.string(field.name_idx)?,
            type_descriptor: self.type_descriptor(u32::from(field.type_idx))?,
        })
    }

    /// Resolve a `method_ids` entry into class, name, and prototype descriptor.
    pub fn resolve_method(&self, idx: u32) -> Option<ResolvedMethod> {
        let method = self.method_ids.get(idx as usize)?;
        let class_descriptor = self.type_descriptor(u32::from(method.class_idx))?.to_string();
        let name = self.string(method.name_idx)?.to_string();
        let proto = self.proto_ids.get(usize::from(method.proto_idx))?;
        let return_type = self.type_descriptor(proto.return_type_idx)?.to_string();
        let mut parameter_types = Vec::with_capacity(proto.parameter_type_idxs.len());
        let mut proto_descriptor = String::from("(");
        for &param_idx in &proto.parameter_type_idxs {
            let td = self.type_descriptor(param_idx)?;
            proto_descriptor.push_str(td);
            parameter_types.push(td.to_string());
        }
        proto_descriptor.push(')');
        proto_descriptor.push_str(&return_type);

        Some(ResolvedMethod {
            class_descriptor,
            name,
            proto_descriptor,
            return_type,
            parameter_types,
        })
    }

    /// Return the class descriptor for a `ClassDef`.
    pub fn class_descriptor(&self, class_def: &ClassDef) -> Option<&str> {
        self.type_descriptor(class_def.class_idx)
    }

    /// Find a class definition by its DEX descriptor (e.g. `"Lcom/example/Main;"`).
    pub fn find_class(&self, descriptor: &str) -> Option<&ClassDef> {
        self.class_defs
            .iter()
            .find(|cd| self.class_descriptor(cd) == Some(descriptor))
    }

    /// Find an encoded method (direct or virtual) by class descriptor, method name, and proto descriptor.
    pub fn find_method(
        &self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
    ) -> Option<&EncodedMethod> {
        let class_def = self.find_class(class_descriptor)?;
        let class_data = class_def.class_data.as_ref()?;
        class_data
            .direct_methods
            .iter()
            .chain(class_data.virtual_methods.iter())
            .find(|m| {
                self.resolve_method(m.method_idx)
                    .map(|r| r.name == method_name && r.proto_descriptor == proto_descriptor)
                    .unwrap_or(false)
            })
    }
}
