//! JDWP (Java Debug Wire Protocol) binary framing, constants, and big-endian codec.

use bytes::{BufMut, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zydra_abi::DexValue;
use zydra_types::{ZydraError, ZydraResult};

/// Exact 14-byte ASCII handshake exchanged at the start of every JDWP TCP connection.
pub const JDWP_HANDSHAKE: &[u8; 14] = b"JDWP-Handshake";
/// Fixed 11-byte JDWP packet header length (`length:u32 + id:u32 + flags:u8 + (cs:u8,cmd:u8 | err:u16)`).
pub const JDWP_HEADER_LEN: usize = 11;
/// Flag bit identifying a reply packet (`0x80`).
pub const JDWP_FLAG_REPLY: u8 = 0x80;
/// Maximum allowed incoming JDWP packet size (4 MiB) to guard against malformed lengths.
pub const MAX_JDWP_PACKET_LEN: usize = 4 * 1024 * 1024;

/// Uniform 8-byte JDWP ID sizes advertised via `VirtualMachine.IDSizes`.
pub const JDWP_ID_SIZE: i32 = 8;

/// JDWP Command Sets.
pub mod cmd_set {
    pub const VIRTUAL_MACHINE: u8 = 1;
    pub const THREAD_REFERENCE: u8 = 11;
    pub const EVENT_REQUEST: u8 = 15;
    pub const STACK_FRAME: u8 = 16;
}

/// `VirtualMachine` (1) command numbers.
pub mod vm_cmd {
    pub const VERSION: u8 = 1;
    pub const CLASSES_BY_SIGNATURE: u8 = 2;
    pub const ALL_CLASSES: u8 = 3;
    pub const ALL_THREADS: u8 = 4;
    pub const ID_SIZES: u8 = 7;
    pub const SUSPEND: u8 = 8;
    pub const RESUME: u8 = 9;
    pub const CAPABILITIES_NEW: u8 = 17;
}

/// `ThreadReference` (11) command numbers.
pub mod thread_cmd {
    pub const NAME: u8 = 1;
    pub const STATUS: u8 = 4;
    pub const FRAMES: u8 = 6;
}

/// `EventRequest` (15) command numbers.
pub mod event_req_cmd {
    pub const SET: u8 = 1;
    pub const CLEAR: u8 = 2;
    pub const CLEAR_ALL_BREAKPOINTS: u8 = 3;
}

/// `StackFrame` (16) command numbers.
pub mod stack_frame_cmd {
    pub const GET_VALUES: u8 = 1;
}

/// JDWP `EventKind` values.
pub mod event_kind {
    pub const SINGLE_STEP: u8 = 1;
    pub const BREAKPOINT: u8 = 2;
    pub const FRAME_POP: u8 = 3;
    pub const EXCEPTION: u8 = 4;
    pub const THREAD_START: u8 = 6;
    pub const THREAD_DEATH: u8 = 7;
    pub const CLASS_PREPARE: u8 = 8;
    pub const CLASS_UNLOAD: u8 = 9;
    pub const FIELD_ACCESS: u8 = 20;
    pub const FIELD_MODIFICATION: u8 = 21;
    pub const METHOD_ENTRY: u8 = 40;
    pub const METHOD_EXIT: u8 = 41;
    pub const VM_START: u8 = 90;
    pub const VM_DEATH: u8 = 99;
}

/// JDWP `Error` codes.
pub mod error_code {
    pub const NONE: u16 = 0;
    pub const INVALID_THREAD: u16 = 10;
    pub const INVALID_OBJECT: u16 = 20;
    pub const INVALID_CLASS: u16 = 21;
    pub const INVALID_FRAMEID: u16 = 30;
    pub const INVALID_SLOT: u16 = 35;
    pub const NOT_IMPLEMENTED: u16 = 99;
    pub const INVALID_EVENT_TYPE: u16 = 102;
    pub const NOT_FOUND: u16 = 101;
    pub const ILLEGAL_ARGUMENT: u16 = 103;
    pub const INTERNAL: u16 = 113;
}

/// JDWP `TypeTag` values.
pub mod type_tag {
    pub const CLASS: u8 = 1;
    pub const INTERFACE: u8 = 2;
    pub const ARRAY: u8 = 3;
}

/// JDWP `ClassStatus` bitmask (`VERIFIED | PREPARED | INITIALIZED`).
pub const CLASS_STATUS_READY: i32 = 0x01 | 0x02 | 0x04;

/// Decoded JDWP command packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JdwpCommandPacket {
    pub id: u32,
    pub flags: u8,
    pub command_set: u8,
    pub command: u8,
    pub data: Vec<u8>,
}

/// Encodable JDWP reply packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JdwpReplyPacket {
    pub id: u32,
    pub error_code: u16,
    pub data: Vec<u8>,
}

impl JdwpReplyPacket {
    pub fn ok(id: u32, data: Vec<u8>) -> Self {
        Self {
            id,
            error_code: error_code::NONE,
            data,
        }
    }

    pub fn err(id: u32, code: u16) -> Self {
        Self {
            id,
            error_code: code,
            data: Vec::new(),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let total_len = (JDWP_HEADER_LEN + self.data.len()) as u32;
        let mut buf = BytesMut::with_capacity(total_len as usize);
        buf.put_u32(total_len);
        buf.put_u32(self.id);
        buf.put_u8(JDWP_FLAG_REPLY);
        buf.put_u16(self.error_code);
        buf.put_slice(&self.data);
        buf.to_vec()
    }
}

impl JdwpCommandPacket {
    pub fn encode(&self) -> Vec<u8> {
        let total_len = (JDWP_HEADER_LEN + self.data.len()) as u32;
        let mut buf = BytesMut::with_capacity(total_len as usize);
        buf.put_u32(total_len);
        buf.put_u32(self.id);
        buf.put_u8(self.flags);
        buf.put_u8(self.command_set);
        buf.put_u8(self.command);
        buf.put_slice(&self.data);
        buf.to_vec()
    }
}

/// Read a single 11-byte-framed JDWP command packet from an async stream.
/// Returns `Ok(None)` on clean EOF before the header begins.
pub async fn read_command_packet<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> ZydraResult<Option<JdwpCommandPacket>> {
    let mut header = [0u8; JDWP_HEADER_LEN];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(ZydraError::Io(e)),
    }

    let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if length < JDWP_HEADER_LEN || length > MAX_JDWP_PACKET_LEN {
        return Err(ZydraError::Protocol(format!(
            "invalid JDWP packet length {length}"
        )));
    }
    let id = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
    let flags = header[8];
    let command_set = header[9];
    let command = header[10];

    let payload_len = length - JDWP_HEADER_LEN;
    let mut data = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut data).await?;
    }

    Ok(Some(JdwpCommandPacket {
        id,
        flags,
        command_set,
        command,
        data,
    }))
}

/// Read a single 11-byte-framed JDWP reply packet from an async stream (used by clients/tests).
pub async fn read_reply_packet<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> ZydraResult<JdwpReplyPacket> {
    let mut header = [0u8; JDWP_HEADER_LEN];
    reader.read_exact(&mut header).await?;
    let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if length < JDWP_HEADER_LEN || length > MAX_JDWP_PACKET_LEN {
        return Err(ZydraError::Protocol(format!(
            "invalid JDWP reply length {length}"
        )));
    }
    let id = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
    let flags = header[8];
    if (flags & JDWP_FLAG_REPLY) == 0 {
        return Err(ZydraError::Protocol(format!(
            "expected JDWP reply packet (flags=0x80), got 0x{flags:02x}"
        )));
    }
    let error_code = u16::from_be_bytes([header[9], header[10]]);
    let payload_len = length - JDWP_HEADER_LEN;
    let mut data = vec![0u8; payload_len];
    if payload_len > 0 {
        reader.read_exact(&mut data).await?;
    }
    Ok(JdwpReplyPacket {
        id,
        error_code,
        data,
    })
}

/// Write a JDWP reply packet onto an async stream.
pub async fn write_reply_packet<W: AsyncWrite + Unpin>(
    writer: &mut W,
    reply: &JdwpReplyPacket,
) -> ZydraResult<()> {
    let bytes = reply.encode();
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

/// Big-endian binary reader for JDWP payloads.
pub struct JdwpReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> JdwpReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn read_u8(&mut self) -> ZydraResult<u8> {
        let b = *self
            .buf
            .get(self.pos)
            .ok_or_else(|| ZydraError::Protocol("JDWP payload truncated reading u8".into()))?;
        self.pos += 1;
        Ok(b)
    }

    pub fn read_i32(&mut self) -> ZydraResult<i32> {
        let s = self
            .buf
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| ZydraError::Protocol("JDWP payload truncated reading i32".into()))?;
        self.pos += 4;
        Ok(i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    }

    pub fn read_u32(&mut self) -> ZydraResult<u32> {
        Ok(self.read_i32()? as u32)
    }

    pub fn read_u64(&mut self) -> ZydraResult<u64> {
        let s = self
            .buf
            .get(self.pos..self.pos + 8)
            .ok_or_else(|| ZydraError::Protocol("JDWP payload truncated reading u64".into()))?;
        self.pos += 8;
        Ok(u64::from_be_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }

    pub fn read_string(&mut self) -> ZydraResult<String> {
        let len = self.read_u32()? as usize;
        let s = self
            .buf
            .get(self.pos..self.pos + len)
            .ok_or_else(|| ZydraError::Protocol("JDWP payload truncated reading string".into()))?;
        self.pos += len;
        String::from_utf8(s.to_vec())
            .map_err(|_| ZydraError::Protocol("non-UTF8 JDWP string".into()))
    }
}

/// Big-endian binary writer for JDWP payloads.
#[derive(Debug, Default)]
pub struct JdwpWriter {
    buf: BytesMut,
}

impl JdwpWriter {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::new(),
        }
    }

    pub fn write_u8(&mut self, v: u8) {
        self.buf.put_u8(v);
    }

    pub fn write_bool(&mut self, v: bool) {
        self.buf.put_u8(u8::from(v));
    }

    pub fn write_i16(&mut self, v: i16) {
        self.buf.put_i16(v);
    }

    pub fn write_u16(&mut self, v: u16) {
        self.buf.put_u16(v);
    }

    pub fn write_i32(&mut self, v: i32) {
        self.buf.put_i32(v);
    }

    pub fn write_u32(&mut self, v: u32) {
        self.buf.put_u32(v);
    }

    pub fn write_i64(&mut self, v: i64) {
        self.buf.put_i64(v);
    }

    pub fn write_u64(&mut self, v: u64) {
        self.buf.put_u64(v);
    }

    pub fn write_f32(&mut self, v: f32) {
        self.buf.put_f32(v);
    }

    pub fn write_f64(&mut self, v: f64) {
        self.buf.put_f64(v);
    }

    pub fn write_string(&mut self, s: &str) {
        self.buf.put_u32(s.len() as u32);
        self.buf.put_slice(s.as_bytes());
    }

    /// Encode a [`DexValue`] as a JDWP tagged-value (`tag: u8` + payload).
    pub fn write_tagged_value(&mut self, value: &DexValue) {
        match value {
            DexValue::Void => self.write_u8(b'V'),
            DexValue::Bool(b) => {
                self.write_u8(b'Z');
                self.write_bool(*b);
            }
            DexValue::Byte(v) => {
                self.write_u8(b'B');
                self.write_u8(*v as u8);
            }
            DexValue::Short(v) => {
                self.write_u8(b'S');
                self.write_i16(*v);
            }
            DexValue::Char(v) => {
                self.write_u8(b'C');
                self.write_u16(*v);
            }
            DexValue::Int(v) => {
                self.write_u8(b'I');
                self.write_i32(*v);
            }
            DexValue::Long(v) => {
                self.write_u8(b'J');
                self.write_i64(*v);
            }
            DexValue::Float(v) => {
                self.write_u8(b'F');
                self.write_f32(*v);
            }
            DexValue::Double(v) => {
                self.write_u8(b'D');
                self.write_f64(*v);
            }
            DexValue::ObjectRef(id) => {
                self.write_u8(b'L');
                self.write_u64(u64::from(*id));
            }
            DexValue::String(_) => {
                // Synthetic object ID 0 when raw Rust string has no heap slot.
                self.write_u8(b's');
                self.write_u64(0);
            }
            DexValue::Null => {
                self.write_u8(b'L');
                self.write_u64(0);
            }
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.buf.to_vec()
    }
}
