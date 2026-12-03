//! Android binary resource chunk primitives (`ResChunk_header`, `ResStringPool`, `Res_value`).

use serde::{Deserialize, Serialize};
use zydra_types::{ZydraError, ZydraResult};

// Standard Android `ResourceTypes.h` chunk type constants.
pub const RES_NULL_TYPE: u16 = 0x0000;
pub const RES_STRING_POOL_TYPE: u16 = 0x0001;
pub const RES_TABLE_TYPE: u16 = 0x0002;
pub const RES_XML_TYPE: u16 = 0x0003;

pub const RES_XML_START_NAMESPACE_TYPE: u16 = 0x0100;
pub const RES_XML_END_NAMESPACE_TYPE: u16 = 0x0101;
pub const RES_XML_START_ELEMENT_TYPE: u16 = 0x0102;
pub const RES_XML_END_ELEMENT_TYPE: u16 = 0x0103;
pub const RES_XML_CDATA_TYPE: u16 = 0x0104;
pub const RES_XML_RESOURCE_MAP_TYPE: u16 = 0x0180;

pub const RES_TABLE_PACKAGE_TYPE: u16 = 0x0200;
pub const RES_TABLE_TYPE_TYPE: u16 = 0x0201;
pub const RES_TABLE_TYPE_SPEC_TYPE: u16 = 0x0202;
pub const RES_TABLE_LIBRARY_TYPE: u16 = 0x0203;
pub const RES_TABLE_OVERLAYABLE_TYPE: u16 = 0x0204;
pub const RES_TABLE_STAGED_ALIAS_TYPE: u16 = 0x0206;

// `ResStringPool_header` flags.
pub const STRING_POOL_SORTED_FLAG: u32 = 1 << 0;
pub const STRING_POOL_UTF8_FLAG: u32 = 1 << 8;

// `Res_value` data types.
pub const TYPE_NULL: u8 = 0x00;
pub const TYPE_REFERENCE: u8 = 0x01;
pub const TYPE_ATTRIBUTE: u8 = 0x02;
pub const TYPE_STRING: u8 = 0x03;
pub const TYPE_FLOAT: u8 = 0x04;
pub const TYPE_DIMENSION: u8 = 0x05;
pub const TYPE_FRACTION: u8 = 0x06;
pub const TYPE_DYNAMIC_REFERENCE: u8 = 0x07;
pub const TYPE_DYNAMIC_ATTRIBUTE: u8 = 0x08;
pub const TYPE_INT_DEC: u8 = 0x10;
pub const TYPE_INT_HEX: u8 = 0x11;
pub const TYPE_INT_BOOLEAN: u8 = 0x12;
pub const TYPE_INT_COLOR_ARGB8: u8 = 0x1c;
pub const TYPE_INT_COLOR_RGB8: u8 = 0x1d;
pub const TYPE_INT_COLOR_ARGB4: u8 = 0x1e;
pub const TYPE_INT_COLOR_RGB4: u8 = 0x1f;

// Android `TypedValue` complex dimension unit codes (bits 0..3).
pub const COMPLEX_UNIT_PX: u8 = 0;
pub const COMPLEX_UNIT_DIP: u8 = 1;
pub const COMPLEX_UNIT_SP: u8 = 2;
pub const COMPLEX_UNIT_PT: u8 = 3;
pub const COMPLEX_UNIT_IN: u8 = 4;
pub const COMPLEX_UNIT_MM: u8 = 5;

/// Common 8-byte `ResChunk_header` prefix for all AXML and ARSC chunks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkHeader {
    pub chunk_type: u16,
    pub header_size: u16,
    pub chunk_size: u32,
}

impl ChunkHeader {
    pub fn parse(data: &[u8], offset: usize) -> ZydraResult<Self> {
        let chunk_type = read_u16_le(data, offset)?;
        let header_size = read_u16_le(data, offset + 2)?;
        let chunk_size = read_u32_le(data, offset + 4)?;

        if header_size < 8 {
            return Err(ZydraError::Format(format!(
                "invalid ResChunk header_size {header_size} at offset 0x{offset:x}"
            )));
        }
        if (chunk_size as usize) < usize::from(header_size) {
            return Err(ZydraError::Format(format!(
                "invalid ResChunk chunk_size {chunk_size} < header_size {header_size} at offset 0x{offset:x}"
            )));
        }
        let end = offset
            .checked_add(chunk_size as usize)
            .ok_or_else(|| ZydraError::Format("ResChunk size overflow".to_string()))?;
        if end > data.len() {
            return Err(ZydraError::Format(format!(
                "ResChunk (type=0x{chunk_type:04x}, offset=0x{offset:x}, size={chunk_size}) exceeds buffer length {}",
                data.len()
            )));
        }

        Ok(Self {
            chunk_type,
            header_size,
            chunk_size,
        })
    }
}

/// Decoded typed value from `Res_value`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TypedValue {
    Null,
    Reference(u32),
    Attribute(u32),
    String(String),
    Float(f32),
    Dimension(u32),
    Fraction(u32),
    IntDec(i32),
    IntHex(u32),
    Boolean(bool),
    ColorArgb8(u32),
    ColorRgb8(u32),
    ColorArgb4(u32),
    ColorRgb4(u32),
    Raw { data_type: u8, data: u32 },
}

impl TypedValue {
    /// Decode an 8-byte `Res_value` (`size: u16, res0: u8, data_type: u8, data: u32`).
    pub fn parse(data: &[u8], offset: usize, strings: &StringPool) -> ZydraResult<Self> {
        let _size = read_u16_le(data, offset)?;
        let data_type = read_u8(data, offset + 3)?;
        let raw_data = read_u32_le(data, offset + 4)?;
        Ok(Self::from_raw(data_type, raw_data, strings))
    }

    pub fn from_raw(data_type: u8, data: u32, strings: &StringPool) -> Self {
        match data_type {
            TYPE_NULL => Self::Null,
            TYPE_REFERENCE | TYPE_DYNAMIC_REFERENCE => Self::Reference(data),
            TYPE_ATTRIBUTE | TYPE_DYNAMIC_ATTRIBUTE => Self::Attribute(data),
            TYPE_STRING => {
                let s = strings.get(data as usize).unwrap_or_default().to_string();
                Self::String(s)
            }
            TYPE_FLOAT => Self::Float(f32::from_bits(data)),
            TYPE_DIMENSION => Self::Dimension(data),
            TYPE_FRACTION => Self::Fraction(data),
            TYPE_INT_DEC => Self::IntDec(data as i32),
            TYPE_INT_HEX => Self::IntHex(data),
            TYPE_INT_BOOLEAN => Self::Boolean(data != 0),
            TYPE_INT_COLOR_ARGB8 => Self::ColorArgb8(data),
            TYPE_INT_COLOR_RGB8 => Self::ColorRgb8(data),
            TYPE_INT_COLOR_ARGB4 => Self::ColorArgb4(data),
            TYPE_INT_COLOR_RGB4 => Self::ColorRgb4(data),
            other => Self::Raw {
                data_type: other,
                data,
            },
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::IntDec(v) => Some(i64::from(v)),
            Self::IntHex(v) => Some(i64::from(v)),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Boolean(b) => Some(b),
            Self::IntDec(v) => Some(v != 0),
            _ => None,
        }
    }

    pub fn as_reference(&self) -> Option<u32> {
        match *self {
            Self::Reference(id) => Some(id),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(v) => Some(v),
            Self::IntDec(v) => Some(v as f32),
            Self::String(ref s) => s.trim().parse::<f32>().ok(),
            _ => None,
        }
    }

    /// Decode an Android color value into 32-bit `0xAARRGGBB`.
    pub fn as_color_argb(&self) -> Option<u32> {
        match self {
            Self::ColorArgb8(c) => Some(*c),
            Self::ColorRgb8(c) => Some(0xFF00_0000 | (*c & 0x00FF_FFFF)),
            Self::ColorArgb4(c) => Some(expand_argb4(*c)),
            Self::ColorRgb4(c) => Some(0xFF00_0000 | (expand_argb4(*c) & 0x00FF_FFFF)),
            Self::String(s) => parse_hex_color(s),
            _ => None,
        }
    }

    /// Decode an Android complex `TYPE_DIMENSION` (or string like `"16dp"` / `"14sp"`) into pixels.
    pub fn decode_dimension_px(&self, density_dpi: u32) -> Option<f32> {
        let dpi = (density_dpi.max(120)) as f32;
        match self {
            Self::Dimension(raw) => Some(decode_complex_dimension_px(*raw, dpi)),
            Self::IntDec(px) => Some(*px as f32),
            Self::Float(px) => Some(*px),
            Self::String(s) => parse_string_dimension_px(s, dpi),
            _ => None,
        }
    }

    /// Encode a float + unit (`COMPLEX_UNIT_PX` / `COMPLEX_UNIT_DIP` / `COMPLEX_UNIT_SP`)
    /// into Android's packed 32-bit `TYPE_DIMENSION` complex format.
    pub fn encode_dimension(value: f32, unit: u8) -> u32 {
        let scaled_int = value.round() as i32;
        if (value - scaled_int as f32).abs() < 0.01 && (-0x40_0000..=0x3F_FFFF).contains(&scaled_int) {
            (((scaled_int as u32) << 8) & 0xFFFF_FF00) | u32::from(unit & 0x0F)
        } else {
            // 16p7 fixed-point radix (radix = 1 -> scale 2^-7)
            let mantissa = (value * 128.0).round() as i32;
            (((mantissa as u32) << 8) & 0xFFFF_FF00) | (1u32 << 4) | u32::from(unit & 0x0F)
        }
    }
}

fn expand_argb4(c: u32) -> u32 {
    let a = ((c >> 12) & 0xF) * 0x11;
    let r = ((c >> 8) & 0xF) * 0x11;
    let g = ((c >> 4) & 0xF) * 0x11;
    let b = (c & 0xF) * 0x11;
    (a << 24) | (r << 16) | (g << 8) | b
}

/// Parse `#RGB`, `#ARGB`, `#RRGGBB`, or `#AARRGGBB` hex color strings into `0xAARRGGBB`.
pub fn parse_hex_color(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix('#')?;
    match hex.len() {
        3 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(0xFF00_0000 | (expand_argb4(v) & 0x00FF_FFFF))
        }
        4 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(expand_argb4(v))
        }
        6 => {
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(0xFF00_0000 | v)
        }
        8 => u32::from_str_radix(hex, 16).ok(),
        _ => None,
    }
}

fn decode_complex_dimension_px(raw: u32, dpi: f32) -> f32 {
    let mantissa = ((raw as i32) >> 8) as f32;
    let radix = (raw >> 4) & 0x03;
    let scale = match radix {
        0 => 1.0f32,
        1 => 1.0f32 / 128.0,
        2 => 1.0f32 / 32_768.0,
        _ => 1.0f32 / 8_388_608.0,
    };
    let val = mantissa * scale;
    let unit = (raw & 0x0F) as u8;
    match unit {
        COMPLEX_UNIT_PX => val,
        COMPLEX_UNIT_DIP | COMPLEX_UNIT_SP => val * (dpi / 160.0),
        COMPLEX_UNIT_PT => val * (dpi / 72.0),
        COMPLEX_UNIT_IN => val * dpi,
        COMPLEX_UNIT_MM => val * (dpi / 25.4),
        _ => val,
    }
}

fn parse_string_dimension_px(raw: &str, dpi: f32) -> Option<f32> {
    let s = raw.trim();
    if let Some(v) = s.strip_suffix("dip").or_else(|| s.strip_suffix("dp")) {
        return v.trim().parse::<f32>().ok().map(|n| n * (dpi / 160.0));
    }
    if let Some(v) = s.strip_suffix("sp") {
        return v.trim().parse::<f32>().ok().map(|n| n * (dpi / 160.0));
    }
    if let Some(v) = s.strip_suffix("px") {
        return v.trim().parse::<f32>().ok();
    }
    if let Some(v) = s.strip_suffix("pt") {
        return v.trim().parse::<f32>().ok().map(|n| n * (dpi / 72.0));
    }
    s.parse::<f32>().ok()
}

/// Parsed Android `RES_STRING_POOL_TYPE` supporting both UTF-8 and UTF-16 pools.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StringPool {
    pub strings: Vec<String>,
    pub is_utf8: bool,
}

impl StringPool {
    pub fn parse(chunk: &[u8]) -> ZydraResult<Self> {
        let header = ChunkHeader::parse(chunk, 0)?;
        if header.chunk_type != RES_STRING_POOL_TYPE {
            return Err(ZydraError::Format(format!(
                "expected RES_STRING_POOL_TYPE (0x0001), got 0x{:04x}",
                header.chunk_type
            )));
        }
        if header.header_size < 28 {
            return Err(ZydraError::Format(format!(
                "string pool header_size {} < 28",
                header.header_size
            )));
        }

        let string_count = read_u32_le(chunk, 8)? as usize;
        let _style_count = read_u32_le(chunk, 12)?;
        let flags = read_u32_le(chunk, 16)?;
        let strings_start = read_u32_le(chunk, 20)? as usize;
        let _styles_start = read_u32_le(chunk, 24)?;
        let is_utf8 = (flags & STRING_POOL_UTF8_FLAG) != 0;

        let offsets_start = usize::from(header.header_size);
        let offsets_bytes = string_count
            .checked_mul(4)
            .ok_or_else(|| ZydraError::Format("string pool count overflow".to_string()))?;
        let offsets_end = offsets_start
            .checked_add(offsets_bytes)
            .ok_or_else(|| ZydraError::Format("string pool offsets overflow".to_string()))?;
        if offsets_end > chunk.len() {
            return Err(ZydraError::Format(
                "string pool offset table exceeds chunk bounds".to_string(),
            ));
        }

        if string_count > 0 && strings_start > chunk.len() {
            return Err(ZydraError::Format(format!(
                "string pool strings_start 0x{strings_start:x} exceeds chunk length {}",
                chunk.len()
            )));
        }

        let mut strings = Vec::with_capacity(string_count);
        for i in 0..string_count {
            let rel_off = read_u32_le(chunk, offsets_start + i * 4)? as usize;
            let pos = strings_start
                .checked_add(rel_off)
                .ok_or_else(|| ZydraError::Format("string pool entry offset overflow".into()))?;
            if pos >= chunk.len() {
                return Err(ZydraError::Format(format!(
                    "string pool entry {i} offset 0x{pos:x} out of bounds"
                )));
            }
            let s = if is_utf8 {
                decode_pool_utf8(chunk, pos)?
            } else {
                decode_pool_utf16(chunk, pos)?
            };
            strings.push(s);
        }

        Ok(Self { strings, is_utf8 })
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        self.strings.get(index).map(String::as_str)
    }

    pub fn get_signed(&self, index: i32) -> Option<&str> {
        if index < 0 {
            None
        } else {
            self.get(index as usize)
        }
    }

    /// Encode a list of strings as a valid Android `RES_STRING_POOL_TYPE` chunk (UTF-8 or UTF-16).
    pub fn encode(strings: &[String], utf8: bool) -> Vec<u8> {
        let header_size: u16 = 28;
        let offsets_size = strings.len() * 4;
        let strings_start = usize::from(header_size) + offsets_size;

        let mut offsets = Vec::with_capacity(strings.len());
        let mut data = Vec::new();

        for s in strings {
            offsets.push(data.len() as u32);
            if utf8 {
                let utf16_len = s.encode_utf16().count();
                let utf8_bytes = s.as_bytes();
                write_utf8_len(utf16_len, &mut data);
                write_utf8_len(utf8_bytes.len(), &mut data);
                data.extend_from_slice(utf8_bytes);
                data.push(0);
            } else {
                let units: Vec<u16> = s.encode_utf16().collect();
                write_utf16_len(units.len(), &mut data);
                for u in units {
                    data.extend_from_slice(&u.to_le_bytes());
                }
                data.extend_from_slice(&0u16.to_le_bytes());
            }
        }

        // Pad chunk to 4-byte boundary.
        while ((strings_start + data.len()) & 3) != 0 {
            data.push(0);
        }

        let chunk_size = (strings_start + data.len()) as u32;
        let flags = if utf8 { STRING_POOL_UTF8_FLAG } else { 0 };

        let mut out = Vec::with_capacity(chunk_size as usize);
        out.extend_from_slice(&RES_STRING_POOL_TYPE.to_le_bytes());
        out.extend_from_slice(&header_size.to_le_bytes());
        out.extend_from_slice(&chunk_size.to_le_bytes());
        out.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // style_count
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&(if strings.is_empty() { 0u32 } else { strings_start as u32 }).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // styles_start
        for off in offsets {
            out.extend_from_slice(&off.to_le_bytes());
        }
        out.extend_from_slice(&data);
        out
    }
}

fn read_utf8_len(data: &[u8], cursor: &mut usize) -> ZydraResult<usize> {
    let b0 = read_u8(data, *cursor)?;
    *cursor += 1;
    if (b0 & 0x80) != 0 {
        let b1 = read_u8(data, *cursor)?;
        *cursor += 1;
        Ok((usize::from(b0 & 0x7F) << 8) | usize::from(b1))
    } else {
        Ok(usize::from(b0))
    }
}

fn write_utf8_len(len: usize, out: &mut Vec<u8>) {
    if len > 0x7F {
        out.push(0x80 | ((len >> 8) as u8 & 0x7F));
        out.push((len & 0xFF) as u8);
    } else {
        out.push(len as u8);
    }
}

fn decode_pool_utf8(data: &[u8], start: usize) -> ZydraResult<String> {
    let mut cursor = start;
    let _utf16_len = read_utf8_len(data, &mut cursor)?;
    let byte_len = read_utf8_len(data, &mut cursor)?;
    let end = cursor
        .checked_add(byte_len)
        .ok_or_else(|| ZydraError::Format("UTF-8 string pool length overflow".into()))?;
    let raw = data
        .get(cursor..end)
        .ok_or_else(|| ZydraError::Format("truncated UTF-8 string pool entry".into()))?;
    // Android UTF-8 pools may contain standard UTF-8 or MUTF-8 surrogate sequences.
    match std::str::from_utf8(raw) {
        Ok(s) => Ok(s.to_string()),
        Err(_) => Ok(String::from_utf8_lossy(raw).into_owned()),
    }
}

fn read_utf16_len(data: &[u8], cursor: &mut usize) -> ZydraResult<usize> {
    let w0 = read_u16_le(data, *cursor)?;
    *cursor += 2;
    if (w0 & 0x8000) != 0 {
        let w1 = read_u16_le(data, *cursor)?;
        *cursor += 2;
        Ok((usize::from(w0 & 0x7FFF) << 16) | usize::from(w1))
    } else {
        Ok(usize::from(w0))
    }
}

fn write_utf16_len(len: usize, out: &mut Vec<u8>) {
    if len > 0x7FFF {
        let hi = 0x8000u16 | ((len >> 16) as u16 & 0x7FFF);
        let lo = (len & 0xFFFF) as u16;
        out.extend_from_slice(&hi.to_le_bytes());
        out.extend_from_slice(&lo.to_le_bytes());
    } else {
        out.extend_from_slice(&(len as u16).to_le_bytes());
    }
}

fn decode_pool_utf16(data: &[u8], start: usize) -> ZydraResult<String> {
    let mut cursor = start;
    let char_len = read_utf16_len(data, &mut cursor)?;
    let byte_len = char_len
        .checked_mul(2)
        .ok_or_else(|| ZydraError::Format("UTF-16 string pool length overflow".into()))?;
    let end = cursor
        .checked_add(byte_len)
        .ok_or_else(|| ZydraError::Format("UTF-16 string pool end overflow".into()))?;
    if end > data.len() {
        return Err(ZydraError::Format(
            "truncated UTF-16 string pool entry".to_string(),
        ));
    }
    let mut units = Vec::with_capacity(char_len);
    for i in 0..char_len {
        units.push(read_u16_le(data, cursor + i * 2)?);
    }
    Ok(String::from_utf16_lossy(&units))
}

#[inline]
pub(crate) fn read_u8(data: &[u8], offset: usize) -> ZydraResult<u8> {
    data.get(offset)
        .copied()
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u8 at 0x{offset:x}")))
}

#[inline]
pub(crate) fn read_u16_le(data: &[u8], offset: usize) -> ZydraResult<u16> {
    let s = data
        .get(offset..offset + 2)
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u16 at 0x{offset:x}")))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
pub(crate) fn read_u32_le(data: &[u8], offset: usize) -> ZydraResult<u32> {
    let s = data
        .get(offset..offset + 4)
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u32 at 0x{offset:x}")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
pub(crate) fn read_i32_le(data: &[u8], offset: usize) -> ZydraResult<i32> {
    Ok(read_u32_le(data, offset)? as i32)
}
