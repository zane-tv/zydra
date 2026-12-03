//! Clean-room Dalvik bytecode decoder and encoder (`&[u16]` <-> `Instruction`).

use serde::{Deserialize, Serialize};
use zydra_types::{ZydraError, ZydraResult};

/// A decoded Dalvik instruction along with its code-unit offset and length.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodedInstruction {
    /// Start offset in 16-bit code units within `CodeItem::insns`.
    pub offset: usize,
    /// Width of this instruction in 16-bit code units.
    pub width: usize,
    /// Decoded opcode and operands.
    pub instruction: Instruction,
}

/// Typed Dalvik bytecode instruction set covering core and extended DEX opcodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Instruction {
    // 0x00 — Nop & pseudo-instruction payloads
    Nop,
    PackedSwitchPayload {
        first_key: i32,
        targets: Vec<i32>,
    },
    SparseSwitchPayload {
        keys: Vec<i32>,
        targets: Vec<i32>,
    },
    FillArrayDataPayload {
        element_width: u16,
        data: Vec<u8>,
    },

    // 0x01..=0x0d — Moves
    Move { dst: u8, src: u8 },
    MoveFrom16 { dst: u8, src: u16 },
    Move16 { dst: u16, src: u16 },
    MoveWide { dst: u8, src: u8 },
    MoveWideFrom16 { dst: u8, src: u16 },
    MoveWide16 { dst: u16, src: u16 },
    MoveObject { dst: u8, src: u8 },
    MoveObjectFrom16 { dst: u8, src: u16 },
    MoveObject16 { dst: u16, src: u16 },
    MoveResult { dst: u8 },
    MoveResultWide { dst: u8 },
    MoveResultObject { dst: u8 },
    MoveException { dst: u8 },

    // 0x0e..=0x11 — Returns
    ReturnVoid,
    Return { reg: u8 },
    ReturnWide { reg: u8 },
    ReturnObject { reg: u8 },

    // 0x12..=0x1c — Constants
    Const4 { dst: u8, value: i8 },
    Const16 { dst: u8, value: i16 },
    Const { dst: u8, value: i32 },
    ConstHigh16 { dst: u8, value: i32 },
    ConstWide16 { dst: u8, value: i64 },
    ConstWide32 { dst: u8, value: i64 },
    ConstWide { dst: u8, value: i64 },
    ConstWideHigh16 { dst: u8, value: i64 },
    ConstString { dst: u8, string_idx: u32 },
    ConstStringJumbo { dst: u8, string_idx: u32 },
    ConstClass { dst: u8, type_idx: u16 },

    // 0x1d..=0x26 — Monitor, type checks, object/array allocation
    MonitorEnter { reg: u8 },
    MonitorExit { reg: u8 },
    CheckCast { reg: u8, type_idx: u16 },
    InstanceOf { dst: u8, obj: u8, type_idx: u16 },
    ArrayLength { dst: u8, array: u8 },
    NewInstance { dst: u8, type_idx: u16 },
    NewArray { dst: u8, size_reg: u8, type_idx: u16 },
    FilledNewArray { type_idx: u16, regs: Vec<u8> },
    FilledNewArrayRange { type_idx: u16, first_reg: u16, count: u8 },
    FillArrayData { array: u8, offset: i32 },

    // 0x27..=0x2c — Throw, goto, switches
    Throw { reg: u8 },
    Goto { offset: i32 },
    Goto16 { offset: i32 },
    Goto32 { offset: i32 },
    PackedSwitch { reg: u8, offset: i32 },
    SparseSwitch { reg: u8, offset: i32 },

    // 0x2d..=0x31 — Comparisons
    CmplFloat { dst: u8, lhs: u8, rhs: u8 },
    CmpgFloat { dst: u8, lhs: u8, rhs: u8 },
    CmplDouble { dst: u8, lhs: u8, rhs: u8 },
    CmpgDouble { dst: u8, lhs: u8, rhs: u8 },
    CmpLong { dst: u8, lhs: u8, rhs: u8 },

    // 0x32..=0x3d — Conditional branches
    IfEq { lhs: u8, rhs: u8, offset: i16 },
    IfNe { lhs: u8, rhs: u8, offset: i16 },
    IfLt { lhs: u8, rhs: u8, offset: i16 },
    IfGe { lhs: u8, rhs: u8, offset: i16 },
    IfGt { lhs: u8, rhs: u8, offset: i16 },
    IfLe { lhs: u8, rhs: u8, offset: i16 },
    IfEqz { reg: u8, offset: i16 },
    IfNez { reg: u8, offset: i16 },
    IfLtz { reg: u8, offset: i16 },
    IfGez { reg: u8, offset: i16 },
    IfGtz { reg: u8, offset: i16 },
    IfLez { reg: u8, offset: i16 },

    // 0x44..=0x51 — Array access
    Aget { dst: u8, array: u8, index: u8 },
    AgetWide { dst: u8, array: u8, index: u8 },
    AgetObject { dst: u8, array: u8, index: u8 },
    AgetBoolean { dst: u8, array: u8, index: u8 },
    AgetByte { dst: u8, array: u8, index: u8 },
    AgetChar { dst: u8, array: u8, index: u8 },
    AgetShort { dst: u8, array: u8, index: u8 },
    Aput { src: u8, array: u8, index: u8 },
    AputWide { src: u8, array: u8, index: u8 },
    AputObject { src: u8, array: u8, index: u8 },
    AputBoolean { src: u8, array: u8, index: u8 },
    AputByte { src: u8, array: u8, index: u8 },
    AputChar { src: u8, array: u8, index: u8 },
    AputShort { src: u8, array: u8, index: u8 },

    // 0x52..=0x5f — Instance field access
    Iget { dst: u8, obj: u8, field_idx: u16 },
    IgetWide { dst: u8, obj: u8, field_idx: u16 },
    IgetObject { dst: u8, obj: u8, field_idx: u16 },
    IgetBoolean { dst: u8, obj: u8, field_idx: u16 },
    IgetByte { dst: u8, obj: u8, field_idx: u16 },
    IgetChar { dst: u8, obj: u8, field_idx: u16 },
    IgetShort { dst: u8, obj: u8, field_idx: u16 },
    Iput { src: u8, obj: u8, field_idx: u16 },
    IputWide { src: u8, obj: u8, field_idx: u16 },
    IputObject { src: u8, obj: u8, field_idx: u16 },
    IputBoolean { src: u8, obj: u8, field_idx: u16 },
    IputByte { src: u8, obj: u8, field_idx: u16 },
    IputChar { src: u8, obj: u8, field_idx: u16 },
    IputShort { src: u8, obj: u8, field_idx: u16 },

    // 0x60..=0x6d — Static field access
    Sget { dst: u8, field_idx: u16 },
    SgetWide { dst: u8, field_idx: u16 },
    SgetObject { dst: u8, field_idx: u16 },
    SgetBoolean { dst: u8, field_idx: u16 },
    SgetByte { dst: u8, field_idx: u16 },
    SgetChar { dst: u8, field_idx: u16 },
    SgetShort { dst: u8, field_idx: u16 },
    Sput { src: u8, field_idx: u16 },
    SputWide { src: u8, field_idx: u16 },
    SputObject { src: u8, field_idx: u16 },
    SputBoolean { src: u8, field_idx: u16 },
    SputByte { src: u8, field_idx: u16 },
    SputChar { src: u8, field_idx: u16 },
    SputShort { src: u8, field_idx: u16 },

    // 0x6e..=0x78 — Method invocations
    InvokeVirtual { method_idx: u16, regs: Vec<u8> },
    InvokeSuper { method_idx: u16, regs: Vec<u8> },
    InvokeDirect { method_idx: u16, regs: Vec<u8> },
    InvokeStatic { method_idx: u16, regs: Vec<u8> },
    InvokeInterface { method_idx: u16, regs: Vec<u8> },
    InvokeVirtualRange { method_idx: u16, first_reg: u16, count: u8 },
    InvokeSuperRange { method_idx: u16, first_reg: u16, count: u8 },
    InvokeDirectRange { method_idx: u16, first_reg: u16, count: u8 },
    InvokeStaticRange { method_idx: u16, first_reg: u16, count: u8 },
    InvokeInterfaceRange { method_idx: u16, first_reg: u16, count: u8 },

    // 0x7b..=0x8f — Unary & numeric conversion ops
    NegInt { dst: u8, src: u8 },
    NotInt { dst: u8, src: u8 },
    NegLong { dst: u8, src: u8 },
    NotLong { dst: u8, src: u8 },
    NegFloat { dst: u8, src: u8 },
    NegDouble { dst: u8, src: u8 },
    IntToLong { dst: u8, src: u8 },
    IntToFloat { dst: u8, src: u8 },
    IntToDouble { dst: u8, src: u8 },
    LongToInt { dst: u8, src: u8 },
    LongToFloat { dst: u8, src: u8 },
    LongToDouble { dst: u8, src: u8 },
    FloatToInt { dst: u8, src: u8 },
    FloatToLong { dst: u8, src: u8 },
    FloatToDouble { dst: u8, src: u8 },
    DoubleToInt { dst: u8, src: u8 },
    DoubleToLong { dst: u8, src: u8 },
    DoubleToFloat { dst: u8, src: u8 },
    IntToByte { dst: u8, src: u8 },
    IntToChar { dst: u8, src: u8 },
    IntToShort { dst: u8, src: u8 },

    // 0x90..=0xaf — Binary ops (23x)
    AddInt { dst: u8, lhs: u8, rhs: u8 },
    SubInt { dst: u8, lhs: u8, rhs: u8 },
    MulInt { dst: u8, lhs: u8, rhs: u8 },
    DivInt { dst: u8, lhs: u8, rhs: u8 },
    RemInt { dst: u8, lhs: u8, rhs: u8 },
    AndInt { dst: u8, lhs: u8, rhs: u8 },
    OrInt { dst: u8, lhs: u8, rhs: u8 },
    XorInt { dst: u8, lhs: u8, rhs: u8 },
    ShlInt { dst: u8, lhs: u8, rhs: u8 },
    ShrInt { dst: u8, lhs: u8, rhs: u8 },
    UshrInt { dst: u8, lhs: u8, rhs: u8 },

    AddLong { dst: u8, lhs: u8, rhs: u8 },
    SubLong { dst: u8, lhs: u8, rhs: u8 },
    MulLong { dst: u8, lhs: u8, rhs: u8 },
    DivLong { dst: u8, lhs: u8, rhs: u8 },
    RemLong { dst: u8, lhs: u8, rhs: u8 },
    AndLong { dst: u8, lhs: u8, rhs: u8 },
    OrLong { dst: u8, lhs: u8, rhs: u8 },
    XorLong { dst: u8, lhs: u8, rhs: u8 },
    ShlLong { dst: u8, lhs: u8, rhs: u8 },
    ShrLong { dst: u8, lhs: u8, rhs: u8 },
    UshrLong { dst: u8, lhs: u8, rhs: u8 },

    AddFloat { dst: u8, lhs: u8, rhs: u8 },
    SubFloat { dst: u8, lhs: u8, rhs: u8 },
    MulFloat { dst: u8, lhs: u8, rhs: u8 },
    DivFloat { dst: u8, lhs: u8, rhs: u8 },
    RemFloat { dst: u8, lhs: u8, rhs: u8 },

    AddDouble { dst: u8, lhs: u8, rhs: u8 },
    SubDouble { dst: u8, lhs: u8, rhs: u8 },
    MulDouble { dst: u8, lhs: u8, rhs: u8 },
    DivDouble { dst: u8, lhs: u8, rhs: u8 },
    RemDouble { dst: u8, lhs: u8, rhs: u8 },

    // 0xb0..=0xcf — Binary 2addr ops (12x)
    AddInt2Addr { dst: u8, src: u8 },
    SubInt2Addr { dst: u8, src: u8 },
    MulInt2Addr { dst: u8, src: u8 },
    DivInt2Addr { dst: u8, src: u8 },
    RemInt2Addr { dst: u8, src: u8 },
    AndInt2Addr { dst: u8, src: u8 },
    OrInt2Addr { dst: u8, src: u8 },
    XorInt2Addr { dst: u8, src: u8 },
    ShlInt2Addr { dst: u8, src: u8 },
    ShrInt2Addr { dst: u8, src: u8 },
    UshrInt2Addr { dst: u8, src: u8 },

    AddLong2Addr { dst: u8, src: u8 },
    SubLong2Addr { dst: u8, src: u8 },
    MulLong2Addr { dst: u8, src: u8 },
    DivLong2Addr { dst: u8, src: u8 },
    RemLong2Addr { dst: u8, src: u8 },
    AndLong2Addr { dst: u8, src: u8 },
    OrLong2Addr { dst: u8, src: u8 },
    XorLong2Addr { dst: u8, src: u8 },
    ShlLong2Addr { dst: u8, src: u8 },
    ShrLong2Addr { dst: u8, src: u8 },
    UshrLong2Addr { dst: u8, src: u8 },

    AddFloat2Addr { dst: u8, src: u8 },
    SubFloat2Addr { dst: u8, src: u8 },
    MulFloat2Addr { dst: u8, src: u8 },
    DivFloat2Addr { dst: u8, src: u8 },
    RemFloat2Addr { dst: u8, src: u8 },

    AddDouble2Addr { dst: u8, src: u8 },
    SubDouble2Addr { dst: u8, src: u8 },
    MulDouble2Addr { dst: u8, src: u8 },
    DivDouble2Addr { dst: u8, src: u8 },
    RemDouble2Addr { dst: u8, src: u8 },

    // 0xd0..=0xd7 — Binary lit16 ops (22s)
    AddIntLit16 { dst: u8, src: u8, lit: i16 },
    RsubInt { dst: u8, src: u8, lit: i16 },
    MulIntLit16 { dst: u8, src: u8, lit: i16 },
    DivIntLit16 { dst: u8, src: u8, lit: i16 },
    RemIntLit16 { dst: u8, src: u8, lit: i16 },
    AndIntLit16 { dst: u8, src: u8, lit: i16 },
    OrIntLit16 { dst: u8, src: u8, lit: i16 },
    XorIntLit16 { dst: u8, src: u8, lit: i16 },

    // 0xd8..=0xe2 — Binary lit8 ops (22b)
    AddIntLit8 { dst: u8, src: u8, lit: i8 },
    RsubIntLit8 { dst: u8, src: u8, lit: i8 },
    MulIntLit8 { dst: u8, src: u8, lit: i8 },
    DivIntLit8 { dst: u8, src: u8, lit: i8 },
    RemIntLit8 { dst: u8, src: u8, lit: i8 },
    AndIntLit8 { dst: u8, src: u8, lit: i8 },
    OrIntLit8 { dst: u8, src: u8, lit: i8 },
    XorIntLit8 { dst: u8, src: u8, lit: i8 },
    ShlIntLit8 { dst: u8, src: u8, lit: i8 },
    ShrIntLit8 { dst: u8, src: u8, lit: i8 },
    UshrIntLit8 { dst: u8, src: u8, lit: i8 },
}

#[inline]
fn need(insns: &[u16], pc: usize, count: usize) -> ZydraResult<&[u16]> {
    insns.get(pc..pc + count).ok_or_else(|| {
        ZydraError::Format(format!(
            "truncated Dalvik instruction at pc {pc}: need {count} code units, only {} left",
            insns.len().saturating_sub(pc)
        ))
    })
}

#[inline]
fn u32_from_units(lo: u16, hi: u16) -> u32 {
    u32::from(lo) | (u32::from(hi) << 16)
}

#[inline]
fn i32_from_units(lo: u16, hi: u16) -> i32 {
    u32_from_units(lo, hi) as i32
}

#[inline]
fn i64_from_units(w0: u16, w1: u16, w2: u16, w3: u16) -> i64 {
    let lo = u64::from(u32_from_units(w0, w1));
    let hi = u64::from(u32_from_units(w2, w3));
    (lo | (hi << 32)) as i64
}

#[inline]
fn decode_12x(word0: u16) -> (u8, u8) {
    let a = ((word0 >> 8) & 0x0F) as u8;
    let b = ((word0 >> 12) & 0x0F) as u8;
    (a, b)
}

#[inline]
fn decode_23x(words: &[u16]) -> (u8, u8, u8) {
    let aa = (words[0] >> 8) as u8;
    let bb = (words[1] & 0xFF) as u8;
    let cc = (words[1] >> 8) as u8;
    (aa, bb, cc)
}

#[inline]
fn decode_22b(words: &[u16]) -> (u8, u8, i8) {
    let aa = (words[0] >> 8) as u8;
    let bb = (words[1] & 0xFF) as u8;
    let cc = (words[1] >> 8) as u8 as i8;
    (aa, bb, cc)
}

fn decode_35c(words: &[u16], pc: usize) -> ZydraResult<(u16, Vec<u8>)> {
    let count = ((words[0] >> 12) & 0x0F) as usize;
    if count > 5 {
        return Err(ZydraError::Format(format!(
            "invalid 35c register count {count} at pc {pc}"
        )));
    }
    let idx = words[1];
    let g = ((words[0] >> 8) & 0x0F) as u8;
    let c = (words[2] & 0x0F) as u8;
    let d = ((words[2] >> 4) & 0x0F) as u8;
    let e = ((words[2] >> 8) & 0x0F) as u8;
    let f = ((words[2] >> 12) & 0x0F) as u8;
    let all = [c, d, e, f, g];
    Ok((idx, all[..count].to_vec()))
}

#[inline]
fn decode_3rc(words: &[u16]) -> (u16, u16, u8) {
    let count = (words[0] >> 8) as u8;
    let idx = words[1];
    let first_reg = words[2];
    (idx, first_reg, count)
}

/// Decode a complete Dalvik `insns` slice into typed `DecodedInstruction` items.
pub fn decode_instructions(insns: &[u16]) -> ZydraResult<Vec<DecodedInstruction>> {
    let mut out = Vec::new();
    let mut pc = 0usize;

    while pc < insns.len() {
        let word0 = insns[pc];
        let opcode = (word0 & 0xFF) as u8;

        let (instruction, width) = match opcode {
            0x00 => match word0 {
                0x0000 => (Instruction::Nop, 1),
                0x0100 => {
                    let hdr = need(insns, pc, 4)?;
                    let size = usize::from(hdr[1]);
                    let first_key = i32_from_units(hdr[2], hdr[3]);
                    let width = 4 + size * 2;
                    let all = need(insns, pc, width)?;
                    let mut targets = Vec::with_capacity(size);
                    for i in 0..size {
                        targets.push(i32_from_units(all[4 + i * 2], all[5 + i * 2]));
                    }
                    (Instruction::PackedSwitchPayload { first_key, targets }, width)
                }
                0x0200 => {
                    let hdr = need(insns, pc, 2)?;
                    let size = usize::from(hdr[1]);
                    let width = 2 + size * 4;
                    let all = need(insns, pc, width)?;
                    let mut keys = Vec::with_capacity(size);
                    let mut targets = Vec::with_capacity(size);
                    for i in 0..size {
                        keys.push(i32_from_units(all[2 + i * 2], all[3 + i * 2]));
                    }
                    let targets_base = 2 + size * 2;
                    for i in 0..size {
                        targets.push(i32_from_units(
                            all[targets_base + i * 2],
                            all[targets_base + 1 + i * 2],
                        ));
                    }
                    (Instruction::SparseSwitchPayload { keys, targets }, width)
                }
                0x0300 => {
                    let hdr = need(insns, pc, 4)?;
                    let element_width = hdr[1];
                    let elem_count = u32_from_units(hdr[2], hdr[3]) as usize;
                    let byte_len = elem_count
                        .checked_mul(usize::from(element_width))
                        .ok_or_else(|| {
                            ZydraError::Format(format!(
                                "fill-array-data-payload byte length overflow at pc {pc}"
                            ))
                        })?;
                    let data_units = byte_len.div_ceil(2);
                    let width = 4 + data_units;
                    let all = need(insns, pc, width)?;
                    let mut data = Vec::with_capacity(byte_len);
                    for &u in &all[4..] {
                        data.extend_from_slice(&u.to_le_bytes());
                    }
                    data.truncate(byte_len);
                    (Instruction::FillArrayDataPayload { element_width, data }, width)
                }
                _ => {
                    return Err(ZydraError::Format(format!(
                        "invalid nop/pseudo-instruction word 0x{word0:04x} at pc {pc}"
                    )));
                }
            },

            // Moves
            0x01 => {
                let (dst, src) = decode_12x(word0);
                (Instruction::Move { dst, src }, 1)
            }
            0x02 => {
                let w = need(insns, pc, 2)?;
                (Instruction::MoveFrom16 { dst: (w[0] >> 8) as u8, src: w[1] }, 2)
            }
            0x03 => {
                let w = need(insns, pc, 3)?;
                (Instruction::Move16 { dst: w[1], src: w[2] }, 3)
            }
            0x04 => {
                let (dst, src) = decode_12x(word0);
                (Instruction::MoveWide { dst, src }, 1)
            }
            0x05 => {
                let w = need(insns, pc, 2)?;
                (Instruction::MoveWideFrom16 { dst: (w[0] >> 8) as u8, src: w[1] }, 2)
            }
            0x06 => {
                let w = need(insns, pc, 3)?;
                (Instruction::MoveWide16 { dst: w[1], src: w[2] }, 3)
            }
            0x07 => {
                let (dst, src) = decode_12x(word0);
                (Instruction::MoveObject { dst, src }, 1)
            }
            0x08 => {
                let w = need(insns, pc, 2)?;
                (Instruction::MoveObjectFrom16 { dst: (w[0] >> 8) as u8, src: w[1] }, 2)
            }
            0x09 => {
                let w = need(insns, pc, 3)?;
                (Instruction::MoveObject16 { dst: w[1], src: w[2] }, 3)
            }
            0x0a => (Instruction::MoveResult { dst: (word0 >> 8) as u8 }, 1),
            0x0b => (Instruction::MoveResultWide { dst: (word0 >> 8) as u8 }, 1),
            0x0c => (Instruction::MoveResultObject { dst: (word0 >> 8) as u8 }, 1),
            0x0d => (Instruction::MoveException { dst: (word0 >> 8) as u8 }, 1),

            // Returns
            0x0e => (Instruction::ReturnVoid, 1),
            0x0f => (Instruction::Return { reg: (word0 >> 8) as u8 }, 1),
            0x10 => (Instruction::ReturnWide { reg: (word0 >> 8) as u8 }, 1),
            0x11 => (Instruction::ReturnObject { reg: (word0 >> 8) as u8 }, 1),

            // Constants
            0x12 => {
                let dst = ((word0 >> 8) & 0x0F) as u8;
                let value = ((word0 as i16) >> 12) as i8;
                (Instruction::Const4 { dst, value }, 1)
            }
            0x13 => {
                let w = need(insns, pc, 2)?;
                (Instruction::Const16 { dst: (w[0] >> 8) as u8, value: w[1] as i16 }, 2)
            }
            0x14 => {
                let w = need(insns, pc, 3)?;
                (Instruction::Const { dst: (w[0] >> 8) as u8, value: i32_from_units(w[1], w[2]) }, 3)
            }
            0x15 => {
                let w = need(insns, pc, 2)?;
                (Instruction::ConstHigh16 { dst: (w[0] >> 8) as u8, value: i32::from(w[1] as i16) << 16 }, 2)
            }
            0x16 => {
                let w = need(insns, pc, 2)?;
                (Instruction::ConstWide16 { dst: (w[0] >> 8) as u8, value: i64::from(w[1] as i16) }, 2)
            }
            0x17 => {
                let w = need(insns, pc, 3)?;
                (Instruction::ConstWide32 { dst: (w[0] >> 8) as u8, value: i64::from(i32_from_units(w[1], w[2])) }, 3)
            }
            0x18 => {
                let w = need(insns, pc, 5)?;
                (Instruction::ConstWide { dst: (w[0] >> 8) as u8, value: i64_from_units(w[1], w[2], w[3], w[4]) }, 5)
            }
            0x19 => {
                let w = need(insns, pc, 2)?;
                (Instruction::ConstWideHigh16 { dst: (w[0] >> 8) as u8, value: i64::from(w[1] as i16) << 48 }, 2)
            }
            0x1a => {
                let w = need(insns, pc, 2)?;
                (Instruction::ConstString { dst: (w[0] >> 8) as u8, string_idx: u32::from(w[1]) }, 2)
            }
            0x1b => {
                let w = need(insns, pc, 3)?;
                (Instruction::ConstStringJumbo { dst: (w[0] >> 8) as u8, string_idx: u32_from_units(w[1], w[2]) }, 3)
            }
            0x1c => {
                let w = need(insns, pc, 2)?;
                (Instruction::ConstClass { dst: (w[0] >> 8) as u8, type_idx: w[1] }, 2)
            }

            // Monitor, type checks, object/array
            0x1d => (Instruction::MonitorEnter { reg: (word0 >> 8) as u8 }, 1),
            0x1e => (Instruction::MonitorExit { reg: (word0 >> 8) as u8 }, 1),
            0x1f => {
                let w = need(insns, pc, 2)?;
                (Instruction::CheckCast { reg: (w[0] >> 8) as u8, type_idx: w[1] }, 2)
            }
            0x20 => {
                let w = need(insns, pc, 2)?;
                let (dst, obj) = decode_12x(w[0]);
                (Instruction::InstanceOf { dst, obj, type_idx: w[1] }, 2)
            }
            0x21 => {
                let (dst, array) = decode_12x(word0);
                (Instruction::ArrayLength { dst, array }, 1)
            }
            0x22 => {
                let w = need(insns, pc, 2)?;
                (Instruction::NewInstance { dst: (w[0] >> 8) as u8, type_idx: w[1] }, 2)
            }
            0x23 => {
                let w = need(insns, pc, 2)?;
                let (dst, size_reg) = decode_12x(w[0]);
                (Instruction::NewArray { dst, size_reg, type_idx: w[1] }, 2)
            }
            0x24 => {
                let w = need(insns, pc, 3)?;
                let (type_idx, regs) = decode_35c(w, pc)?;
                (Instruction::FilledNewArray { type_idx, regs }, 3)
            }
            0x25 => {
                let w = need(insns, pc, 3)?;
                let (type_idx, first_reg, count) = decode_3rc(w);
                (Instruction::FilledNewArrayRange { type_idx, first_reg, count }, 3)
            }
            0x26 => {
                let w = need(insns, pc, 3)?;
                (Instruction::FillArrayData { array: (w[0] >> 8) as u8, offset: i32_from_units(w[1], w[2]) }, 3)
            }

            // Throw, goto, switches
            0x27 => (Instruction::Throw { reg: (word0 >> 8) as u8 }, 1),
            0x28 => (Instruction::Goto { offset: i32::from((word0 >> 8) as u8 as i8) }, 1),
            0x29 => {
                let w = need(insns, pc, 2)?;
                (Instruction::Goto16 { offset: i32::from(w[1] as i16) }, 2)
            }
            0x2a => {
                let w = need(insns, pc, 3)?;
                (Instruction::Goto32 { offset: i32_from_units(w[1], w[2]) }, 3)
            }
            0x2b => {
                let w = need(insns, pc, 3)?;
                (Instruction::PackedSwitch { reg: (w[0] >> 8) as u8, offset: i32_from_units(w[1], w[2]) }, 3)
            }
            0x2c => {
                let w = need(insns, pc, 3)?;
                (Instruction::SparseSwitch { reg: (w[0] >> 8) as u8, offset: i32_from_units(w[1], w[2]) }, 3)
            }

            // Comparisons
            0x2d..=0x31 => {
                let w = need(insns, pc, 2)?;
                let (dst, lhs, rhs) = decode_23x(w);
                let instr = match opcode {
                    0x2d => Instruction::CmplFloat { dst, lhs, rhs },
                    0x2e => Instruction::CmpgFloat { dst, lhs, rhs },
                    0x2f => Instruction::CmplDouble { dst, lhs, rhs },
                    0x30 => Instruction::CmpgDouble { dst, lhs, rhs },
                    0x31 => Instruction::CmpLong { dst, lhs, rhs },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Conditional branches (22t)
            0x32..=0x37 => {
                let w = need(insns, pc, 2)?;
                let (lhs, rhs) = decode_12x(w[0]);
                let offset = w[1] as i16;
                let instr = match opcode {
                    0x32 => Instruction::IfEq { lhs, rhs, offset },
                    0x33 => Instruction::IfNe { lhs, rhs, offset },
                    0x34 => Instruction::IfLt { lhs, rhs, offset },
                    0x35 => Instruction::IfGe { lhs, rhs, offset },
                    0x36 => Instruction::IfGt { lhs, rhs, offset },
                    0x37 => Instruction::IfLe { lhs, rhs, offset },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Conditional branches against zero (21t)
            0x38..=0x3d => {
                let w = need(insns, pc, 2)?;
                let reg = (w[0] >> 8) as u8;
                let offset = w[1] as i16;
                let instr = match opcode {
                    0x38 => Instruction::IfEqz { reg, offset },
                    0x39 => Instruction::IfNez { reg, offset },
                    0x3a => Instruction::IfLtz { reg, offset },
                    0x3b => Instruction::IfGez { reg, offset },
                    0x3c => Instruction::IfGtz { reg, offset },
                    0x3d => Instruction::IfLez { reg, offset },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Array get/put (23x)
            0x44..=0x51 => {
                let w = need(insns, pc, 2)?;
                let (a, array, index) = decode_23x(w);
                let instr = match opcode {
                    0x44 => Instruction::Aget { dst: a, array, index },
                    0x45 => Instruction::AgetWide { dst: a, array, index },
                    0x46 => Instruction::AgetObject { dst: a, array, index },
                    0x47 => Instruction::AgetBoolean { dst: a, array, index },
                    0x48 => Instruction::AgetByte { dst: a, array, index },
                    0x49 => Instruction::AgetChar { dst: a, array, index },
                    0x4a => Instruction::AgetShort { dst: a, array, index },
                    0x4b => Instruction::Aput { src: a, array, index },
                    0x4c => Instruction::AputWide { src: a, array, index },
                    0x4d => Instruction::AputObject { src: a, array, index },
                    0x4e => Instruction::AputBoolean { src: a, array, index },
                    0x4f => Instruction::AputByte { src: a, array, index },
                    0x50 => Instruction::AputChar { src: a, array, index },
                    0x51 => Instruction::AputShort { src: a, array, index },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Instance field get/put (22c)
            0x52..=0x5f => {
                let w = need(insns, pc, 2)?;
                let (a, obj) = decode_12x(w[0]);
                let field_idx = w[1];
                let instr = match opcode {
                    0x52 => Instruction::Iget { dst: a, obj, field_idx },
                    0x53 => Instruction::IgetWide { dst: a, obj, field_idx },
                    0x54 => Instruction::IgetObject { dst: a, obj, field_idx },
                    0x55 => Instruction::IgetBoolean { dst: a, obj, field_idx },
                    0x56 => Instruction::IgetByte { dst: a, obj, field_idx },
                    0x57 => Instruction::IgetChar { dst: a, obj, field_idx },
                    0x58 => Instruction::IgetShort { dst: a, obj, field_idx },
                    0x59 => Instruction::Iput { src: a, obj, field_idx },
                    0x5a => Instruction::IputWide { src: a, obj, field_idx },
                    0x5b => Instruction::IputObject { src: a, obj, field_idx },
                    0x5c => Instruction::IputBoolean { src: a, obj, field_idx },
                    0x5d => Instruction::IputByte { src: a, obj, field_idx },
                    0x5e => Instruction::IputChar { src: a, obj, field_idx },
                    0x5f => Instruction::IputShort { src: a, obj, field_idx },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Static field get/put (21c)
            0x60..=0x6d => {
                let w = need(insns, pc, 2)?;
                let reg = (w[0] >> 8) as u8;
                let field_idx = w[1];
                let instr = match opcode {
                    0x60 => Instruction::Sget { dst: reg, field_idx },
                    0x61 => Instruction::SgetWide { dst: reg, field_idx },
                    0x62 => Instruction::SgetObject { dst: reg, field_idx },
                    0x63 => Instruction::SgetBoolean { dst: reg, field_idx },
                    0x64 => Instruction::SgetByte { dst: reg, field_idx },
                    0x65 => Instruction::SgetChar { dst: reg, field_idx },
                    0x66 => Instruction::SgetShort { dst: reg, field_idx },
                    0x67 => Instruction::Sput { src: reg, field_idx },
                    0x68 => Instruction::SputWide { src: reg, field_idx },
                    0x69 => Instruction::SputObject { src: reg, field_idx },
                    0x6a => Instruction::SputBoolean { src: reg, field_idx },
                    0x6b => Instruction::SputByte { src: reg, field_idx },
                    0x6c => Instruction::SputChar { src: reg, field_idx },
                    0x6d => Instruction::SputShort { src: reg, field_idx },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Method invocations (35c)
            0x6e..=0x72 => {
                let w = need(insns, pc, 3)?;
                let (method_idx, regs) = decode_35c(w, pc)?;
                let instr = match opcode {
                    0x6e => Instruction::InvokeVirtual { method_idx, regs },
                    0x6f => Instruction::InvokeSuper { method_idx, regs },
                    0x70 => Instruction::InvokeDirect { method_idx, regs },
                    0x71 => Instruction::InvokeStatic { method_idx, regs },
                    0x72 => Instruction::InvokeInterface { method_idx, regs },
                    _ => unreachable!(),
                };
                (instr, 3)
            }

            // Method invocations range (3rc)
            0x74..=0x78 => {
                let w = need(insns, pc, 3)?;
                let (method_idx, first_reg, count) = decode_3rc(w);
                let instr = match opcode {
                    0x74 => Instruction::InvokeVirtualRange { method_idx, first_reg, count },
                    0x75 => Instruction::InvokeSuperRange { method_idx, first_reg, count },
                    0x76 => Instruction::InvokeDirectRange { method_idx, first_reg, count },
                    0x77 => Instruction::InvokeStaticRange { method_idx, first_reg, count },
                    0x78 => Instruction::InvokeInterfaceRange { method_idx, first_reg, count },
                    _ => unreachable!(),
                };
                (instr, 3)
            }

            // Unary & conversions (12x)
            0x7b..=0x8f => {
                let (dst, src) = decode_12x(word0);
                let instr = match opcode {
                    0x7b => Instruction::NegInt { dst, src },
                    0x7c => Instruction::NotInt { dst, src },
                    0x7d => Instruction::NegLong { dst, src },
                    0x7e => Instruction::NotLong { dst, src },
                    0x7f => Instruction::NegFloat { dst, src },
                    0x80 => Instruction::NegDouble { dst, src },
                    0x81 => Instruction::IntToLong { dst, src },
                    0x82 => Instruction::IntToFloat { dst, src },
                    0x83 => Instruction::IntToDouble { dst, src },
                    0x84 => Instruction::LongToInt { dst, src },
                    0x85 => Instruction::LongToFloat { dst, src },
                    0x86 => Instruction::LongToDouble { dst, src },
                    0x87 => Instruction::FloatToInt { dst, src },
                    0x88 => Instruction::FloatToLong { dst, src },
                    0x89 => Instruction::FloatToDouble { dst, src },
                    0x8a => Instruction::DoubleToInt { dst, src },
                    0x8b => Instruction::DoubleToLong { dst, src },
                    0x8c => Instruction::DoubleToFloat { dst, src },
                    0x8d => Instruction::IntToByte { dst, src },
                    0x8e => Instruction::IntToChar { dst, src },
                    0x8f => Instruction::IntToShort { dst, src },
                    _ => unreachable!(),
                };
                (instr, 1)
            }

            // Binary ops (23x)
            0x90..=0xaf => {
                let w = need(insns, pc, 2)?;
                let (dst, lhs, rhs) = decode_23x(w);
                let instr = match opcode {
                    0x90 => Instruction::AddInt { dst, lhs, rhs },
                    0x91 => Instruction::SubInt { dst, lhs, rhs },
                    0x92 => Instruction::MulInt { dst, lhs, rhs },
                    0x93 => Instruction::DivInt { dst, lhs, rhs },
                    0x94 => Instruction::RemInt { dst, lhs, rhs },
                    0x95 => Instruction::AndInt { dst, lhs, rhs },
                    0x96 => Instruction::OrInt { dst, lhs, rhs },
                    0x97 => Instruction::XorInt { dst, lhs, rhs },
                    0x98 => Instruction::ShlInt { dst, lhs, rhs },
                    0x99 => Instruction::ShrInt { dst, lhs, rhs },
                    0x9a => Instruction::UshrInt { dst, lhs, rhs },
                    0x9b => Instruction::AddLong { dst, lhs, rhs },
                    0x9c => Instruction::SubLong { dst, lhs, rhs },
                    0x9d => Instruction::MulLong { dst, lhs, rhs },
                    0x9e => Instruction::DivLong { dst, lhs, rhs },
                    0x9f => Instruction::RemLong { dst, lhs, rhs },
                    0xa0 => Instruction::AndLong { dst, lhs, rhs },
                    0xa1 => Instruction::OrLong { dst, lhs, rhs },
                    0xa2 => Instruction::XorLong { dst, lhs, rhs },
                    0xa3 => Instruction::ShlLong { dst, lhs, rhs },
                    0xa4 => Instruction::ShrLong { dst, lhs, rhs },
                    0xa5 => Instruction::UshrLong { dst, lhs, rhs },
                    0xa6 => Instruction::AddFloat { dst, lhs, rhs },
                    0xa7 => Instruction::SubFloat { dst, lhs, rhs },
                    0xa8 => Instruction::MulFloat { dst, lhs, rhs },
                    0xa9 => Instruction::DivFloat { dst, lhs, rhs },
                    0xaa => Instruction::RemFloat { dst, lhs, rhs },
                    0xab => Instruction::AddDouble { dst, lhs, rhs },
                    0xac => Instruction::SubDouble { dst, lhs, rhs },
                    0xad => Instruction::MulDouble { dst, lhs, rhs },
                    0xae => Instruction::DivDouble { dst, lhs, rhs },
                    0xaf => Instruction::RemDouble { dst, lhs, rhs },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Binary 2addr ops (12x)
            0xb0..=0xcf => {
                let (dst, src) = decode_12x(word0);
                let instr = match opcode {
                    0xb0 => Instruction::AddInt2Addr { dst, src },
                    0xb1 => Instruction::SubInt2Addr { dst, src },
                    0xb2 => Instruction::MulInt2Addr { dst, src },
                    0xb3 => Instruction::DivInt2Addr { dst, src },
                    0xb4 => Instruction::RemInt2Addr { dst, src },
                    0xb5 => Instruction::AndInt2Addr { dst, src },
                    0xb6 => Instruction::OrInt2Addr { dst, src },
                    0xb7 => Instruction::XorInt2Addr { dst, src },
                    0xb8 => Instruction::ShlInt2Addr { dst, src },
                    0xb9 => Instruction::ShrInt2Addr { dst, src },
                    0xba => Instruction::UshrInt2Addr { dst, src },
                    0xbb => Instruction::AddLong2Addr { dst, src },
                    0xbc => Instruction::SubLong2Addr { dst, src },
                    0xbd => Instruction::MulLong2Addr { dst, src },
                    0xbe => Instruction::DivLong2Addr { dst, src },
                    0xbf => Instruction::RemLong2Addr { dst, src },
                    0xc0 => Instruction::AndLong2Addr { dst, src },
                    0xc1 => Instruction::OrLong2Addr { dst, src },
                    0xc2 => Instruction::XorLong2Addr { dst, src },
                    0xc3 => Instruction::ShlLong2Addr { dst, src },
                    0xc4 => Instruction::ShrLong2Addr { dst, src },
                    0xc5 => Instruction::UshrLong2Addr { dst, src },
                    0xc6 => Instruction::AddFloat2Addr { dst, src },
                    0xc7 => Instruction::SubFloat2Addr { dst, src },
                    0xc8 => Instruction::MulFloat2Addr { dst, src },
                    0xc9 => Instruction::DivFloat2Addr { dst, src },
                    0xca => Instruction::RemFloat2Addr { dst, src },
                    0xcb => Instruction::AddDouble2Addr { dst, src },
                    0xcc => Instruction::SubDouble2Addr { dst, src },
                    0xcd => Instruction::MulDouble2Addr { dst, src },
                    0xce => Instruction::DivDouble2Addr { dst, src },
                    0xcf => Instruction::RemDouble2Addr { dst, src },
                    _ => unreachable!(),
                };
                (instr, 1)
            }

            // Binary lit16 (22s)
            0xd0..=0xd7 => {
                let w = need(insns, pc, 2)?;
                let (dst, src) = decode_12x(w[0]);
                let lit = w[1] as i16;
                let instr = match opcode {
                    0xd0 => Instruction::AddIntLit16 { dst, src, lit },
                    0xd1 => Instruction::RsubInt { dst, src, lit },
                    0xd2 => Instruction::MulIntLit16 { dst, src, lit },
                    0xd3 => Instruction::DivIntLit16 { dst, src, lit },
                    0xd4 => Instruction::RemIntLit16 { dst, src, lit },
                    0xd5 => Instruction::AndIntLit16 { dst, src, lit },
                    0xd6 => Instruction::OrIntLit16 { dst, src, lit },
                    0xd7 => Instruction::XorIntLit16 { dst, src, lit },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            // Binary lit8 (22b)
            0xd8..=0xe2 => {
                let w = need(insns, pc, 2)?;
                let (dst, src, lit) = decode_22b(w);
                let instr = match opcode {
                    0xd8 => Instruction::AddIntLit8 { dst, src, lit },
                    0xd9 => Instruction::RsubIntLit8 { dst, src, lit },
                    0xda => Instruction::MulIntLit8 { dst, src, lit },
                    0xdb => Instruction::DivIntLit8 { dst, src, lit },
                    0xdc => Instruction::RemIntLit8 { dst, src, lit },
                    0xdd => Instruction::AndIntLit8 { dst, src, lit },
                    0xde => Instruction::OrIntLit8 { dst, src, lit },
                    0xdf => Instruction::XorIntLit8 { dst, src, lit },
                    0xe0 => Instruction::ShlIntLit8 { dst, src, lit },
                    0xe1 => Instruction::ShrIntLit8 { dst, src, lit },
                    0xe2 => Instruction::UshrIntLit8 { dst, src, lit },
                    _ => unreachable!(),
                };
                (instr, 2)
            }

            _ => {
                return Err(ZydraError::Format(format!(
                    "unsupported or unknown Dalvik opcode 0x{opcode:02x} at pc {pc}"
                )));
            }
        };

        out.push(DecodedInstruction {
            offset: pc,
            width,
            instruction,
        });
        pc += width;
    }

    Ok(out)
}

#[inline]
fn encode_12x(op: u8, a: u8, b: u8) -> ZydraResult<u16> {
    if a > 15 || b > 15 {
        return Err(ZydraError::Format(format!(
            "12x register out of 4-bit range: vA={a}, vB={b}"
        )));
    }
    Ok(u16::from(op) | (u16::from(a) << 8) | (u16::from(b) << 12))
}

#[inline]
fn encode_11x(op: u8, aa: u8) -> u16 {
    u16::from(op) | (u16::from(aa) << 8)
}

#[inline]
fn encode_23x(op: u8, aa: u8, bb: u8, cc: u8) -> [u16; 2] {
    [
        u16::from(op) | (u16::from(aa) << 8),
        u16::from(bb) | (u16::from(cc) << 8),
    ]
}

#[inline]
fn encode_22b(op: u8, aa: u8, bb: u8, cc: i8) -> [u16; 2] {
    [
        u16::from(op) | (u16::from(aa) << 8),
        u16::from(bb) | (u16::from(cc as u8) << 8),
    ]
}

fn encode_35c(op: u8, idx: u16, regs: &[u8]) -> ZydraResult<[u16; 3]> {
    if regs.len() > 5 {
        return Err(ZydraError::Format(format!(
            "35c instruction accepts at most 5 registers, got {}",
            regs.len()
        )));
    }
    for &r in regs {
        if r > 15 {
            return Err(ZydraError::Format(format!(
                "35c register v{r} exceeds 4-bit limit (use /range variant)"
            )));
        }
    }
    let count = regs.len() as u16;
    let c = u16::from(*regs.first().unwrap_or(&0));
    let d = u16::from(*regs.get(1).unwrap_or(&0));
    let e = u16::from(*regs.get(2).unwrap_or(&0));
    let f = u16::from(*regs.get(3).unwrap_or(&0));
    let g = u16::from(*regs.get(4).unwrap_or(&0));
    let w0 = u16::from(op) | (g << 8) | (count << 12);
    let w2 = c | (d << 4) | (e << 8) | (f << 12);
    Ok([w0, idx, w2])
}

#[inline]
fn encode_3rc(op: u8, idx: u16, first_reg: u16, count: u8) -> [u16; 3] {
    [u16::from(op) | (u16::from(count) << 8), idx, first_reg]
}

#[inline]
fn push_i32(out: &mut Vec<u16>, v: i32) {
    let u = v as u32;
    out.push((u & 0xFFFF) as u16);
    out.push((u >> 16) as u16);
}

/// Encode a single `Instruction` into Dalvik 16-bit code units.
pub fn encode_instruction(instr: &Instruction, out: &mut Vec<u16>) -> ZydraResult<()> {
    use Instruction::*;
    match instr {
        Nop => out.push(0x0000),
        PackedSwitchPayload { first_key, targets } => {
            let size = u16::try_from(targets.len())
                .map_err(|_| ZydraError::Format("packed-switch payload too large".into()))?;
            out.push(0x0100);
            out.push(size);
            push_i32(out, *first_key);
            for &t in targets {
                push_i32(out, t);
            }
        }
        SparseSwitchPayload { keys, targets } => {
            if keys.len() != targets.len() {
                return Err(ZydraError::Format(
                    "sparse-switch keys and targets length mismatch".into(),
                ));
            }
            let size = u16::try_from(keys.len())
                .map_err(|_| ZydraError::Format("sparse-switch payload too large".into()))?;
            out.push(0x0200);
            out.push(size);
            for &k in keys {
                push_i32(out, k);
            }
            for &t in targets {
                push_i32(out, t);
            }
        }
        FillArrayDataPayload { element_width, data } => {
            if *element_width == 0 || (data.len() % usize::from(*element_width)) != 0 {
                return Err(ZydraError::Format(
                    "invalid fill-array-data element_width or length".into(),
                ));
            }
            let elem_count = (data.len() / usize::from(*element_width)) as u32;
            out.push(0x0300);
            out.push(*element_width);
            push_i32(out, elem_count as i32);
            for chunk in data.chunks(2) {
                let lo = chunk[0];
                let hi = *chunk.get(1).unwrap_or(&0);
                out.push(u16::from_le_bytes([lo, hi]));
            }
        }

        Move { dst, src } => out.push(encode_12x(0x01, *dst, *src)?),
        MoveFrom16 { dst, src } => out.extend_from_slice(&[encode_11x(0x02, *dst), *src]),
        Move16 { dst, src } => out.extend_from_slice(&[0x0003, *dst, *src]),
        MoveWide { dst, src } => out.push(encode_12x(0x04, *dst, *src)?),
        MoveWideFrom16 { dst, src } => out.extend_from_slice(&[encode_11x(0x05, *dst), *src]),
        MoveWide16 { dst, src } => out.extend_from_slice(&[0x0006, *dst, *src]),
        MoveObject { dst, src } => out.push(encode_12x(0x07, *dst, *src)?),
        MoveObjectFrom16 { dst, src } => out.extend_from_slice(&[encode_11x(0x08, *dst), *src]),
        MoveObject16 { dst, src } => out.extend_from_slice(&[0x0009, *dst, *src]),
        MoveResult { dst } => out.push(encode_11x(0x0a, *dst)),
        MoveResultWide { dst } => out.push(encode_11x(0x0b, *dst)),
        MoveResultObject { dst } => out.push(encode_11x(0x0c, *dst)),
        MoveException { dst } => out.push(encode_11x(0x0d, *dst)),

        ReturnVoid => out.push(0x000e),
        Return { reg } => out.push(encode_11x(0x0f, *reg)),
        ReturnWide { reg } => out.push(encode_11x(0x10, *reg)),
        ReturnObject { reg } => out.push(encode_11x(0x11, *reg)),

        Const4 { dst, value } => {
            if *dst > 15 || !(-8..=7).contains(value) {
                return Err(ZydraError::Format(format!(
                    "const/4 out of range: dst={dst}, value={value}"
                )));
            }
            let nibble = ((*value) as u8) & 0x0F;
            out.push(0x12 | (u16::from(*dst) << 8) | (u16::from(nibble) << 12));
        }
        Const16 { dst, value } => out.extend_from_slice(&[encode_11x(0x13, *dst), *value as u16]),
        Const { dst, value } => {
            out.push(encode_11x(0x14, *dst));
            push_i32(out, *value);
        }
        ConstHigh16 { dst, value } => {
            out.extend_from_slice(&[encode_11x(0x15, *dst), ((*value as u32) >> 16) as u16]);
        }
        ConstWide16 { dst, value } => {
            let v16 = i16::try_from(*value)
                .map_err(|_| ZydraError::Format("const-wide/16 literal out of i16 range".into()))?;
            out.extend_from_slice(&[encode_11x(0x16, *dst), v16 as u16]);
        }
        ConstWide32 { dst, value } => {
            let v32 = i32::try_from(*value)
                .map_err(|_| ZydraError::Format("const-wide/32 literal out of i32 range".into()))?;
            out.push(encode_11x(0x17, *dst));
            push_i32(out, v32);
        }
        ConstWide { dst, value } => {
            let u = *value as u64;
            out.push(encode_11x(0x18, *dst));
            out.push((u & 0xFFFF) as u16);
            out.push(((u >> 16) & 0xFFFF) as u16);
            out.push(((u >> 32) & 0xFFFF) as u16);
            out.push(((u >> 48) & 0xFFFF) as u16);
        }
        ConstWideHigh16 { dst, value } => {
            out.extend_from_slice(&[encode_11x(0x19, *dst), ((*value as u64) >> 48) as u16]);
        }
        ConstString { dst, string_idx } => {
            let idx16 = u16::try_from(*string_idx).map_err(|_| {
                ZydraError::Format("const-string index > u16::MAX (use ConstStringJumbo)".into())
            })?;
            out.extend_from_slice(&[encode_11x(0x1a, *dst), idx16]);
        }
        ConstStringJumbo { dst, string_idx } => {
            out.push(encode_11x(0x1b, *dst));
            push_i32(out, *string_idx as i32);
        }
        ConstClass { dst, type_idx } => out.extend_from_slice(&[encode_11x(0x1c, *dst), *type_idx]),

        MonitorEnter { reg } => out.push(encode_11x(0x1d, *reg)),
        MonitorExit { reg } => out.push(encode_11x(0x1e, *reg)),
        CheckCast { reg, type_idx } => out.extend_from_slice(&[encode_11x(0x1f, *reg), *type_idx]),
        InstanceOf { dst, obj, type_idx } => {
            out.extend_from_slice(&[encode_12x(0x20, *dst, *obj)?, *type_idx]);
        }
        ArrayLength { dst, array } => out.push(encode_12x(0x21, *dst, *array)?),
        NewInstance { dst, type_idx } => {
            out.extend_from_slice(&[encode_11x(0x22, *dst), *type_idx]);
        }
        NewArray { dst, size_reg, type_idx } => {
            out.extend_from_slice(&[encode_12x(0x23, *dst, *size_reg)?, *type_idx]);
        }
        FilledNewArray { type_idx, regs } => {
            out.extend_from_slice(&encode_35c(0x24, *type_idx, regs)?);
        }
        FilledNewArrayRange { type_idx, first_reg, count } => {
            out.extend_from_slice(&encode_3rc(0x25, *type_idx, *first_reg, *count));
        }
        FillArrayData { array, offset } => {
            out.push(encode_11x(0x26, *array));
            push_i32(out, *offset);
        }

        Throw { reg } => out.push(encode_11x(0x27, *reg)),
        Goto { offset } => {
            let off8 = i8::try_from(*offset)
                .map_err(|_| ZydraError::Format("goto offset out of i8 range".into()))?;
            out.push(encode_11x(0x28, off8 as u8));
        }
        Goto16 { offset } => {
            let off16 = i16::try_from(*offset)
                .map_err(|_| ZydraError::Format("goto/16 offset out of i16 range".into()))?;
            out.extend_from_slice(&[0x0029, off16 as u16]);
        }
        Goto32 { offset } => {
            out.push(0x002a);
            push_i32(out, *offset);
        }
        PackedSwitch { reg, offset } => {
            out.push(encode_11x(0x2b, *reg));
            push_i32(out, *offset);
        }
        SparseSwitch { reg, offset } => {
            out.push(encode_11x(0x2c, *reg));
            push_i32(out, *offset);
        }

        CmplFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x2d, *dst, *lhs, *rhs)),
        CmpgFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x2e, *dst, *lhs, *rhs)),
        CmplDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x2f, *dst, *lhs, *rhs)),
        CmpgDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x30, *dst, *lhs, *rhs)),
        CmpLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x31, *dst, *lhs, *rhs)),

        IfEq { lhs, rhs, offset } => out.extend_from_slice(&[encode_12x(0x32, *lhs, *rhs)?, *offset as u16]),
        IfNe { lhs, rhs, offset } => out.extend_from_slice(&[encode_12x(0x33, *lhs, *rhs)?, *offset as u16]),
        IfLt { lhs, rhs, offset } => out.extend_from_slice(&[encode_12x(0x34, *lhs, *rhs)?, *offset as u16]),
        IfGe { lhs, rhs, offset } => out.extend_from_slice(&[encode_12x(0x35, *lhs, *rhs)?, *offset as u16]),
        IfGt { lhs, rhs, offset } => out.extend_from_slice(&[encode_12x(0x36, *lhs, *rhs)?, *offset as u16]),
        IfLe { lhs, rhs, offset } => out.extend_from_slice(&[encode_12x(0x37, *lhs, *rhs)?, *offset as u16]),
        IfEqz { reg, offset } => out.extend_from_slice(&[encode_11x(0x38, *reg), *offset as u16]),
        IfNez { reg, offset } => out.extend_from_slice(&[encode_11x(0x39, *reg), *offset as u16]),
        IfLtz { reg, offset } => out.extend_from_slice(&[encode_11x(0x3a, *reg), *offset as u16]),
        IfGez { reg, offset } => out.extend_from_slice(&[encode_11x(0x3b, *reg), *offset as u16]),
        IfGtz { reg, offset } => out.extend_from_slice(&[encode_11x(0x3c, *reg), *offset as u16]),
        IfLez { reg, offset } => out.extend_from_slice(&[encode_11x(0x3d, *reg), *offset as u16]),

        Aget { dst, array, index } => out.extend_from_slice(&encode_23x(0x44, *dst, *array, *index)),
        AgetWide { dst, array, index } => out.extend_from_slice(&encode_23x(0x45, *dst, *array, *index)),
        AgetObject { dst, array, index } => out.extend_from_slice(&encode_23x(0x46, *dst, *array, *index)),
        AgetBoolean { dst, array, index } => out.extend_from_slice(&encode_23x(0x47, *dst, *array, *index)),
        AgetByte { dst, array, index } => out.extend_from_slice(&encode_23x(0x48, *dst, *array, *index)),
        AgetChar { dst, array, index } => out.extend_from_slice(&encode_23x(0x49, *dst, *array, *index)),
        AgetShort { dst, array, index } => out.extend_from_slice(&encode_23x(0x4a, *dst, *array, *index)),
        Aput { src, array, index } => out.extend_from_slice(&encode_23x(0x4b, *src, *array, *index)),
        AputWide { src, array, index } => out.extend_from_slice(&encode_23x(0x4c, *src, *array, *index)),
        AputObject { src, array, index } => out.extend_from_slice(&encode_23x(0x4d, *src, *array, *index)),
        AputBoolean { src, array, index } => out.extend_from_slice(&encode_23x(0x4e, *src, *array, *index)),
        AputByte { src, array, index } => out.extend_from_slice(&encode_23x(0x4f, *src, *array, *index)),
        AputChar { src, array, index } => out.extend_from_slice(&encode_23x(0x50, *src, *array, *index)),
        AputShort { src, array, index } => out.extend_from_slice(&encode_23x(0x51, *src, *array, *index)),

        Iget { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x52, *dst, *obj)?, *field_idx]),
        IgetWide { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x53, *dst, *obj)?, *field_idx]),
        IgetObject { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x54, *dst, *obj)?, *field_idx]),
        IgetBoolean { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x55, *dst, *obj)?, *field_idx]),
        IgetByte { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x56, *dst, *obj)?, *field_idx]),
        IgetChar { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x57, *dst, *obj)?, *field_idx]),
        IgetShort { dst, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x58, *dst, *obj)?, *field_idx]),
        Iput { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x59, *src, *obj)?, *field_idx]),
        IputWide { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x5a, *src, *obj)?, *field_idx]),
        IputObject { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x5b, *src, *obj)?, *field_idx]),
        IputBoolean { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x5c, *src, *obj)?, *field_idx]),
        IputByte { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x5d, *src, *obj)?, *field_idx]),
        IputChar { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x5e, *src, *obj)?, *field_idx]),
        IputShort { src, obj, field_idx } => out.extend_from_slice(&[encode_12x(0x5f, *src, *obj)?, *field_idx]),

        Sget { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x60, *dst), *field_idx]),
        SgetWide { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x61, *dst), *field_idx]),
        SgetObject { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x62, *dst), *field_idx]),
        SgetBoolean { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x63, *dst), *field_idx]),
        SgetByte { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x64, *dst), *field_idx]),
        SgetChar { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x65, *dst), *field_idx]),
        SgetShort { dst, field_idx } => out.extend_from_slice(&[encode_11x(0x66, *dst), *field_idx]),
        Sput { src, field_idx } => out.extend_from_slice(&[encode_11x(0x67, *src), *field_idx]),
        SputWide { src, field_idx } => out.extend_from_slice(&[encode_11x(0x68, *src), *field_idx]),
        SputObject { src, field_idx } => out.extend_from_slice(&[encode_11x(0x69, *src), *field_idx]),
        SputBoolean { src, field_idx } => out.extend_from_slice(&[encode_11x(0x6a, *src), *field_idx]),
        SputByte { src, field_idx } => out.extend_from_slice(&[encode_11x(0x6b, *src), *field_idx]),
        SputChar { src, field_idx } => out.extend_from_slice(&[encode_11x(0x6c, *src), *field_idx]),
        SputShort { src, field_idx } => out.extend_from_slice(&[encode_11x(0x6d, *src), *field_idx]),

        InvokeVirtual { method_idx, regs } => out.extend_from_slice(&encode_35c(0x6e, *method_idx, regs)?),
        InvokeSuper { method_idx, regs } => out.extend_from_slice(&encode_35c(0x6f, *method_idx, regs)?),
        InvokeDirect { method_idx, regs } => out.extend_from_slice(&encode_35c(0x70, *method_idx, regs)?),
        InvokeStatic { method_idx, regs } => out.extend_from_slice(&encode_35c(0x71, *method_idx, regs)?),
        InvokeInterface { method_idx, regs } => out.extend_from_slice(&encode_35c(0x72, *method_idx, regs)?),
        InvokeVirtualRange { method_idx, first_reg, count } => out.extend_from_slice(&encode_3rc(0x74, *method_idx, *first_reg, *count)),
        InvokeSuperRange { method_idx, first_reg, count } => out.extend_from_slice(&encode_3rc(0x75, *method_idx, *first_reg, *count)),
        InvokeDirectRange { method_idx, first_reg, count } => out.extend_from_slice(&encode_3rc(0x76, *method_idx, *first_reg, *count)),
        InvokeStaticRange { method_idx, first_reg, count } => out.extend_from_slice(&encode_3rc(0x77, *method_idx, *first_reg, *count)),
        InvokeInterfaceRange { method_idx, first_reg, count } => out.extend_from_slice(&encode_3rc(0x78, *method_idx, *first_reg, *count)),

        NegInt { dst, src } => out.push(encode_12x(0x7b, *dst, *src)?),
        NotInt { dst, src } => out.push(encode_12x(0x7c, *dst, *src)?),
        NegLong { dst, src } => out.push(encode_12x(0x7d, *dst, *src)?),
        NotLong { dst, src } => out.push(encode_12x(0x7e, *dst, *src)?),
        NegFloat { dst, src } => out.push(encode_12x(0x7f, *dst, *src)?),
        NegDouble { dst, src } => out.push(encode_12x(0x80, *dst, *src)?),
        IntToLong { dst, src } => out.push(encode_12x(0x81, *dst, *src)?),
        IntToFloat { dst, src } => out.push(encode_12x(0x82, *dst, *src)?),
        IntToDouble { dst, src } => out.push(encode_12x(0x83, *dst, *src)?),
        LongToInt { dst, src } => out.push(encode_12x(0x84, *dst, *src)?),
        LongToFloat { dst, src } => out.push(encode_12x(0x85, *dst, *src)?),
        LongToDouble { dst, src } => out.push(encode_12x(0x86, *dst, *src)?),
        FloatToInt { dst, src } => out.push(encode_12x(0x87, *dst, *src)?),
        FloatToLong { dst, src } => out.push(encode_12x(0x88, *dst, *src)?),
        FloatToDouble { dst, src } => out.push(encode_12x(0x89, *dst, *src)?),
        DoubleToInt { dst, src } => out.push(encode_12x(0x8a, *dst, *src)?),
        DoubleToLong { dst, src } => out.push(encode_12x(0x8b, *dst, *src)?),
        DoubleToFloat { dst, src } => out.push(encode_12x(0x8c, *dst, *src)?),
        IntToByte { dst, src } => out.push(encode_12x(0x8d, *dst, *src)?),
        IntToChar { dst, src } => out.push(encode_12x(0x8e, *dst, *src)?),
        IntToShort { dst, src } => out.push(encode_12x(0x8f, *dst, *src)?),

        AddInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x90, *dst, *lhs, *rhs)),
        SubInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x91, *dst, *lhs, *rhs)),
        MulInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x92, *dst, *lhs, *rhs)),
        DivInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x93, *dst, *lhs, *rhs)),
        RemInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x94, *dst, *lhs, *rhs)),
        AndInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x95, *dst, *lhs, *rhs)),
        OrInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x96, *dst, *lhs, *rhs)),
        XorInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x97, *dst, *lhs, *rhs)),
        ShlInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x98, *dst, *lhs, *rhs)),
        ShrInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x99, *dst, *lhs, *rhs)),
        UshrInt { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x9a, *dst, *lhs, *rhs)),
        AddLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x9b, *dst, *lhs, *rhs)),
        SubLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x9c, *dst, *lhs, *rhs)),
        MulLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x9d, *dst, *lhs, *rhs)),
        DivLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x9e, *dst, *lhs, *rhs)),
        RemLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0x9f, *dst, *lhs, *rhs)),
        AndLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa0, *dst, *lhs, *rhs)),
        OrLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa1, *dst, *lhs, *rhs)),
        XorLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa2, *dst, *lhs, *rhs)),
        ShlLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa3, *dst, *lhs, *rhs)),
        ShrLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa4, *dst, *lhs, *rhs)),
        UshrLong { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa5, *dst, *lhs, *rhs)),
        AddFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa6, *dst, *lhs, *rhs)),
        SubFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa7, *dst, *lhs, *rhs)),
        MulFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa8, *dst, *lhs, *rhs)),
        DivFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xa9, *dst, *lhs, *rhs)),
        RemFloat { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xaa, *dst, *lhs, *rhs)),
        AddDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xab, *dst, *lhs, *rhs)),
        SubDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xac, *dst, *lhs, *rhs)),
        MulDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xad, *dst, *lhs, *rhs)),
        DivDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xae, *dst, *lhs, *rhs)),
        RemDouble { dst, lhs, rhs } => out.extend_from_slice(&encode_23x(0xaf, *dst, *lhs, *rhs)),

        AddInt2Addr { dst, src } => out.push(encode_12x(0xb0, *dst, *src)?),
        SubInt2Addr { dst, src } => out.push(encode_12x(0xb1, *dst, *src)?),
        MulInt2Addr { dst, src } => out.push(encode_12x(0xb2, *dst, *src)?),
        DivInt2Addr { dst, src } => out.push(encode_12x(0xb3, *dst, *src)?),
        RemInt2Addr { dst, src } => out.push(encode_12x(0xb4, *dst, *src)?),
        AndInt2Addr { dst, src } => out.push(encode_12x(0xb5, *dst, *src)?),
        OrInt2Addr { dst, src } => out.push(encode_12x(0xb6, *dst, *src)?),
        XorInt2Addr { dst, src } => out.push(encode_12x(0xb7, *dst, *src)?),
        ShlInt2Addr { dst, src } => out.push(encode_12x(0xb8, *dst, *src)?),
        ShrInt2Addr { dst, src } => out.push(encode_12x(0xb9, *dst, *src)?),
        UshrInt2Addr { dst, src } => out.push(encode_12x(0xba, *dst, *src)?),
        AddLong2Addr { dst, src } => out.push(encode_12x(0xbb, *dst, *src)?),
        SubLong2Addr { dst, src } => out.push(encode_12x(0xbc, *dst, *src)?),
        MulLong2Addr { dst, src } => out.push(encode_12x(0xbd, *dst, *src)?),
        DivLong2Addr { dst, src } => out.push(encode_12x(0xbe, *dst, *src)?),
        RemLong2Addr { dst, src } => out.push(encode_12x(0xbf, *dst, *src)?),
        AndLong2Addr { dst, src } => out.push(encode_12x(0xc0, *dst, *src)?),
        OrLong2Addr { dst, src } => out.push(encode_12x(0xc1, *dst, *src)?),
        XorLong2Addr { dst, src } => out.push(encode_12x(0xc2, *dst, *src)?),
        ShlLong2Addr { dst, src } => out.push(encode_12x(0xc3, *dst, *src)?),
        ShrLong2Addr { dst, src } => out.push(encode_12x(0xc4, *dst, *src)?),
        UshrLong2Addr { dst, src } => out.push(encode_12x(0xc5, *dst, *src)?),
        AddFloat2Addr { dst, src } => out.push(encode_12x(0xc6, *dst, *src)?),
        SubFloat2Addr { dst, src } => out.push(encode_12x(0xc7, *dst, *src)?),
        MulFloat2Addr { dst, src } => out.push(encode_12x(0xc8, *dst, *src)?),
        DivFloat2Addr { dst, src } => out.push(encode_12x(0xc9, *dst, *src)?),
        RemFloat2Addr { dst, src } => out.push(encode_12x(0xca, *dst, *src)?),
        AddDouble2Addr { dst, src } => out.push(encode_12x(0xcb, *dst, *src)?),
        SubDouble2Addr { dst, src } => out.push(encode_12x(0xcc, *dst, *src)?),
        MulDouble2Addr { dst, src } => out.push(encode_12x(0xcd, *dst, *src)?),
        DivDouble2Addr { dst, src } => out.push(encode_12x(0xce, *dst, *src)?),
        RemDouble2Addr { dst, src } => out.push(encode_12x(0xcf, *dst, *src)?),

        AddIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd0, *dst, *src)?, *lit as u16]),
        RsubInt { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd1, *dst, *src)?, *lit as u16]),
        MulIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd2, *dst, *src)?, *lit as u16]),
        DivIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd3, *dst, *src)?, *lit as u16]),
        RemIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd4, *dst, *src)?, *lit as u16]),
        AndIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd5, *dst, *src)?, *lit as u16]),
        OrIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd6, *dst, *src)?, *lit as u16]),
        XorIntLit16 { dst, src, lit } => out.extend_from_slice(&[encode_12x(0xd7, *dst, *src)?, *lit as u16]),

        AddIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xd8, *dst, *src, *lit)),
        RsubIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xd9, *dst, *src, *lit)),
        MulIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xda, *dst, *src, *lit)),
        DivIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xdb, *dst, *src, *lit)),
        RemIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xdc, *dst, *src, *lit)),
        AndIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xdd, *dst, *src, *lit)),
        OrIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xde, *dst, *src, *lit)),
        XorIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xdf, *dst, *src, *lit)),
        ShlIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xe0, *dst, *src, *lit)),
        ShrIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xe1, *dst, *src, *lit)),
        UshrIntLit8 { dst, src, lit } => out.extend_from_slice(&encode_22b(0xe2, *dst, *src, *lit)),
    }
    Ok(())
}

/// Encode a slice of instructions into a `Vec<u16>` suitable for `CodeItem::insns`.
pub fn encode_instructions(instructions: &[Instruction]) -> ZydraResult<Vec<u16>> {
    let mut out = Vec::with_capacity(instructions.len() * 2);
    for instr in instructions {
        encode_instruction(instr, &mut out)?;
    }
    Ok(out)
}
