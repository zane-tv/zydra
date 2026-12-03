//! Clean-room DEX 035–041 binary parser.

use crate::encoding::{
    adler32, decode_mutf8, read_sleb128, read_u16_le, read_u32_le, read_uleb128, sha1,
};
use crate::model::{
    AccessFlags, CatchTypeAddr, ClassData, ClassDef, CodeItem, DexFile, DexHeader,
    EncodedCatchHandler, EncodedField, EncodedMethod, FieldId, MapItem, MethodId, ProtoId,
    TryItem, TypeId, ENDIAN_CONSTANT, NO_INDEX, REVERSE_ENDIAN_CONSTANT, STANDARD_HEADER_SIZE,
};
use zydra_types::{ZydraError, ZydraResult};

/// Options controlling DEX validation strictness during parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DexParseOptions {
    /// Verify header Adler-32 checksum over bytes `[12..file_size]`.
    pub verify_checksum: bool,
    /// Verify header SHA-1 signature over bytes `[32..file_size]`.
    pub verify_signature: bool,
}

impl Default for DexParseOptions {
    fn default() -> Self {
        Self {
            verify_checksum: true,
            verify_signature: false,
        }
    }
}

impl DexFile {
    /// Parse a DEX 035–041 binary buffer, validating magic, endianness, header, and Adler-32 checksum.
    pub fn parse(bytes: &[u8]) -> ZydraResult<Self> {
        Self::parse_with_options(bytes, DexParseOptions::default())
    }

    /// Parse a DEX 035–041 binary buffer with explicit validation options.
    pub fn parse_with_options(bytes: &[u8], opts: DexParseOptions) -> ZydraResult<Self> {
        let header = parse_header(bytes)?;
        let dex_slice = bytes
            .get(..header.file_size as usize)
            .ok_or_else(|| {
                ZydraError::Format(format!(
                    "DEX file_size {} exceeds input buffer length {}",
                    header.file_size,
                    bytes.len()
                ))
            })?;

        if opts.verify_checksum {
            let computed = adler32(&dex_slice[12..]);
            if computed != header.checksum {
                return Err(ZydraError::Format(format!(
                    "DEX Adler-32 checksum mismatch: header=0x{:08x}, computed=0x{:08x}",
                    header.checksum, computed
                )));
            }
        }

        if opts.verify_signature {
            let computed_sig = sha1(&dex_slice[32..]);
            if computed_sig != header.signature {
                return Err(ZydraError::Format(
                    "DEX SHA-1 signature mismatch".to_string(),
                ));
            }
        }

        let strings = parse_strings(dex_slice, &header)?;
        let type_ids = parse_type_ids(dex_slice, &header, strings.len())?;
        let proto_ids = parse_proto_ids(dex_slice, &header, strings.len(), type_ids.len())?;
        let field_ids = parse_field_ids(dex_slice, &header, strings.len(), type_ids.len())?;
        let method_ids =
            parse_method_ids(dex_slice, &header, strings.len(), type_ids.len(), proto_ids.len())?;
        let class_defs = parse_class_defs(
            dex_slice,
            &header,
            strings.len(),
            type_ids.len(),
            field_ids.len(),
            method_ids.len(),
        )?;
        let map_items = parse_map_list(dex_slice, header.map_off)?;

        Ok(DexFile {
            header,
            strings,
            type_ids,
            proto_ids,
            field_ids,
            method_ids,
            class_defs,
            map_items,
        })
    }

    /// Verify the SHA-1 signature stored in the header against raw DEX bytes.
    pub fn verify_sha1_signature(bytes: &[u8]) -> ZydraResult<bool> {
        let header = parse_header(bytes)?;
        let dex_slice = bytes.get(..header.file_size as usize).ok_or_else(|| {
            ZydraError::Format("DEX file_size exceeds buffer length".to_string())
        })?;
        Ok(sha1(&dex_slice[32..]) == header.signature)
    }
}

fn parse_header(bytes: &[u8]) -> ZydraResult<DexHeader> {
    if bytes.len() < STANDARD_HEADER_SIZE as usize {
        return Err(ZydraError::Format(format!(
            "DEX buffer too small: {} bytes (minimum {})",
            bytes.len(),
            STANDARD_HEADER_SIZE
        )));
    }

    let mut magic = [0u8; 8];
    magic.copy_from_slice(&bytes[0..8]);
    let version = parse_dex_magic(&magic)?;

    let checksum = read_u32_le(bytes, 8)?;
    let mut signature = [0u8; 20];
    signature.copy_from_slice(&bytes[12..32]);

    let file_size = read_u32_le(bytes, 32)?;
    let header_size = read_u32_le(bytes, 36)?;
    let endian_tag = read_u32_le(bytes, 40)?;

    if endian_tag == REVERSE_ENDIAN_CONSTANT {
        return Err(ZydraError::Format(
            "reverse-endian DEX files are not supported".to_string(),
        ));
    }
    if endian_tag != ENDIAN_CONSTANT {
        return Err(ZydraError::Format(format!(
            "invalid DEX endian_tag: 0x{endian_tag:08x}"
        )));
    }

    if header_size < STANDARD_HEADER_SIZE {
        return Err(ZydraError::Format(format!(
            "invalid DEX header_size: 0x{header_size:x} (expected >= 0x{STANDARD_HEADER_SIZE:x})"
        )));
    }
    if version < 41 && header_size != STANDARD_HEADER_SIZE {
        return Err(ZydraError::Format(format!(
            "invalid DEX 0{version} header_size: 0x{header_size:x} (expected 0x{STANDARD_HEADER_SIZE:x})"
        )));
    }
    if file_size < header_size {
        return Err(ZydraError::Format(format!(
            "invalid DEX file_size {file_size} < header_size {header_size}"
        )));
    }

    let link_size = read_u32_le(bytes, 44)?;
    let link_off = read_u32_le(bytes, 48)?;
    let map_off = read_u32_le(bytes, 52)?;
    let string_ids_size = read_u32_le(bytes, 56)?;
    let string_ids_off = read_u32_le(bytes, 60)?;
    let type_ids_size = read_u32_le(bytes, 64)?;
    let type_ids_off = read_u32_le(bytes, 68)?;
    let proto_ids_size = read_u32_le(bytes, 72)?;
    let proto_ids_off = read_u32_le(bytes, 76)?;
    let field_ids_size = read_u32_le(bytes, 80)?;
    let field_ids_off = read_u32_le(bytes, 84)?;
    let method_ids_size = read_u32_le(bytes, 88)?;
    let method_ids_off = read_u32_le(bytes, 92)?;
    let class_defs_size = read_u32_le(bytes, 96)?;
    let class_defs_off = read_u32_le(bytes, 100)?;
    let data_size = read_u32_le(bytes, 104)?;
    let data_off = read_u32_le(bytes, 108)?;

    let (container_size, header_offset) = if version >= 41 && header_size >= 0x78 {
        if bytes.len() < 0x78 {
            return Err(ZydraError::Format(
                "truncated DEX 041 extended header".to_string(),
            ));
        }
        (
            Some(read_u32_le(bytes, 112)?),
            Some(read_u32_le(bytes, 116)?),
        )
    } else {
        (None, None)
    };

    Ok(DexHeader {
        magic,
        version,
        checksum,
        signature,
        file_size,
        header_size,
        endian_tag,
        link_size,
        link_off,
        map_off,
        string_ids_size,
        string_ids_off,
        type_ids_size,
        type_ids_off,
        proto_ids_size,
        proto_ids_off,
        field_ids_size,
        field_ids_off,
        method_ids_size,
        method_ids_off,
        class_defs_size,
        class_defs_off,
        data_size,
        data_off,
        container_size,
        header_offset,
    })
}

fn parse_dex_magic(magic: &[u8; 8]) -> ZydraResult<u32> {
    if &magic[0..4] != b"dex\n" || magic[7] != 0 {
        return Err(ZydraError::Format(format!(
            "invalid DEX magic bytes: {:02x?}",
            magic
        )));
    }
    let ver_str = std::str::from_utf8(&magic[4..7]).map_err(|_| {
        ZydraError::Format(format!("non-ASCII DEX version in magic: {:02x?}", magic))
    })?;
    let version: u32 = ver_str.parse().map_err(|_| {
        ZydraError::Format(format!("invalid numeric DEX version '{ver_str}'"))
    })?;
    if !(35..=41).contains(&version) {
        return Err(ZydraError::Format(format!(
            "unsupported DEX version 0{version} (supported: 035..=041)"
        )));
    }
    Ok(version)
}

fn checked_table_range(
    bytes_len: usize,
    offset: u32,
    count: u32,
    entry_size: usize,
    label: &str,
) -> ZydraResult<usize> {
    if count == 0 {
        return Ok(0);
    }
    let start = offset as usize;
    let total = (count as usize)
        .checked_mul(entry_size)
        .ok_or_else(|| ZydraError::Format(format!("{label} table size overflow")))?;
    let end = start
        .checked_add(total)
        .ok_or_else(|| ZydraError::Format(format!("{label} table end overflow")))?;
    if end > bytes_len {
        return Err(ZydraError::Format(format!(
            "{label} table (offset 0x{offset:x}, count {count}) exceeds DEX size {bytes_len}"
        )));
    }
    Ok(start)
}

fn parse_strings(bytes: &[u8], header: &DexHeader) -> ZydraResult<Vec<String>> {
    let start = checked_table_range(
        bytes.len(),
        header.string_ids_off,
        header.string_ids_size,
        4,
        "string_ids",
    )?;
    let mut strings = Vec::with_capacity(header.string_ids_size as usize);

    for i in 0..header.string_ids_size as usize {
        let data_off = read_u32_le(bytes, start + i * 4)? as usize;
        if data_off >= bytes.len() {
            return Err(ZydraError::Format(format!(
                "string_data_off 0x{data_off:x} out of bounds for string index {i}"
            )));
        }
        let mut cursor = data_off;
        let _utf16_len = read_uleb128(bytes, &mut cursor)?;
        let nul_rel = bytes[cursor..]
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| {
                ZydraError::Format(format!(
                    "unterminated string_data_item for string index {i} at 0x{data_off:x}"
                ))
            })?;
        let raw_mutf8 = &bytes[cursor..cursor + nul_rel];
        let decoded = decode_mutf8(raw_mutf8)?;
        strings.push(decoded);
    }

    Ok(strings)
}

fn parse_type_ids(
    bytes: &[u8],
    header: &DexHeader,
    string_count: usize,
) -> ZydraResult<Vec<TypeId>> {
    let start = checked_table_range(
        bytes.len(),
        header.type_ids_off,
        header.type_ids_size,
        4,
        "type_ids",
    )?;
    let mut out = Vec::with_capacity(header.type_ids_size as usize);

    for i in 0..header.type_ids_size as usize {
        let descriptor_idx = read_u32_le(bytes, start + i * 4)?;
        if (descriptor_idx as usize) >= string_count {
            return Err(ZydraError::Format(format!(
                "type_id[{i}].descriptor_idx {descriptor_idx} out of bounds (strings={string_count})"
            )));
        }
        out.push(TypeId { descriptor_idx });
    }

    Ok(out)
}

fn parse_type_list(bytes: &[u8], offset: u32, type_count: usize) -> ZydraResult<Vec<u32>> {
    if offset == 0 {
        return Ok(Vec::new());
    }
    let off = offset as usize;
    let size = read_u32_le(bytes, off)? as usize;
    let list_start = off + 4;
    let byte_len = size
        .checked_mul(2)
        .ok_or_else(|| ZydraError::Format("type_list size overflow".to_string()))?;
    let end = list_start
        .checked_add(byte_len)
        .ok_or_else(|| ZydraError::Format("type_list end overflow".to_string()))?;
    if end > bytes.len() {
        return Err(ZydraError::Format(format!(
            "type_list at 0x{offset:x} (size {size}) exceeds DEX bounds"
        )));
    }

    let mut params = Vec::with_capacity(size);
    for i in 0..size {
        let type_idx = u32::from(read_u16_le(bytes, list_start + i * 2)?);
        if (type_idx as usize) >= type_count {
            return Err(ZydraError::Format(format!(
                "type_list entry {type_idx} out of bounds (types={type_count})"
            )));
        }
        params.push(type_idx);
    }
    Ok(params)
}

fn parse_proto_ids(
    bytes: &[u8],
    header: &DexHeader,
    string_count: usize,
    type_count: usize,
) -> ZydraResult<Vec<ProtoId>> {
    let start = checked_table_range(
        bytes.len(),
        header.proto_ids_off,
        header.proto_ids_size,
        12,
        "proto_ids",
    )?;
    let mut out = Vec::with_capacity(header.proto_ids_size as usize);

    for i in 0..header.proto_ids_size as usize {
        let base = start + i * 12;
        let shorty_idx = read_u32_le(bytes, base)?;
        let return_type_idx = read_u32_le(bytes, base + 4)?;
        let parameters_off = read_u32_le(bytes, base + 8)?;

        if (shorty_idx as usize) >= string_count {
            return Err(ZydraError::Format(format!(
                "proto_id[{i}].shorty_idx {shorty_idx} out of bounds"
            )));
        }
        if (return_type_idx as usize) >= type_count {
            return Err(ZydraError::Format(format!(
                "proto_id[{i}].return_type_idx {return_type_idx} out of bounds"
            )));
        }
        let parameter_type_idxs = parse_type_list(bytes, parameters_off, type_count)?;
        out.push(ProtoId {
            shorty_idx,
            return_type_idx,
            parameters_off,
            parameter_type_idxs,
        });
    }

    Ok(out)
}

fn parse_field_ids(
    bytes: &[u8],
    header: &DexHeader,
    string_count: usize,
    type_count: usize,
) -> ZydraResult<Vec<FieldId>> {
    let start = checked_table_range(
        bytes.len(),
        header.field_ids_off,
        header.field_ids_size,
        8,
        "field_ids",
    )?;
    let mut out = Vec::with_capacity(header.field_ids_size as usize);

    for i in 0..header.field_ids_size as usize {
        let base = start + i * 8;
        let class_idx = read_u16_le(bytes, base)?;
        let type_idx = read_u16_le(bytes, base + 2)?;
        let name_idx = read_u32_le(bytes, base + 4)?;

        if usize::from(class_idx) >= type_count || usize::from(type_idx) >= type_count {
            return Err(ZydraError::Format(format!(
                "field_id[{i}] references invalid type index"
            )));
        }
        if (name_idx as usize) >= string_count {
            return Err(ZydraError::Format(format!(
                "field_id[{i}].name_idx {name_idx} out of bounds"
            )));
        }
        out.push(FieldId {
            class_idx,
            type_idx,
            name_idx,
        });
    }

    Ok(out)
}

fn parse_method_ids(
    bytes: &[u8],
    header: &DexHeader,
    string_count: usize,
    type_count: usize,
    proto_count: usize,
) -> ZydraResult<Vec<MethodId>> {
    let start = checked_table_range(
        bytes.len(),
        header.method_ids_off,
        header.method_ids_size,
        8,
        "method_ids",
    )?;
    let mut out = Vec::with_capacity(header.method_ids_size as usize);

    for i in 0..header.method_ids_size as usize {
        let base = start + i * 8;
        let class_idx = read_u16_le(bytes, base)?;
        let proto_idx = read_u16_le(bytes, base + 2)?;
        let name_idx = read_u32_le(bytes, base + 4)?;

        if usize::from(class_idx) >= type_count {
            return Err(ZydraError::Format(format!(
                "method_id[{i}].class_idx {class_idx} out of bounds"
            )));
        }
        if usize::from(proto_idx) >= proto_count {
            return Err(ZydraError::Format(format!(
                "method_id[{i}].proto_idx {proto_idx} out of bounds"
            )));
        }
        if (name_idx as usize) >= string_count {
            return Err(ZydraError::Format(format!(
                "method_id[{i}].name_idx {name_idx} out of bounds"
            )));
        }
        out.push(MethodId {
            class_idx,
            proto_idx,
            name_idx,
        });
    }

    Ok(out)
}

fn parse_class_defs(
    bytes: &[u8],
    header: &DexHeader,
    string_count: usize,
    type_count: usize,
    field_count: usize,
    method_count: usize,
) -> ZydraResult<Vec<ClassDef>> {
    let start = checked_table_range(
        bytes.len(),
        header.class_defs_off,
        header.class_defs_size,
        32,
        "class_defs",
    )?;
    let mut out = Vec::with_capacity(header.class_defs_size as usize);

    for i in 0..header.class_defs_size as usize {
        let base = start + i * 32;
        let class_idx = read_u32_le(bytes, base)?;
        let access_flags_raw = read_u32_le(bytes, base + 4)?;
        let superclass_raw = read_u32_le(bytes, base + 8)?;
        let interfaces_off = read_u32_le(bytes, base + 12)?;
        let source_file_raw = read_u32_le(bytes, base + 16)?;
        let annotations_off = read_u32_le(bytes, base + 20)?;
        let class_data_off = read_u32_le(bytes, base + 24)?;
        let static_values_off = read_u32_le(bytes, base + 28)?;

        if (class_idx as usize) >= type_count {
            return Err(ZydraError::Format(format!(
                "class_def[{i}].class_idx {class_idx} out of bounds"
            )));
        }
        let superclass_idx = if superclass_raw == NO_INDEX {
            None
        } else {
            if (superclass_raw as usize) >= type_count {
                return Err(ZydraError::Format(format!(
                    "class_def[{i}].superclass_idx {superclass_raw} out of bounds"
                )));
            }
            Some(superclass_raw)
        };
        let source_file_idx = if source_file_raw == NO_INDEX {
            None
        } else {
            if (source_file_raw as usize) >= string_count {
                return Err(ZydraError::Format(format!(
                    "class_def[{i}].source_file_idx {source_file_raw} out of bounds"
                )));
            }
            Some(source_file_raw)
        };

        let interfaces = parse_type_list(bytes, interfaces_off, type_count)?;
        let class_data = if class_data_off != 0 {
            Some(parse_class_data(
                bytes,
                class_data_off as usize,
                field_count,
                method_count,
                type_count,
            )?)
        } else {
            None
        };

        out.push(ClassDef {
            class_idx,
            access_flags: AccessFlags::from_bits_truncate(access_flags_raw),
            superclass_idx,
            interfaces_off,
            interfaces,
            source_file_idx,
            annotations_off,
            class_data_off,
            static_values_off,
            class_data,
        });
    }

    Ok(out)
}

fn parse_class_data(
    bytes: &[u8],
    offset: usize,
    field_count: usize,
    method_count: usize,
    type_count: usize,
) -> ZydraResult<ClassData> {
    if offset >= bytes.len() {
        return Err(ZydraError::Format(format!(
            "class_data_off 0x{offset:x} out of bounds"
        )));
    }
    let mut cursor = offset;
    let static_fields_size = read_uleb128(bytes, &mut cursor)? as usize;
    let instance_fields_size = read_uleb128(bytes, &mut cursor)? as usize;
    let direct_methods_size = read_uleb128(bytes, &mut cursor)? as usize;
    let virtual_methods_size = read_uleb128(bytes, &mut cursor)? as usize;

    let static_fields =
        parse_encoded_fields(bytes, &mut cursor, static_fields_size, field_count)?;
    let instance_fields =
        parse_encoded_fields(bytes, &mut cursor, instance_fields_size, field_count)?;
    let direct_methods = parse_encoded_methods(
        bytes,
        &mut cursor,
        direct_methods_size,
        method_count,
        type_count,
    )?;
    let virtual_methods = parse_encoded_methods(
        bytes,
        &mut cursor,
        virtual_methods_size,
        method_count,
        type_count,
    )?;

    Ok(ClassData {
        static_fields,
        instance_fields,
        direct_methods,
        virtual_methods,
    })
}

fn parse_encoded_fields(
    bytes: &[u8],
    cursor: &mut usize,
    count: usize,
    field_count: usize,
) -> ZydraResult<Vec<EncodedField>> {
    let mut out = Vec::with_capacity(count);
    let mut current_idx: u32 = 0;

    for i in 0..count {
        let diff = read_uleb128(bytes, cursor)?;
        let access_flags_raw = read_uleb128(bytes, cursor)?;
        current_idx = if i == 0 {
            diff
        } else {
            current_idx
                .checked_add(diff)
                .ok_or_else(|| ZydraError::Format("encoded_field index overflow".to_string()))?
        };
        if (current_idx as usize) >= field_count {
            return Err(ZydraError::Format(format!(
                "encoded_field index {current_idx} out of bounds (fields={field_count})"
            )));
        }
        out.push(EncodedField {
            field_idx: current_idx,
            access_flags: AccessFlags::from_bits_truncate(access_flags_raw),
        });
    }

    Ok(out)
}

fn parse_encoded_methods(
    bytes: &[u8],
    cursor: &mut usize,
    count: usize,
    method_count: usize,
    type_count: usize,
) -> ZydraResult<Vec<EncodedMethod>> {
    let mut out = Vec::with_capacity(count);
    let mut current_idx: u32 = 0;

    for i in 0..count {
        let diff = read_uleb128(bytes, cursor)?;
        let access_flags_raw = read_uleb128(bytes, cursor)?;
        let code_off = read_uleb128(bytes, cursor)?;
        current_idx = if i == 0 {
            diff
        } else {
            current_idx
                .checked_add(diff)
                .ok_or_else(|| ZydraError::Format("encoded_method index overflow".to_string()))?
        };
        if (current_idx as usize) >= method_count {
            return Err(ZydraError::Format(format!(
                "encoded_method index {current_idx} out of bounds (methods={method_count})"
            )));
        }
        let code = if code_off != 0 {
            Some(parse_code_item(bytes, code_off as usize, type_count)?)
        } else {
            None
        };
        out.push(EncodedMethod {
            method_idx: current_idx,
            access_flags: AccessFlags::from_bits_truncate(access_flags_raw),
            code_off,
            code,
        });
    }

    Ok(out)
}

fn parse_code_item(bytes: &[u8], offset: usize, type_count: usize) -> ZydraResult<CodeItem> {
    if offset.checked_add(16).is_none_or(|end| end > bytes.len()) {
        return Err(ZydraError::Format(format!(
            "code_item at 0x{offset:x} is truncated"
        )));
    }
    let registers_size = read_u16_le(bytes, offset)?;
    let ins_size = read_u16_le(bytes, offset + 2)?;
    let outs_size = read_u16_le(bytes, offset + 4)?;
    let tries_size = read_u16_le(bytes, offset + 6)?;
    let debug_info_off = read_u32_le(bytes, offset + 8)?;
    let insns_size = read_u32_le(bytes, offset + 12)? as usize;

    let insns_start = offset + 16;
    let insns_byte_len = insns_size
        .checked_mul(2)
        .ok_or_else(|| ZydraError::Format("code_item insns_size overflow".to_string()))?;
    let insns_end = insns_start
        .checked_add(insns_byte_len)
        .ok_or_else(|| ZydraError::Format("code_item insns_end overflow".to_string()))?;
    if insns_end > bytes.len() {
        return Err(ZydraError::Format(format!(
            "code_item insns at 0x{offset:x} (len {insns_size}) exceed DEX bounds"
        )));
    }

    let mut insns = Vec::with_capacity(insns_size);
    for i in 0..insns_size {
        insns.push(read_u16_le(bytes, insns_start + i * 2)?);
    }

    let mut tries = Vec::new();
    let mut catch_handlers = Vec::new();

    if tries_size > 0 {
        let mut cursor = insns_end;
        if (insns_size % 2) == 1 {
            cursor = cursor
                .checked_add(2)
                .ok_or_else(|| ZydraError::Format("code_item padding overflow".to_string()))?;
        }
        let tries_bytes = usize::from(tries_size) * 8;
        if cursor
            .checked_add(tries_bytes)
            .is_none_or(|end| end > bytes.len())
        {
            return Err(ZydraError::Format(format!(
                "code_item tries table at 0x{offset:x} exceeds DEX bounds"
            )));
        }

        for i in 0..usize::from(tries_size) {
            let base = cursor + i * 8;
            let start_addr = read_u32_le(bytes, base)?;
            let insn_count = read_u16_le(bytes, base + 4)?;
            let handler_off = read_u16_le(bytes, base + 6)?;
            tries.push(TryItem {
                start_addr,
                insn_count,
                handler_off,
                handler_idx: None,
            });
        }
        cursor += tries_bytes;

        let handlers_base = cursor;
        let handler_list_size = read_uleb128(bytes, &mut cursor)? as usize;
        for _ in 0..handler_list_size {
            let rel_off = u16::try_from(cursor - handlers_base).map_err(|_| {
                ZydraError::Format("encoded_catch_handler offset exceeds u16".to_string())
            })?;
            let size = read_sleb128(bytes, &mut cursor)?;
            let pair_count = size.unsigned_abs() as usize;
            let mut pairs = Vec::with_capacity(pair_count);
            for _ in 0..pair_count {
                let type_idx = read_uleb128(bytes, &mut cursor)?;
                let addr = read_uleb128(bytes, &mut cursor)?;
                if (type_idx as usize) >= type_count {
                    return Err(ZydraError::Format(format!(
                        "catch handler type_idx {type_idx} out of bounds"
                    )));
                }
                pairs.push(CatchTypeAddr { type_idx, addr });
            }
            let catch_all_addr = if size <= 0 {
                Some(read_uleb128(bytes, &mut cursor)?)
            } else {
                None
            };
            catch_handlers.push(EncodedCatchHandler {
                byte_offset: rel_off,
                handlers: pairs,
                catch_all_addr,
            });
        }

        for try_item in &mut tries {
            try_item.handler_idx = catch_handlers
                .iter()
                .position(|h| h.byte_offset == try_item.handler_off);
        }
    }

    Ok(CodeItem {
        registers_size,
        ins_size,
        outs_size,
        tries_size,
        debug_info_off,
        insns,
        tries,
        catch_handlers,
    })
}

fn parse_map_list(bytes: &[u8], map_off: u32) -> ZydraResult<Vec<MapItem>> {
    if map_off == 0 {
        return Ok(Vec::new());
    }
    let off = map_off as usize;
    let size = read_u32_le(bytes, off)? as usize;
    let start = off + 4;
    let byte_len = size
        .checked_mul(12)
        .ok_or_else(|| ZydraError::Format("map_list size overflow".to_string()))?;
    if start
        .checked_add(byte_len)
        .is_none_or(|end| end > bytes.len())
    {
        return Err(ZydraError::Format(format!(
            "map_list at 0x{map_off:x} (size {size}) exceeds DEX bounds"
        )));
    }

    let mut out = Vec::with_capacity(size);
    for i in 0..size {
        let base = start + i * 12;
        let item_type = read_u16_le(bytes, base)?;
        let item_size = read_u32_le(bytes, base + 4)?;
        let item_offset = read_u32_le(bytes, base + 8)?;
        out.push(MapItem {
            item_type,
            size: item_size,
            offset: item_offset,
        });
    }
    Ok(out)
}
