//! Internal deterministic hashing and RFC 4648 base64url helpers for GMS mock tokens.

use zydra_types::{ZydraError, ZydraResult};

const B64URL_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Produce `len` deterministic pseudo-random bytes from an ordered slice of input parts.
pub(crate) fn derive_deterministic_bytes(parts: &[&[u8]], len: usize) -> Vec<u8> {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x517c_c1b7_2722_0a95;
    for part in parts {
        for &b in *part {
            h1 ^= u64::from(b);
            h1 = h1.wrapping_mul(0x0000_0100_0000_01b3);
            h2 = h2.rotate_left(7) ^ u64::from(b).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        // Domain separator between parts so ("ab", "c") != ("a", "bc").
        h1 ^= 0xff;
        h1 = splitmix64(h1);
        h2 ^= 0xaa;
        h2 = splitmix64(h2);
    }

    let mut out = Vec::with_capacity(len);
    let mut state = h1 ^ h2.rotate_left(17);
    let mut counter: u64 = 0;
    while out.len() < len {
        state = splitmix64(state.wrapping_add(counter).wrapping_add(h2));
        counter = counter.wrapping_add(1);
        let chunk = state.to_be_bytes();
        let take = (len - out.len()).min(8);
        out.extend_from_slice(&chunk[..take]);
    }
    out
}

/// Encode bytes using unpadded URL-safe base64 (RFC 4648 §5).
pub(crate) fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4 + 2) / 3);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };

        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(B64URL_ALPHABET[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64URL_ALPHABET[((n >> 12) & 0x3f) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64URL_ALPHABET[((n >> 6) & 0x3f) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(B64URL_ALPHABET[(n & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

fn decode_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

/// Decode unpadded URL-safe base64 (RFC 4648 §5).
pub(crate) fn base64url_decode(input: &str) -> ZydraResult<Vec<u8>> {
    let trimmed = input.trim_end_matches('=');
    let bytes = trimmed.as_bytes();
    if bytes.len() % 4 == 1 {
        return Err(ZydraError::Format("invalid base64url length".into()));
    }
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let mut i = 0;
    while i < bytes.len() {
        let rem = bytes.len() - i;
        let v0 = decode_val(bytes[i])
            .ok_or_else(|| ZydraError::Format("invalid base64url byte".into()))?
            as u32;
        let v1 = decode_val(bytes[i + 1])
            .ok_or_else(|| ZydraError::Format("invalid base64url byte".into()))?
            as u32;
        let v2 = if rem > 2 {
            decode_val(bytes[i + 2])
                .ok_or_else(|| ZydraError::Format("invalid base64url byte".into()))?
                as u32
        } else {
            0
        };
        let v3 = if rem > 3 {
            decode_val(bytes[i + 3])
                .ok_or_else(|| ZydraError::Format("invalid base64url byte".into()))?
                as u32
        } else {
            0
        };

        let n = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((n >> 16) & 0xff) as u8);
        if rem > 2 {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if rem > 3 {
            out.push((n & 0xff) as u8);
        }
        i += 4;
    }
    Ok(out)
}
