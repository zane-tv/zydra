//! Pure-Rust compression shim backed by `flate2` for Android `java.util.zip.*` and `libz.so`.

use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
use flate2::{Compression, Crc};
use std::io::{Read, Write};
use zydra_types::{ZydraError, ZydraResult};

/// Compression framing format matching `java.util.zip` (`Deflater`/`GZIPOutputStream`/raw).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionFormat {
    Zlib,
    Gzip,
    RawDeflate,
}

/// Stateless high-speed pure-Rust `zlib` / `gzip` / raw `deflate` shim.
pub struct ZlibShim;

impl ZlibShim {
    /// Compress `data` using the selected framing format and level (`0..=9`).
    pub fn compress(format: CompressionFormat, data: &[u8], level: u32) -> ZydraResult<Vec<u8>> {
        let comp = Compression::new(level.min(9));
        let map_err = |e: std::io::Error| {
            ZydraError::Format(format!("compression failed ({format:?}): {e}"))
        };

        match format {
            CompressionFormat::Zlib => {
                let mut enc = ZlibEncoder::new(Vec::new(), comp);
                enc.write_all(data).map_err(map_err)?;
                enc.finish().map_err(map_err)
            }
            CompressionFormat::Gzip => {
                let mut enc = GzEncoder::new(Vec::new(), comp);
                enc.write_all(data).map_err(map_err)?;
                enc.finish().map_err(map_err)
            }
            CompressionFormat::RawDeflate => {
                let mut enc = DeflateEncoder::new(Vec::new(), comp);
                enc.write_all(data).map_err(map_err)?;
                enc.finish().map_err(map_err)
            }
        }
    }

    /// Decompress `data` using the selected framing format.
    pub fn decompress(format: CompressionFormat, data: &[u8]) -> ZydraResult<Vec<u8>> {
        let mut out = Vec::new();
        let map_err = |e: std::io::Error| {
            ZydraError::Format(format!("decompression failed ({format:?}): {e}"))
        };

        match format {
            CompressionFormat::Zlib => {
                let mut dec = ZlibDecoder::new(data);
                dec.read_to_end(&mut out).map_err(map_err)?;
            }
            CompressionFormat::Gzip => {
                let mut dec = GzDecoder::new(data);
                dec.read_to_end(&mut out).map_err(map_err)?;
            }
            CompressionFormat::RawDeflate => {
                let mut dec = DeflateDecoder::new(data);
                dec.read_to_end(&mut out).map_err(map_err)?;
            }
        }
        Ok(out)
    }

    pub fn zlib_compress(data: &[u8]) -> ZydraResult<Vec<u8>> {
        Self::compress(CompressionFormat::Zlib, data, 6)
    }

    pub fn zlib_decompress(data: &[u8]) -> ZydraResult<Vec<u8>> {
        Self::decompress(CompressionFormat::Zlib, data)
    }

    pub fn gzip_compress(data: &[u8]) -> ZydraResult<Vec<u8>> {
        Self::compress(CompressionFormat::Gzip, data, 6)
    }

    pub fn gzip_decompress(data: &[u8]) -> ZydraResult<Vec<u8>> {
        Self::decompress(CompressionFormat::Gzip, data)
    }

    pub fn deflate_raw_compress(data: &[u8]) -> ZydraResult<Vec<u8>> {
        Self::compress(CompressionFormat::RawDeflate, data, 6)
    }

    pub fn deflate_raw_decompress(data: &[u8]) -> ZydraResult<Vec<u8>> {
        Self::decompress(CompressionFormat::RawDeflate, data)
    }

    /// Compute standard IEEE 802.3 CRC-32 checksum (`java.util.zip.CRC32`).
    pub fn crc32(data: &[u8]) -> u32 {
        let mut crc = Crc::new();
        crc.update(data);
        crc.sum()
    }

    /// Compute RFC 1950 Adler-32 checksum (`java.util.zip.Adler32`).
    pub fn adler32(data: &[u8]) -> u32 {
        const MOD_ADLER: u32 = 65_521;
        let mut s1: u32 = 1;
        let mut s2: u32 = 0;
        for &b in data {
            s1 = (s1 + u32::from(b)) % MOD_ADLER;
            s2 = (s2 + s1) % MOD_ADLER;
        }
        (s2 << 16) | s1
    }
}
