//! Low-level DEX binary encoding utilities: Adler-32, SHA-1, LEB128, MUTF-8, and LE readers.

use zydra_types::{ZydraError, ZydraResult};

/// Compute the Adler-32 checksum used in DEX file headers (bytes `12..`).
pub fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;

    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= MOD_ADLER;
        b %= MOD_ADLER;
    }

    (b << 16) | a
}

/// Pure-Rust SHA-1 digest used for DEX file header signatures (bytes `32..`).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// Read an unsigned LEB128 (up to 5 bytes -> `u32`).
pub fn read_uleb128(data: &[u8], offset: &mut usize) -> ZydraResult<u32> {
    let mut result: u32 = 0;
    let mut shift: u32 = 0;

    for i in 0..5 {
        let byte = *data
            .get(*offset)
            .ok_or_else(|| ZydraError::Format(format!("truncated ULEB128 at offset {}", *offset)))?;
        *offset += 1;

        if i == 4 && (byte & 0xF0) != 0 {
            return Err(ZydraError::Format(format!(
                "ULEB128 overflow at offset {}",
                *offset - 1
            )));
        }

        result |= u32::from(byte & 0x7F) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }

    Err(ZydraError::Format(format!(
        "unterminated ULEB128 at offset {}",
        *offset
    )))
}

/// Read a DEX `uleb128p1` (ULEB128 minus 1, where `0` encodes `-1` / `NO_INDEX`).
pub fn read_uleb128p1(data: &[u8], offset: &mut usize) -> ZydraResult<i32> {
    let raw = read_uleb128(data, offset)?;
    Ok((raw as i64 - 1) as i32)
}

/// Read a signed LEB128 (up to 5 bytes -> `i32`).
pub fn read_sleb128(data: &[u8], offset: &mut usize) -> ZydraResult<i32> {
    let mut result: u32 = 0;
    let mut shift: u32 = 0;

    for i in 0..5 {
        let byte = *data
            .get(*offset)
            .ok_or_else(|| ZydraError::Format(format!("truncated SLEB128 at offset {}", *offset)))?;
        *offset += 1;

        if i == 4 {
            if (byte & 0x80) != 0 {
                return Err(ZydraError::Format(format!(
                    "SLEB128 overflow at offset {}",
                    *offset - 1
                )));
            }
            let sign_bits = byte & 0x78;
            if sign_bits != 0x00 && sign_bits != 0x78 {
                return Err(ZydraError::Format(format!(
                    "invalid SLEB128 5th byte 0x{byte:02x} at offset {}",
                    *offset - 1
                )));
            }
        }

        result |= u32::from(byte & 0x7F) << shift;
        shift += 7;

        if (byte & 0x80) == 0 {
            if shift < 32 && (byte & 0x40) != 0 {
                result |= !0u32 << shift;
            }
            return Ok(result as i32);
        }
    }

    Err(ZydraError::Format(format!(
        "unterminated SLEB128 at offset {}",
        *offset
    )))
}

/// Encode a `u32` as ULEB128.
pub fn write_uleb128(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

/// Encode an `i32` as `uleb128p1`.
pub fn write_uleb128p1(value: i32, out: &mut Vec<u8>) {
    write_uleb128(value.wrapping_add(1) as u32, out);
}

/// Encode an `i32` as SLEB128.
pub fn write_sleb128(mut value: i32, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        let sign_bit = (byte & 0x40) != 0;
        let done = (value == 0 && !sign_bit) || (value == -1 && sign_bit);
        if done {
            out.push(byte);
            break;
        } else {
            out.push(byte | 0x80);
        }
    }
}

/// Decode a Modified UTF-8 (MUTF-8) byte slice (excluding the trailing `0x00` terminator).
pub fn decode_mutf8(bytes: &[u8]) -> ZydraResult<String> {
    let mut utf16 = Vec::with_capacity(bytes.len());
    let mut i = 0;

    while i < bytes.len() {
        let b0 = bytes[i];
        if b0 == 0 {
            return Err(ZydraError::Format(format!(
                "unexpected NUL byte inside MUTF-8 string at byte {i}"
            )));
        } else if (b0 & 0x80) == 0 {
            utf16.push(u16::from(b0));
            i += 1;
        } else if (b0 & 0xE0) == 0xC0 {
            let b1 = *bytes
                .get(i + 1)
                .ok_or_else(|| ZydraError::Format(format!("truncated 2-byte MUTF-8 at byte {i}")))?;
            if (b1 & 0xC0) != 0x80 {
                return Err(ZydraError::Format(format!(
                    "invalid 2-byte MUTF-8 continuation 0x{b1:02x} at byte {}",
                    i + 1
                )));
            }
            let unit = (u16::from(b0 & 0x1F) << 6) | u16::from(b1 & 0x3F);
            utf16.push(unit);
            i += 2;
        } else if (b0 & 0xF0) == 0xE0 {
            let b1 = *bytes
                .get(i + 1)
                .ok_or_else(|| ZydraError::Format(format!("truncated 3-byte MUTF-8 at byte {i}")))?;
            let b2 = *bytes
                .get(i + 2)
                .ok_or_else(|| ZydraError::Format(format!("truncated 3-byte MUTF-8 at byte {i}")))?;
            if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 {
                return Err(ZydraError::Format(format!(
                    "invalid 3-byte MUTF-8 continuation at byte {i}"
                )));
            }
            let unit = (u16::from(b0 & 0x0F) << 12)
                | (u16::from(b1 & 0x3F) << 6)
                | u16::from(b2 & 0x3F);
            utf16.push(unit);
            i += 3;
        } else {
            return Err(ZydraError::Format(format!(
                "invalid MUTF-8 leading byte 0x{b0:02x} at byte {i}"
            )));
        }
    }

    let decoded: String = char::decode_utf16(utf16)
        .map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    Ok(decoded)
}

/// Encode a Rust string into DEX Modified UTF-8 bytes (without trailing NUL terminator).
pub fn encode_mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for unit in s.encode_utf16() {
        match unit {
            0x0001..=0x007F => out.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                out.push(0xC0 | ((unit >> 6) as u8));
                out.push(0x80 | ((unit & 0x3F) as u8));
            }
            0x0800..=0xFFFF => {
                out.push(0xE0 | ((unit >> 12) as u8));
                out.push(0x80 | (((unit >> 6) & 0x3F) as u8));
                out.push(0x80 | ((unit & 0x3F) as u8));
            }
        }
    }
    out
}

#[inline]
pub(crate) fn read_u16_le(data: &[u8], offset: usize) -> ZydraResult<u16> {
    let slice = data
        .get(offset..offset + 2)
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u16 at 0x{offset:x}")))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
pub(crate) fn read_u32_le(data: &[u8], offset: usize) -> ZydraResult<u32> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| ZydraError::Format(format!("unexpected EOF reading u32 at 0x{offset:x}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}
