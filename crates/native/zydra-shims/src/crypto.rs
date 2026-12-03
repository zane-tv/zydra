//! Pure-Rust cryptography shim for Android `MessageDigest`, `Mac`, `SecureRandom`, and Base64/Hex.

use sha2::{Digest, Sha256, Sha512};
use std::fs::File;
use std::io::Read;
use zydra_types::{ZydraError, ZydraResult};

const SHA256_BLOCK_SIZE: usize = 64;

const B64_STD_ALPHA: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_URL_ALPHA: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Stateless cryptographic primitives for Android's `java.security.*` / `javax.crypto.*` / `android.util.Base64`.
pub struct CryptoShim;

impl CryptoShim {
    /// Compute SHA-256 digest of `data`.
    pub fn sha256(data: &[u8]) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hasher.finalize().into()
    }

    /// Compute lowercase hex-encoded SHA-256 digest of `data`.
    pub fn sha256_hex(data: &[u8]) -> String {
        hex::encode(Self::sha256(data))
    }

    /// Compute SHA-512 digest of `data`.
    pub fn sha512(data: &[u8]) -> [u8; 64] {
        let mut hasher = Sha512::new();
        hasher.update(data);
        hasher.finalize().into()
    }

    /// Compute lowercase hex-encoded SHA-512 digest of `data`.
    pub fn sha512_hex(data: &[u8]) -> String {
        hex::encode(Self::sha512(data))
    }

    /// Compute RFC 2104 HMAC-SHA256 over `data` using `key`.
    pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
        let mut mac = Mac::hmac_sha256(key);
        mac.update(data);
        mac.finalize()
    }

    /// Compute lowercase hex-encoded HMAC-SHA256.
    pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
        hex::encode(Self::hmac_sha256(key, data))
    }

    /// Constant-time HMAC-SHA256 verification.
    pub fn verify_hmac_sha256(key: &[u8], data: &[u8], expected: &[u8]) -> bool {
        if expected.len() != 32 {
            return false;
        }
        let actual = Self::hmac_sha256(key, data);
        let mut diff = 0u8;
        for (&a, &b) in actual.iter().zip(expected.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }

    /// Read `len` cryptographically secure random bytes from the host OS CSPRNG (`/dev/urandom`).
    pub fn secure_random_bytes(len: usize) -> ZydraResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let mut buf = vec![0u8; len];
        let mut file = File::open("/dev/urandom")?;
        file.read_exact(&mut buf)?;
        Ok(buf)
    }

    /// Encode bytes to lowercase hexadecimal.
    pub fn hex_encode(data: &[u8]) -> String {
        hex::encode(data)
    }

    /// Decode hexadecimal text into raw bytes.
    pub fn hex_decode(encoded: &str) -> ZydraResult<Vec<u8>> {
        hex::decode(encoded.trim())
            .map_err(|e| ZydraError::Format(format!("invalid hex string: {e}")))
    }

    /// Encode bytes using standard RFC 4648 Base64 with `=` padding.
    pub fn base64_encode(data: &[u8]) -> String {
        encode_base64_with_alphabet(data, B64_STD_ALPHA, true)
    }

    /// Decode standard RFC 4648 Base64 (ignoring ASCII whitespace).
    pub fn base64_decode(encoded: &str) -> ZydraResult<Vec<u8>> {
        decode_base64(encoded, false)
    }

    /// Encode bytes using URL-safe Base64 without padding.
    pub fn base64_url_encode(data: &[u8]) -> String {
        encode_base64_with_alphabet(data, B64_URL_ALPHA, false)
    }

    /// Decode URL-safe Base64 (with or without padding).
    pub fn base64_url_decode(encoded: &str) -> ZydraResult<Vec<u8>> {
        decode_base64(encoded, true)
    }
}

/// Stateful hash accumulator mirroring `java.security.MessageDigest`.
#[derive(Clone)]
pub enum MessageDigest {
    Sha256(Sha256),
    Sha512(Sha512),
}

impl MessageDigest {
    pub fn sha256() -> Self {
        Self::Sha256(Sha256::new())
    }

    pub fn sha512() -> Self {
        Self::Sha512(Sha512::new())
    }

    pub fn from_algorithm(algorithm: &str) -> ZydraResult<Self> {
        match algorithm.trim().to_ascii_uppercase().as_str() {
            "SHA-256" | "SHA256" => Ok(Self::sha256()),
            "SHA-512" | "SHA512" => Ok(Self::sha512()),
            other => Err(ZydraError::Usage(format!(
                "unsupported MessageDigest algorithm `{other}`"
            ))),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        match self {
            Self::Sha256(h) => h.update(data),
            Self::Sha512(h) => h.update(data),
        }
    }

    pub fn digest(self) -> Vec<u8> {
        match self {
            Self::Sha256(h) => h.finalize().to_vec(),
            Self::Sha512(h) => h.finalize().to_vec(),
        }
    }

    pub fn reset(&mut self) {
        match self {
            Self::Sha256(h) => *h = Sha256::new(),
            Self::Sha512(h) => *h = Sha512::new(),
        }
    }
}

/// Stateful RFC 2104 HMAC-SHA256 accumulator mirroring `javax.crypto.Mac`.
#[derive(Clone)]
pub struct Mac {
    inner: Sha256,
    outer_key_pad: [u8; SHA256_BLOCK_SIZE],
}

impl Mac {
    pub fn hmac_sha256(key: &[u8]) -> Self {
        let mut block_key = [0u8; SHA256_BLOCK_SIZE];
        if key.len() > SHA256_BLOCK_SIZE {
            let hashed = CryptoShim::sha256(key);
            block_key[..32].copy_from_slice(&hashed);
        } else {
            block_key[..key.len()].copy_from_slice(key);
        }

        let mut inner_key_pad = [0x36u8; SHA256_BLOCK_SIZE];
        let mut outer_key_pad = [0x5cu8; SHA256_BLOCK_SIZE];
        for i in 0..SHA256_BLOCK_SIZE {
            inner_key_pad[i] ^= block_key[i];
            outer_key_pad[i] ^= block_key[i];
        }

        let mut inner = Sha256::new();
        inner.update(inner_key_pad);

        Self {
            inner,
            outer_key_pad,
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    pub fn finalize(self) -> [u8; 32] {
        let inner_digest = self.inner.finalize();
        let mut outer = Sha256::new();
        outer.update(self.outer_key_pad);
        outer.update(inner_digest);
        outer.finalize().into()
    }
}

fn encode_base64_with_alphabet(data: &[u8], alphabet: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity((data.len().div_ceil(3)) * 4);
    let mut chunks = data.chunks_exact(3);
    for chunk in &mut chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(alphabet[((n >> 18) & 0x3f) as usize] as char);
        out.push(alphabet[((n >> 12) & 0x3f) as usize] as char);
        out.push(alphabet[((n >> 6) & 0x3f) as usize] as char);
        out.push(alphabet[(n & 0x3f) as usize] as char);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = (rem[0] as u32) << 16;
            out.push(alphabet[((n >> 18) & 0x3f) as usize] as char);
            out.push(alphabet[((n >> 12) & 0x3f) as usize] as char);
            if pad {
                out.push('=');
                out.push('=');
            }
        }
        2 => {
            let n = ((rem[0] as u32) << 16) | ((rem[1] as u32) << 8);
            out.push(alphabet[((n >> 18) & 0x3f) as usize] as char);
            out.push(alphabet[((n >> 12) & 0x3f) as usize] as char);
            out.push(alphabet[((n >> 6) & 0x3f) as usize] as char);
            if pad {
                out.push('=');
            }
        }
        _ => {}
    }
    out
}

fn decode_base64_val(b: u8, url_safe: bool) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' if !url_safe => Some(62),
        b'/' if !url_safe => Some(63),
        b'-' if url_safe => Some(62),
        b'_' if url_safe => Some(63),
        _ => None,
    }
}

fn decode_base64(input: &str, url_safe: bool) -> ZydraResult<Vec<u8>> {
    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3 + 2);
    let mut quad = [0u8; 4];
    let mut qlen = 0usize;
    let mut pad_count = 0usize;

    for (idx, &b) in cleaned.iter().enumerate() {
        if b == b'=' {
            pad_count += 1;
            continue;
        }
        if pad_count > 0 {
            return Err(ZydraError::Format(format!(
                "invalid Base64 data after padding at byte {idx}"
            )));
        }
        let val = decode_base64_val(b, url_safe).ok_or_else(|| {
            ZydraError::Format(format!("invalid Base64 character `{}` at byte {idx}", b as char))
        })?;
        quad[qlen] = val;
        qlen += 1;

        if qlen == 4 {
            let n = ((quad[0] as u32) << 18)
                | ((quad[1] as u32) << 12)
                | ((quad[2] as u32) << 6)
                | (quad[3] as u32);
            out.push(((n >> 16) & 0xff) as u8);
            out.push(((n >> 8) & 0xff) as u8);
            out.push((n & 0xff) as u8);
            qlen = 0;
        }
    }

    match qlen {
        0 => {}
        1 => {
            return Err(ZydraError::Format(
                "invalid Base64 length (trailing single sextet)".into(),
            ));
        }
        2 => {
            if pad_count != 0 && pad_count != 2 {
                return Err(ZydraError::Format("invalid Base64 padding length".into()));
            }
            let n = ((quad[0] as u32) << 18) | ((quad[1] as u32) << 12);
            out.push(((n >> 16) & 0xff) as u8);
        }
        3 => {
            if pad_count != 0 && pad_count != 1 {
                return Err(ZydraError::Format("invalid Base64 padding length".into()));
            }
            let n = ((quad[0] as u32) << 18) | ((quad[1] as u32) << 12) | ((quad[2] as u32) << 6);
            out.push(((n >> 16) & 0xff) as u8);
            out.push(((n >> 8) & 0xff) as u8);
        }
        _ => unreachable!(),
    }

    Ok(out)
}
