//! Clean-room Dalvik bytecode verifier checking register bounds, branch targets,
//! try/catch ranges, and DEX table index bounds.

use crate::bytecode::{decode_instructions, DecodedInstruction, Instruction};
use crate::model::{CodeItem, DexFile};
use std::collections::BTreeMap;
use zydra_types::{ZydraError, ZydraResult};

/// Verify a method's `CodeItem` against its owning `DexFile`.
///
/// Checks:
/// - `ins_size <= registers_size`
/// - Complete instruction decoding without truncation or unknown opcodes
/// - All register operands (single, wide pairs, and ranges) within `0..registers_size`
/// - All branch, switch, and payload targets land on valid instruction boundaries
/// - All `try` ranges and `catch` handler targets are in bounds
/// - All referenced string, type, field, and method indices exist in `dex`
pub fn verify_method(dex: &DexFile, code: &CodeItem) -> ZydraResult<Vec<DecodedInstruction>> {
    verify_inner(Some(dex), code)
}

/// Verify a standalone `CodeItem` (register bounds, branch targets, and try/catch ranges)
/// without checking DEX table index bounds.
pub fn verify_code_item(code: &CodeItem) -> ZydraResult<Vec<DecodedInstruction>> {
    verify_inner(None, code)
}

fn verify_inner(dex: Option<&DexFile>, code: &CodeItem) -> ZydraResult<Vec<DecodedInstruction>> {
    if code.ins_size > code.registers_size {
        return Err(ZydraError::Format(format!(
            "code_item ins_size ({}) exceeds registers_size ({})",
            code.ins_size, code.registers_size
        )));
    }

    let decoded = decode_instructions(&code.insns)?;
    let pc_map: BTreeMap<usize, &Instruction> = decoded
        .iter()
        .map(|d| (d.offset, &d.instruction))
        .collect();

    let regs = code.registers_size;

    for item in &decoded {
        let pc = item.offset;
        check_registers(pc, &item.instruction, regs)?;
        check_branches(pc, &item.instruction, &pc_map, code.insns.len())?;
        if let Some(dex_file) = dex {
            check_dex_indices(pc, &item.instruction, dex_file)?;
        }
    }

    // Verify try blocks and catch handlers.
    for (idx, try_item) in code.tries.iter().enumerate() {
        let start = try_item.start_addr as usize;
        let end = start
            .checked_add(usize::from(try_item.insn_count))
            .ok_or_else(|| ZydraError::Format(format!("try[{idx}] range overflow")))?;
        if end > code.insns.len() {
            return Err(ZydraError::Format(format!(
                "try[{idx}] range [{start}..{end}) exceeds insns length {}",
                code.insns.len()
            )));
        }
        if !pc_map.contains_key(&start) {
            return Err(ZydraError::Format(format!(
                "try[{idx}] start_addr {start} is not on an instruction boundary"
            )));
        }
        let handler_idx = try_item.handler_idx.ok_or_else(|| {
            ZydraError::Format(format!(
                "try[{idx}] handler_off {} does not match any encoded_catch_handler",
                try_item.handler_off
            ))
        })?;
        let handler = code.catch_handlers.get(handler_idx).ok_or_else(|| {
            ZydraError::Format(format!("try[{idx}] handler_idx {handler_idx} out of bounds"))
        })?;
        for pair in &handler.handlers {
            let target = pair.addr as usize;
            if !is_executable_boundary(&pc_map, target) {
                return Err(ZydraError::Format(format!(
                    "try[{idx}] catch handler target {target} is not a valid instruction boundary"
                )));
            }
            if let Some(dex_file) = dex {
                if (pair.type_idx as usize) >= dex_file.type_ids.len() {
                    return Err(ZydraError::Format(format!(
                        "try[{idx}] catch type_idx {} out of bounds",
                        pair.type_idx
                    )));
                }
            }
        }
        if let Some(catch_all) = handler.catch_all_addr {
            let target = catch_all as usize;
            if !is_executable_boundary(&pc_map, target) {
                return Err(ZydraError::Format(format!(
                    "try[{idx}] catch-all target {target} is not a valid instruction boundary"
                )));
            }
        }
    }

    Ok(decoded)
}

#[inline]
fn check_reg(pc: usize, reg: u16, registers_size: u16) -> ZydraResult<()> {
    if reg >= registers_size {
        return Err(ZydraError::Format(format!(
            "register v{reg} out of bounds (registers_size={registers_size}) at pc {pc}"
        )));
    }
    Ok(())
}

#[inline]
fn check_wide_reg(pc: usize, reg: u16, registers_size: u16) -> ZydraResult<()> {
    if u32::from(reg) + 1 >= u32::from(registers_size) {
        return Err(ZydraError::Format(format!(
            "wide register pair v{reg}..v{} out of bounds (registers_size={registers_size}) at pc {pc}",
            u32::from(reg) + 1
        )));
    }
    Ok(())
}

#[inline]
fn check_range(pc: usize, first_reg: u16, count: u8, registers_size: u16) -> ZydraResult<()> {
    if count == 0 {
        return Ok(());
    }
    let end = u32::from(first_reg) + u32::from(count);
    if end > u32::from(registers_size) {
        return Err(ZydraError::Format(format!(
            "register range v{first_reg}..v{} out of bounds (registers_size={registers_size}) at pc {pc}",
            end - 1
        )));
    }
    Ok(())
}

fn check_registers(pc: usize, instr: &Instruction, regs: u16) -> ZydraResult<()> {
    use Instruction::*;
    match instr {
        Nop
        | PackedSwitchPayload { .. }
        | SparseSwitchPayload { .. }
        | FillArrayDataPayload { .. }
        | ReturnVoid
        | Goto { .. }
        | Goto16 { .. }
        | Goto32 { .. } => Ok(()),

        // Single register (narrow)
        MoveResult { dst: r }
        | MoveResultObject { dst: r }
        | MoveException { dst: r }
        | Return { reg: r }
        | ReturnObject { reg: r }
        | Const4 { dst: r, .. }
        | Const16 { dst: r, .. }
        | Const { dst: r, .. }
        | ConstHigh16 { dst: r, .. }
        | ConstString { dst: r, .. }
        | ConstStringJumbo { dst: r, .. }
        | ConstClass { dst: r, .. }
        | MonitorEnter { reg: r }
        | MonitorExit { reg: r }
        | CheckCast { reg: r, .. }
        | NewInstance { dst: r, .. }
        | FillArrayData { array: r, .. }
        | Throw { reg: r }
        | PackedSwitch { reg: r, .. }
        | SparseSwitch { reg: r, .. }
        | IfEqz { reg: r, .. }
        | IfNez { reg: r, .. }
        | IfLtz { reg: r, .. }
        | IfGez { reg: r, .. }
        | IfGtz { reg: r, .. }
        | IfLez { reg: r, .. }
        | Sget { dst: r, .. }
        | SgetObject { dst: r, .. }
        | SgetBoolean { dst: r, .. }
        | SgetByte { dst: r, .. }
        | SgetChar { dst: r, .. }
        | SgetShort { dst: r, .. }
        | Sput { src: r, .. }
        | SputObject { src: r, .. }
        | SputBoolean { src: r, .. }
        | SputByte { src: r, .. }
        | SputChar { src: r, .. }
        | SputShort { src: r, .. } => check_reg(pc, u16::from(*r), regs),

        // Single register (wide)
        MoveResultWide { dst: r }
        | ReturnWide { reg: r }
        | ConstWide16 { dst: r, .. }
        | ConstWide32 { dst: r, .. }
        | ConstWide { dst: r, .. }
        | ConstWideHigh16 { dst: r, .. }
        | SgetWide { dst: r, .. }
        | SputWide { src: r, .. } => check_wide_reg(pc, u16::from(*r), regs),

        // Two narrow u8 registers
        Move { dst: a, src: b }
        | MoveObject { dst: a, src: b }
        | InstanceOf { dst: a, obj: b, .. }
        | ArrayLength { dst: a, array: b }
        | NewArray { dst: a, size_reg: b, .. }
        | IfEq { lhs: a, rhs: b, .. }
        | IfNe { lhs: a, rhs: b, .. }
        | IfLt { lhs: a, rhs: b, .. }
        | IfGe { lhs: a, rhs: b, .. }
        | IfGt { lhs: a, rhs: b, .. }
        | IfLe { lhs: a, rhs: b, .. }
        | Iget { dst: a, obj: b, .. }
        | IgetObject { dst: a, obj: b, .. }
        | IgetBoolean { dst: a, obj: b, .. }
        | IgetByte { dst: a, obj: b, .. }
        | IgetChar { dst: a, obj: b, .. }
        | IgetShort { dst: a, obj: b, .. }
        | Iput { src: a, obj: b, .. }
        | IputObject { src: a, obj: b, .. }
        | IputBoolean { src: a, obj: b, .. }
        | IputByte { src: a, obj: b, .. }
        | IputChar { src: a, obj: b, .. }
        | IputShort { src: a, obj: b, .. }
        | NegInt { dst: a, src: b }
        | NotInt { dst: a, src: b }
        | NegFloat { dst: a, src: b }
        | IntToFloat { dst: a, src: b }
        | FloatToInt { dst: a, src: b }
        | IntToByte { dst: a, src: b }
        | IntToChar { dst: a, src: b }
        | IntToShort { dst: a, src: b }
        | AddInt2Addr { dst: a, src: b }
        | SubInt2Addr { dst: a, src: b }
        | MulInt2Addr { dst: a, src: b }
        | DivInt2Addr { dst: a, src: b }
        | RemInt2Addr { dst: a, src: b }
        | AndInt2Addr { dst: a, src: b }
        | OrInt2Addr { dst: a, src: b }
        | XorInt2Addr { dst: a, src: b }
        | ShlInt2Addr { dst: a, src: b }
        | ShrInt2Addr { dst: a, src: b }
        | UshrInt2Addr { dst: a, src: b }
        | AddFloat2Addr { dst: a, src: b }
        | SubFloat2Addr { dst: a, src: b }
        | MulFloat2Addr { dst: a, src: b }
        | DivFloat2Addr { dst: a, src: b }
        | RemFloat2Addr { dst: a, src: b }
        | AddIntLit16 { dst: a, src: b, .. }
        | RsubInt { dst: a, src: b, .. }
        | MulIntLit16 { dst: a, src: b, .. }
        | DivIntLit16 { dst: a, src: b, .. }
        | RemIntLit16 { dst: a, src: b, .. }
        | AndIntLit16 { dst: a, src: b, .. }
        | OrIntLit16 { dst: a, src: b, .. }
        | XorIntLit16 { dst: a, src: b, .. }
        | AddIntLit8 { dst: a, src: b, .. }
        | RsubIntLit8 { dst: a, src: b, .. }
        | MulIntLit8 { dst: a, src: b, .. }
        | DivIntLit8 { dst: a, src: b, .. }
        | RemIntLit8 { dst: a, src: b, .. }
        | AndIntLit8 { dst: a, src: b, .. }
        | OrIntLit8 { dst: a, src: b, .. }
        | XorIntLit8 { dst: a, src: b, .. }
        | ShlIntLit8 { dst: a, src: b, .. }
        | ShrIntLit8 { dst: a, src: b, .. }
        | UshrIntLit8 { dst: a, src: b, .. } => {
            check_reg(pc, u16::from(*a), regs)?;
            check_reg(pc, u16::from(*b), regs)
        }

        // Mixed u8 / u16 moves
        MoveFrom16 { dst, src } | MoveObjectFrom16 { dst, src } => {
            check_reg(pc, u16::from(*dst), regs)?;
            check_reg(pc, *src, regs)
        }
        Move16 { dst, src } | MoveObject16 { dst, src } => {
            check_reg(pc, *dst, regs)?;
            check_reg(pc, *src, regs)
        }
        MoveWide { dst, src } => {
            check_wide_reg(pc, u16::from(*dst), regs)?;
            check_wide_reg(pc, u16::from(*src), regs)
        }
        MoveWideFrom16 { dst, src } => {
            check_wide_reg(pc, u16::from(*dst), regs)?;
            check_wide_reg(pc, *src, regs)
        }
        MoveWide16 { dst, src } => {
            check_wide_reg(pc, *dst, regs)?;
            check_wide_reg(pc, *src, regs)
        }

        // Wide dst + narrow src
        IgetWide { dst: w, obj: n, .. }
        | IputWide { src: w, obj: n, .. }
        | IntToLong { dst: w, src: n }
        | IntToDouble { dst: w, src: n }
        | FloatToLong { dst: w, src: n }
        | FloatToDouble { dst: w, src: n }
        | ShlLong2Addr { dst: w, src: n }
        | ShrLong2Addr { dst: w, src: n }
        | UshrLong2Addr { dst: w, src: n } => {
            check_wide_reg(pc, u16::from(*w), regs)?;
            check_reg(pc, u16::from(*n), regs)
        }

        // Narrow dst + wide src
        LongToInt { dst: n, src: w }
        | LongToFloat { dst: n, src: w }
        | DoubleToInt { dst: n, src: w }
        | DoubleToFloat { dst: n, src: w } => {
            check_reg(pc, u16::from(*n), regs)?;
            check_wide_reg(pc, u16::from(*w), regs)
        }

        // Two wide registers
        NegLong { dst: a, src: b }
        | NotLong { dst: a, src: b }
        | NegDouble { dst: a, src: b }
        | LongToDouble { dst: a, src: b }
        | DoubleToLong { dst: a, src: b }
        | AddLong2Addr { dst: a, src: b }
        | SubLong2Addr { dst: a, src: b }
        | MulLong2Addr { dst: a, src: b }
        | DivLong2Addr { dst: a, src: b }
        | RemLong2Addr { dst: a, src: b }
        | AndLong2Addr { dst: a, src: b }
        | OrLong2Addr { dst: a, src: b }
        | XorLong2Addr { dst: a, src: b }
        | AddDouble2Addr { dst: a, src: b }
        | SubDouble2Addr { dst: a, src: b }
        | MulDouble2Addr { dst: a, src: b }
        | DivDouble2Addr { dst: a, src: b }
        | RemDouble2Addr { dst: a, src: b } => {
            check_wide_reg(pc, u16::from(*a), regs)?;
            check_wide_reg(pc, u16::from(*b), regs)
        }

        // Three narrow registers
        CmplFloat { dst: a, lhs: b, rhs: c }
        | CmpgFloat { dst: a, lhs: b, rhs: c }
        | Aget { dst: a, array: b, index: c }
        | AgetObject { dst: a, array: b, index: c }
        | AgetBoolean { dst: a, array: b, index: c }
        | AgetByte { dst: a, array: b, index: c }
        | AgetChar { dst: a, array: b, index: c }
        | AgetShort { dst: a, array: b, index: c }
        | Aput { src: a, array: b, index: c }
        | AputObject { src: a, array: b, index: c }
        | AputBoolean { src: a, array: b, index: c }
        | AputByte { src: a, array: b, index: c }
        | AputChar { src: a, array: b, index: c }
        | AputShort { src: a, array: b, index: c }
        | AddInt { dst: a, lhs: b, rhs: c }
        | SubInt { dst: a, lhs: b, rhs: c }
        | MulInt { dst: a, lhs: b, rhs: c }
        | DivInt { dst: a, lhs: b, rhs: c }
        | RemInt { dst: a, lhs: b, rhs: c }
        | AndInt { dst: a, lhs: b, rhs: c }
        | OrInt { dst: a, lhs: b, rhs: c }
        | XorInt { dst: a, lhs: b, rhs: c }
        | ShlInt { dst: a, lhs: b, rhs: c }
        | ShrInt { dst: a, lhs: b, rhs: c }
        | UshrInt { dst: a, lhs: b, rhs: c }
        | AddFloat { dst: a, lhs: b, rhs: c }
        | SubFloat { dst: a, lhs: b, rhs: c }
        | MulFloat { dst: a, lhs: b, rhs: c }
        | DivFloat { dst: a, lhs: b, rhs: c }
        | RemFloat { dst: a, lhs: b, rhs: c } => {
            check_reg(pc, u16::from(*a), regs)?;
            check_reg(pc, u16::from(*b), regs)?;
            check_reg(pc, u16::from(*c), regs)
        }

        // Narrow dst + wide lhs + wide rhs
        CmplDouble { dst, lhs, rhs }
        | CmpgDouble { dst, lhs, rhs }
        | CmpLong { dst, lhs, rhs } => {
            check_reg(pc, u16::from(*dst), regs)?;
            check_wide_reg(pc, u16::from(*lhs), regs)?;
            check_wide_reg(pc, u16::from(*rhs), regs)
        }

        // Wide val + narrow array + narrow index
        AgetWide { dst: w, array, index } | AputWide { src: w, array, index } => {
            check_wide_reg(pc, u16::from(*w), regs)?;
            check_reg(pc, u16::from(*array), regs)?;
            check_reg(pc, u16::from(*index), regs)
        }

        // Wide dst + wide lhs + narrow shift rhs
        ShlLong { dst, lhs, rhs }
        | ShrLong { dst, lhs, rhs }
        | UshrLong { dst, lhs, rhs } => {
            check_wide_reg(pc, u16::from(*dst), regs)?;
            check_wide_reg(pc, u16::from(*lhs), regs)?;
            check_reg(pc, u16::from(*rhs), regs)
        }

        // Three wide registers
        AddLong { dst, lhs, rhs }
        | SubLong { dst, lhs, rhs }
        | MulLong { dst, lhs, rhs }
        | DivLong { dst, lhs, rhs }
        | RemLong { dst, lhs, rhs }
        | AndLong { dst, lhs, rhs }
        | OrLong { dst, lhs, rhs }
        | XorLong { dst, lhs, rhs }
        | AddDouble { dst, lhs, rhs }
        | SubDouble { dst, lhs, rhs }
        | MulDouble { dst, lhs, rhs }
        | DivDouble { dst, lhs, rhs }
        | RemDouble { dst, lhs, rhs } => {
            check_wide_reg(pc, u16::from(*dst), regs)?;
            check_wide_reg(pc, u16::from(*lhs), regs)?;
            check_wide_reg(pc, u16::from(*rhs), regs)
        }

        // 35c register lists
        FilledNewArray { regs: list, .. }
        | InvokeVirtual { regs: list, .. }
        | InvokeSuper { regs: list, .. }
        | InvokeDirect { regs: list, .. }
        | InvokeStatic { regs: list, .. }
        | InvokeInterface { regs: list, .. } => {
            for &r in list {
                check_reg(pc, u16::from(r), regs)?;
            }
            Ok(())
        }

        // 3rc register ranges
        FilledNewArrayRange { first_reg, count, .. }
        | InvokeVirtualRange { first_reg, count, .. }
        | InvokeSuperRange { first_reg, count, .. }
        | InvokeDirectRange { first_reg, count, .. }
        | InvokeStaticRange { first_reg, count, .. }
        | InvokeInterfaceRange { first_reg, count, .. } => {
            check_range(pc, *first_reg, *count, regs)
        }
    }
}

fn is_payload(instr: &Instruction) -> bool {
    matches!(
        instr,
        Instruction::PackedSwitchPayload { .. }
            | Instruction::SparseSwitchPayload { .. }
            | Instruction::FillArrayDataPayload { .. }
    )
}

fn is_executable_boundary(pc_map: &BTreeMap<usize, &Instruction>, target: usize) -> bool {
    pc_map.get(&target).is_some_and(|instr| !is_payload(instr))
}

fn resolve_target(pc: usize, rel: i32, insns_len: usize) -> ZydraResult<usize> {
    let target = pc as i64 + i64::from(rel);
    if target < 0 || (target as usize) >= insns_len {
        return Err(ZydraError::Format(format!(
            "branch target {target} (from pc {pc} + {rel}) out of bounds (insns_len={insns_len})"
        )));
    }
    Ok(target as usize)
}

fn check_branches(
    pc: usize,
    instr: &Instruction,
    pc_map: &BTreeMap<usize, &Instruction>,
    insns_len: usize,
) -> ZydraResult<()> {
    use Instruction::*;
    match instr {
        Goto { offset } | Goto16 { offset } | Goto32 { offset } => {
            let target = resolve_target(pc, *offset, insns_len)?;
            if !is_executable_boundary(pc_map, target) {
                return Err(ZydraError::Format(format!(
                    "goto target {target} at pc {pc} does not land on an executable instruction"
                )));
            }
        }
        IfEq { offset, .. }
        | IfNe { offset, .. }
        | IfLt { offset, .. }
        | IfGe { offset, .. }
        | IfGt { offset, .. }
        | IfLe { offset, .. }
        | IfEqz { offset, .. }
        | IfNez { offset, .. }
        | IfLtz { offset, .. }
        | IfGez { offset, .. }
        | IfGtz { offset, .. }
        | IfLez { offset, .. } => {
            let target = resolve_target(pc, i32::from(*offset), insns_len)?;
            if !is_executable_boundary(pc_map, target) {
                return Err(ZydraError::Format(format!(
                    "conditional branch target {target} at pc {pc} does not land on an executable instruction"
                )));
            }
        }
        PackedSwitch { offset, .. } => {
            let target = resolve_target(pc, *offset, insns_len)?;
            match pc_map.get(&target) {
                Some(PackedSwitchPayload { targets, .. }) => {
                    for &case_rel in targets {
                        let case_target = resolve_target(pc, case_rel, insns_len)?;
                        if !is_executable_boundary(pc_map, case_target) {
                            return Err(ZydraError::Format(format!(
                                "packed-switch case target {case_target} at pc {pc} invalid"
                            )));
                        }
                    }
                }
                _ => {
                    return Err(ZydraError::Format(format!(
                        "packed-switch at pc {pc} points to {target}, which is not a PackedSwitchPayload"
                    )));
                }
            }
        }
        SparseSwitch { offset, .. } => {
            let target = resolve_target(pc, *offset, insns_len)?;
            match pc_map.get(&target) {
                Some(SparseSwitchPayload { targets, .. }) => {
                    for &case_rel in targets {
                        let case_target = resolve_target(pc, case_rel, insns_len)?;
                        if !is_executable_boundary(pc_map, case_target) {
                            return Err(ZydraError::Format(format!(
                                "sparse-switch case target {case_target} at pc {pc} invalid"
                            )));
                        }
                    }
                }
                _ => {
                    return Err(ZydraError::Format(format!(
                        "sparse-switch at pc {pc} points to {target}, which is not a SparseSwitchPayload"
                    )));
                }
            }
        }
        FillArrayData { offset, .. } => {
            let target = resolve_target(pc, *offset, insns_len)?;
            if !matches!(pc_map.get(&target), Some(FillArrayDataPayload { .. })) {
                return Err(ZydraError::Format(format!(
                    "fill-array-data at pc {pc} points to {target}, which is not a FillArrayDataPayload"
                )));
            }
        }
        _ => {}
    }
    Ok(())
}

fn check_dex_indices(pc: usize, instr: &Instruction, dex: &DexFile) -> ZydraResult<()> {
    use Instruction::*;
    match instr {
        ConstString { string_idx, .. } | ConstStringJumbo { string_idx, .. } => {
            if (*string_idx as usize) >= dex.strings.len() {
                return Err(ZydraError::Format(format!(
                    "string_idx {string_idx} out of bounds (strings={}) at pc {pc}",
                    dex.strings.len()
                )));
            }
        }
        ConstClass { type_idx, .. }
        | CheckCast { type_idx, .. }
        | InstanceOf { type_idx, .. }
        | NewInstance { type_idx, .. }
        | NewArray { type_idx, .. }
        | FilledNewArray { type_idx, .. }
        | FilledNewArrayRange { type_idx, .. } => {
            if usize::from(*type_idx) >= dex.type_ids.len() {
                return Err(ZydraError::Format(format!(
                    "type_idx {type_idx} out of bounds (types={}) at pc {pc}",
                    dex.type_ids.len()
                )));
            }
        }
        Iget { field_idx, .. }
        | IgetWide { field_idx, .. }
        | IgetObject { field_idx, .. }
        | IgetBoolean { field_idx, .. }
        | IgetByte { field_idx, .. }
        | IgetChar { field_idx, .. }
        | IgetShort { field_idx, .. }
        | Iput { field_idx, .. }
        | IputWide { field_idx, .. }
        | IputObject { field_idx, .. }
        | IputBoolean { field_idx, .. }
        | IputByte { field_idx, .. }
        | IputChar { field_idx, .. }
        | IputShort { field_idx, .. }
        | Sget { field_idx, .. }
        | SgetWide { field_idx, .. }
        | SgetObject { field_idx, .. }
        | SgetBoolean { field_idx, .. }
        | SgetByte { field_idx, .. }
        | SgetChar { field_idx, .. }
        | SgetShort { field_idx, .. }
        | Sput { field_idx, .. }
        | SputWide { field_idx, .. }
        | SputObject { field_idx, .. }
        | SputBoolean { field_idx, .. }
        | SputByte { field_idx, .. }
        | SputChar { field_idx, .. }
        | SputShort { field_idx, .. } => {
            if usize::from(*field_idx) >= dex.field_ids.len() {
                return Err(ZydraError::Format(format!(
                    "field_idx {field_idx} out of bounds (fields={}) at pc {pc}",
                    dex.field_ids.len()
                )));
            }
        }
        InvokeVirtual { method_idx, .. }
        | InvokeSuper { method_idx, .. }
        | InvokeDirect { method_idx, .. }
        | InvokeStatic { method_idx, .. }
        | InvokeInterface { method_idx, .. }
        | InvokeVirtualRange { method_idx, .. }
        | InvokeSuperRange { method_idx, .. }
        | InvokeDirectRange { method_idx, .. }
        | InvokeStaticRange { method_idx, .. }
        | InvokeInterfaceRange { method_idx, .. } => {
            if usize::from(*method_idx) >= dex.method_ids.len() {
                return Err(ZydraError::Format(format!(
                    "method_idx {method_idx} out of bounds (methods={}) at pc {pc}",
                    dex.method_ids.len()
                )));
            }
        }
        _ => {}
    }
    Ok(())
}
