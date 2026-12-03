//! Cranelift (`0.123`) ARM64 JIT and AOT compiler for Zydra's Dalvik/DEX VM.
//!
//! Translates hot numeric Dalvik bytecode methods and structured register IR into native
//! Apple Silicon machine code via:
//! - `cranelift-jit` for in-memory JIT execution (`fn(...) -> i32` and `fn(*mut i64) -> i64`)
//! - `cranelift-object` for install-time AOT `.o` object file emission and disk caching

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types, AbiParam, Block, InstBuilder, MemFlags, Signature};
use cranelift_codegen::isa::CallConv;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::verifier::verify_function;
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{default_libcall_names, FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use tracing::{debug, trace};
use zydra_abi::DexValue;
use zydra_types::{ZydraError, ZydraResult};

/// Integer binary arithmetic / bitwise operation in [`JitOp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntBinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Ushr,
}

/// Signed integer comparison predicate for conditional branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpCond {
    Eq,
    Ne,
    Lt,
    Ge,
    Gt,
    Le,
}

impl CmpCond {
    fn to_intcc(self) -> IntCC {
        match self {
            Self::Eq => IntCC::Equal,
            Self::Ne => IntCC::NotEqual,
            Self::Lt => IntCC::SignedLessThan,
            Self::Ge => IntCC::SignedGreaterThanOrEqual,
            Self::Gt => IntCC::SignedGreaterThan,
            Self::Le => IntCC::SignedLessThanOrEqual,
        }
    }
}

/// Structured numeric Dalvik register IR instruction lowered directly into Cranelift SSA IR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JitOp {
    Nop,
    Move { dst: u16, src: u16 },
    ConstI32 { dst: u16, imm: i32 },
    NegI32 { dst: u16, src: u16 },
    BinOpI32 { op: IntBinOp, dst: u16, lhs: u16, rhs: u16 },
    BinOpImmI32 { op: IntBinOp, dst: u16, lhs: u16, imm: i32 },
    RSubImmI32 { dst: u16, lhs: u16, imm: i32 },
    Goto { target: usize },
    BranchCmp { cond: CmpCond, lhs: u16, rhs: u16, target: usize },
    BranchZero { cond: CmpCond, reg: u16, target: usize },
    Return { reg: u16 },
    ReturnVoid,
}

/// Numeric Dalvik register-IR function ready for Cranelift JIT or AOT compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JitMethodIr {
    pub name: String,
    pub registers_size: u16,
    pub ins_size: u16,
    pub ops: Vec<JitOp>,
}

impl JitMethodIr {
    pub fn new(
        name: impl Into<String>,
        registers_size: u16,
        ins_size: u16,
        ops: Vec<JitOp>,
    ) -> Self {
        Self {
            name: name.into(),
            registers_size,
            ins_size,
            ops,
        }
    }

    /// Decode a numeric Dalvik bytecode `insns: &[u16]` slice into [`JitMethodIr`].
    ///
    /// Returns [`ZydraError::Format`] if the bytecode contains instructions outside the
    /// numeric/branch JIT subset (e.g. object allocations or method invokes), allowing callers
    /// to keep such methods in the interpreter.
    pub fn from_dalvik_bytecode(
        name: impl Into<String>,
        registers_size: u16,
        ins_size: u16,
        insns: &[u16],
    ) -> ZydraResult<Self> {
        // Pass 1: decode instructions recording code-unit PC -> op index mapping.
        #[derive(Debug)]
        enum RawOp {
            Ready(JitOp),
            GotoPc(usize),
            BranchCmpPc(CmpCond, u16, u16, usize),
            BranchZeroPc(CmpCond, u16, usize),
        }

        let mut pc_to_op: HashMap<usize, usize> = HashMap::new();
        let mut raw_ops: Vec<RawOp> = Vec::new();
        let mut pc = 0usize;

        while pc < insns.len() {
            let op_index = raw_ops.len();
            pc_to_op.insert(pc, op_index);
            let u0 = insns[pc];
            let opcode = (u0 & 0xff) as u8;

            match opcode {
                0x00 => {
                    raw_ops.push(RawOp::Ready(JitOp::Nop));
                    pc += 1;
                }
                0x01 => {
                    let va = (u0 >> 8) & 0x0f;
                    let vb = (u0 >> 12) & 0x0f;
                    raw_ops.push(RawOp::Ready(JitOp::Move { dst: va, src: vb }));
                    pc += 1;
                }
                0x02 => {
                    let va = (u0 >> 8) & 0xff;
                    let vb = fetch(insns, pc + 1)?;
                    raw_ops.push(RawOp::Ready(JitOp::Move { dst: va, src: vb }));
                    pc += 2;
                }
                0x0e => {
                    raw_ops.push(RawOp::Ready(JitOp::ReturnVoid));
                    pc += 1;
                }
                0x0f => {
                    let vaa = (u0 >> 8) & 0xff;
                    raw_ops.push(RawOp::Ready(JitOp::Return { reg: vaa }));
                    pc += 1;
                }
                0x12 => {
                    let va = (u0 >> 8) & 0x0f;
                    let raw = ((u0 >> 12) & 0x0f) as i32;
                    let imm = (raw << 28) >> 28;
                    raw_ops.push(RawOp::Ready(JitOp::ConstI32 { dst: va, imm }));
                    pc += 1;
                }
                0x13 => {
                    let vaa = (u0 >> 8) & 0xff;
                    let imm = (fetch(insns, pc + 1)? as i16) as i32;
                    raw_ops.push(RawOp::Ready(JitOp::ConstI32 { dst: vaa, imm }));
                    pc += 2;
                }
                0x14 => {
                    let vaa = (u0 >> 8) & 0xff;
                    let lo = u32::from(fetch(insns, pc + 1)?);
                    let hi = u32::from(fetch(insns, pc + 2)?);
                    let imm = ((hi << 16) | lo) as i32;
                    raw_ops.push(RawOp::Ready(JitOp::ConstI32 { dst: vaa, imm }));
                    pc += 3;
                }
                0x15 => {
                    let vaa = (u0 >> 8) & 0xff;
                    let hi = u32::from(fetch(insns, pc + 1)?);
                    raw_ops.push(RawOp::Ready(JitOp::ConstI32 {
                        dst: vaa,
                        imm: (hi << 16) as i32,
                    }));
                    pc += 2;
                }
                0x28 => {
                    let off = ((u0 >> 8) as u8 as i8) as isize;
                    let target = checked_target(pc, off, insns.len())?;
                    raw_ops.push(RawOp::GotoPc(target));
                    pc += 1;
                }
                0x29 => {
                    let off = (fetch(insns, pc + 1)? as i16) as isize;
                    let target = checked_target(pc, off, insns.len())?;
                    raw_ops.push(RawOp::GotoPc(target));
                    pc += 2;
                }
                0x2a => {
                    let lo = u32::from(fetch(insns, pc + 1)?);
                    let hi = u32::from(fetch(insns, pc + 2)?);
                    let off = (((hi << 16) | lo) as i32) as isize;
                    let target = checked_target(pc, off, insns.len())?;
                    raw_ops.push(RawOp::GotoPc(target));
                    pc += 3;
                }
                0x32..=0x37 => {
                    let va = (u0 >> 8) & 0x0f;
                    let vb = (u0 >> 12) & 0x0f;
                    let off = (fetch(insns, pc + 1)? as i16) as isize;
                    let target = checked_target(pc, off, insns.len())?;
                    let cond = decode_cmp_cond(opcode - 0x32)?;
                    raw_ops.push(RawOp::BranchCmpPc(cond, va, vb, target));
                    pc += 2;
                }
                0x38..=0x3d => {
                    let vaa = (u0 >> 8) & 0xff;
                    let off = (fetch(insns, pc + 1)? as i16) as isize;
                    let target = checked_target(pc, off, insns.len())?;
                    let cond = decode_cmp_cond(opcode - 0x38)?;
                    raw_ops.push(RawOp::BranchZeroPc(cond, vaa, target));
                    pc += 2;
                }
                0x7b => {
                    let va = (u0 >> 8) & 0x0f;
                    let vb = (u0 >> 12) & 0x0f;
                    raw_ops.push(RawOp::Ready(JitOp::NegI32 { dst: va, src: vb }));
                    pc += 1;
                }
                0x90..=0x9a => {
                    let vaa = (u0 >> 8) & 0xff;
                    let u1 = fetch(insns, pc + 1)?;
                    let vbb = u1 & 0xff;
                    let vcc = (u1 >> 8) & 0xff;
                    let op = decode_binop(opcode - 0x90)?;
                    raw_ops.push(RawOp::Ready(JitOp::BinOpI32 {
                        op,
                        dst: vaa,
                        lhs: vbb,
                        rhs: vcc,
                    }));
                    pc += 2;
                }
                0xb0..=0xba => {
                    let va = (u0 >> 8) & 0x0f;
                    let vb = (u0 >> 12) & 0x0f;
                    let op = decode_binop(opcode - 0xb0)?;
                    raw_ops.push(RawOp::Ready(JitOp::BinOpI32 {
                        op,
                        dst: va,
                        lhs: va,
                        rhs: vb,
                    }));
                    pc += 1;
                }
                0xd0..=0xd7 => {
                    let va = (u0 >> 8) & 0x0f;
                    let vb = (u0 >> 12) & 0x0f;
                    let lit = (fetch(insns, pc + 1)? as i16) as i32;
                    let sub = opcode - 0xd0;
                    let jit_op = if sub == 1 {
                        JitOp::RSubImmI32 {
                            dst: va,
                            lhs: vb,
                            imm: lit,
                        }
                    } else {
                        JitOp::BinOpImmI32 {
                            op: decode_binop(sub)?,
                            dst: va,
                            lhs: vb,
                            imm: lit,
                        }
                    };
                    raw_ops.push(RawOp::Ready(jit_op));
                    pc += 2;
                }
                0xd8..=0xe2 => {
                    let vaa = (u0 >> 8) & 0xff;
                    let u1 = fetch(insns, pc + 1)?;
                    let vbb = u1 & 0xff;
                    let lit = ((u1 >> 8) as u8 as i8) as i32;
                    let sub = opcode - 0xd8;
                    let jit_op = if sub == 1 {
                        JitOp::RSubImmI32 {
                            dst: vaa,
                            lhs: vbb,
                            imm: lit,
                        }
                    } else {
                        JitOp::BinOpImmI32 {
                            op: decode_binop(sub)?,
                            dst: vaa,
                            lhs: vbb,
                            imm: lit,
                        }
                    };
                    raw_ops.push(RawOp::Ready(jit_op));
                    pc += 2;
                }
                other => {
                    return Err(ZydraError::Format(format!(
                        "Dalvik opcode 0x{other:02x} at pc={pc} is not in numeric JIT subset"
                    )));
                }
            }
        }

        // Pass 2: resolve PC branch targets to `ops` indices.
        let mut ops = Vec::with_capacity(raw_ops.len());
        for raw in raw_ops {
            let resolved = match raw {
                RawOp::Ready(op) => op,
                RawOp::GotoPc(target_pc) => {
                    let target = *pc_to_op.get(&target_pc).ok_or_else(|| {
                        ZydraError::Format(format!(
                            "goto target pc={target_pc} does not align to instruction boundary"
                        ))
                    })?;
                    JitOp::Goto { target }
                }
                RawOp::BranchCmpPc(cond, lhs, rhs, target_pc) => {
                    let target = *pc_to_op.get(&target_pc).ok_or_else(|| {
                        ZydraError::Format(format!(
                            "branch target pc={target_pc} does not align to instruction boundary"
                        ))
                    })?;
                    JitOp::BranchCmp {
                        cond,
                        lhs,
                        rhs,
                        target,
                    }
                }
                RawOp::BranchZeroPc(cond, reg, target_pc) => {
                    let target = *pc_to_op.get(&target_pc).ok_or_else(|| {
                        ZydraError::Format(format!(
                            "branch-zero target pc={target_pc} does not align to instruction boundary"
                        ))
                    })?;
                    JitOp::BranchZero { cond, reg, target }
                }
            };
            ops.push(resolved);
        }

        Ok(Self {
            name: name.into(),
            registers_size,
            ins_size,
            ops,
        })
    }
}

/// Native calling convention emitted by [`CraneliftJitEngine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JitAbi {
    /// Direct C-ABI `extern "C" fn(i32, ...) -> i32` (0..=4 `i32` parameters).
    DirectI32 { param_count: usize },
    /// Uniform register-frame ABI `extern "C" fn(*mut i64) -> i64` supporting any arity.
    RegisterFrame,
}

#[derive(Debug, Clone)]
struct CompiledEntry {
    func_id: FuncId,
    abi: JitAbi,
    registers_size: u16,
    ins_size: u16,
}

/// Native ARM64 Cranelift (`0.123`) JIT compiler and AOT object emitter.
pub struct CraneliftJitEngine {
    module: JITModule,
    ctx: Context,
    fb_ctx: FunctionBuilderContext,
    compiled: HashMap<String, CompiledEntry>,
}

impl CraneliftJitEngine {
    /// Initialize a native host Cranelift JIT engine (ARM64 on Apple Silicon).
    pub fn new() -> ZydraResult<Self> {
        let builder = JITBuilder::with_flags(&[("opt_level", "speed")], default_libcall_names())
            .map_err(|e| ZydraError::Internal(format!("Cranelift JITBuilder init failed: {e}")))?;
        let module = JITModule::new(builder);
        let ctx = module.make_context();
        Ok(Self {
            module,
            ctx,
            fb_ctx: FunctionBuilderContext::new(),
            compiled: HashMap::new(),
        })
    }

    pub fn compiled_count(&self) -> usize {
        self.compiled.len()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.compiled.contains_key(name)
    }

    /// Return the finalized executable machine-code address of a JIT-compiled function.
    pub fn get_fn_ptr(&self, name: &str) -> Option<*const u8> {
        self.compiled
            .get(name)
            .map(|entry| self.module.get_finalized_function(entry.func_id))
    }

    /// Compile a [`JitMethodIr`] into an executable native `extern "C" fn(i32, ...) -> i32`.
    pub fn compile_direct_i32(&mut self, ir: &JitMethodIr) -> ZydraResult<String> {
        let param_count = usize::from(ir.ins_size);
        if param_count > 4 {
            return Err(ZydraError::Usage(format!(
                "DirectI32 ABI supports at most 4 parameters (got {param_count}); use RegisterFrame"
            )));
        }
        self.compile_internal(ir, JitAbi::DirectI32 { param_count })
    }

    /// Compile a [`JitMethodIr`] into an executable native `extern "C" fn(*mut i64) -> i64`.
    pub fn compile_register_frame(&mut self, ir: &JitMethodIr) -> ZydraResult<String> {
        self.compile_internal(ir, JitAbi::RegisterFrame)
    }

    /// Decode raw Dalvik bytecode and JIT-compile to `extern "C" fn(i32, ...) -> i32`.
    pub fn compile_dalvik_direct_i32(
        &mut self,
        name: &str,
        registers_size: u16,
        ins_size: u16,
        insns: &[u16],
    ) -> ZydraResult<String> {
        let ir = JitMethodIr::from_dalvik_bytecode(name, registers_size, ins_size, insns)?;
        self.compile_direct_i32(&ir)
    }

    /// Decode raw Dalvik bytecode and JIT-compile to `extern "C" fn(*mut i64) -> i64`.
    pub fn compile_dalvik_register_frame(
        &mut self,
        name: &str,
        registers_size: u16,
        ins_size: u16,
        insns: &[u16],
    ) -> ZydraResult<String> {
        let ir = JitMethodIr::from_dalvik_bytecode(name, registers_size, ins_size, insns)?;
        self.compile_register_frame(&ir)
    }

    fn compile_internal(&mut self, ir: &JitMethodIr, abi: JitAbi) -> ZydraResult<String> {
        let pointer_ty = self.module.target_config().pointer_type();
        let default_cc = self.module.isa().default_call_conv();
        let sig = build_signature(abi, pointer_ty, default_cc);

        let symbol_name = ir.name.clone();
        let func_id = self
            .module
            .declare_function(&symbol_name, Linkage::Export, &sig)
            .map_err(|e| ZydraError::Internal(format!("declare_function '{symbol_name}': {e}")))?;

        self.ctx.func.signature = sig;
        lower_ir_to_cranelift(
            ir,
            abi,
            pointer_ty,
            &mut self.ctx.func,
            &mut self.fb_ctx,
        )?;

        if let Err(errors) = verify_function(&self.ctx.func, self.module.isa()) {
            self.module.clear_context(&mut self.ctx);
            return Err(ZydraError::Internal(format!(
                "Cranelift IR verification failed for '{symbol_name}': {errors}"
            )));
        }

        self.module
            .define_function(func_id, &mut self.ctx)
            .map_err(|e| {
                self.module.clear_context(&mut self.ctx);
                ZydraError::Internal(format!("define_function '{symbol_name}': {e}"))
            })?;
        self.module.clear_context(&mut self.ctx);

        self.module.finalize_definitions().map_err(|e| {
            ZydraError::Internal(format!("finalize_definitions '{symbol_name}': {e}"))
        })?;

        debug!(name = %symbol_name, ?abi, ops = ir.ops.len(), "JIT-compiled native ARM64 method");
        self.compiled.insert(
            symbol_name.clone(),
            CompiledEntry {
                func_id,
                abi,
                registers_size: ir.registers_size,
                ins_size: ir.ins_size,
            },
        );
        Ok(symbol_name)
    }

    pub fn call_i32_0(&self, name: &str) -> ZydraResult<i32> {
        let entry = self.require_direct(name, 0)?;
        let ptr = self.module.get_finalized_function(entry.func_id);
        // SAFETY: Signature was compiled with DirectI32 { param_count: 0 } and finalized by `self.module`.
        let func: unsafe extern "C" fn() -> i32 = unsafe { std::mem::transmute(ptr) };
        Ok(unsafe { func() })
    }

    pub fn call_i32_1(&self, name: &str, a0: i32) -> ZydraResult<i32> {
        let entry = self.require_direct(name, 1)?;
        let ptr = self.module.get_finalized_function(entry.func_id);
        // SAFETY: Signature was compiled with DirectI32 { param_count: 1 } and finalized by `self.module`.
        let func: unsafe extern "C" fn(i32) -> i32 = unsafe { std::mem::transmute(ptr) };
        Ok(unsafe { func(a0) })
    }

    pub fn call_i32_2(&self, name: &str, a0: i32, a1: i32) -> ZydraResult<i32> {
        let entry = self.require_direct(name, 2)?;
        let ptr = self.module.get_finalized_function(entry.func_id);
        // SAFETY: Signature was compiled with DirectI32 { param_count: 2 } and finalized by `self.module`.
        let func: unsafe extern "C" fn(i32, i32) -> i32 = unsafe { std::mem::transmute(ptr) };
        Ok(unsafe { func(a0, a1) })
    }

    pub fn call_i32_3(&self, name: &str, a0: i32, a1: i32, a2: i32) -> ZydraResult<i32> {
        let entry = self.require_direct(name, 3)?;
        let ptr = self.module.get_finalized_function(entry.func_id);
        // SAFETY: Signature was compiled with DirectI32 { param_count: 3 } and finalized by `self.module`.
        let func: unsafe extern "C" fn(i32, i32, i32) -> i32 = unsafe { std::mem::transmute(ptr) };
        Ok(unsafe { func(a0, a1, a2) })
    }

    pub fn call_i32_4(&self, name: &str, a0: i32, a1: i32, a2: i32, a3: i32) -> ZydraResult<i32> {
        let entry = self.require_direct(name, 4)?;
        let ptr = self.module.get_finalized_function(entry.func_id);
        // SAFETY: Signature was compiled with DirectI32 { param_count: 4 } and finalized by `self.module`.
        let func: unsafe extern "C" fn(i32, i32, i32, i32) -> i32 =
            unsafe { std::mem::transmute(ptr) };
        Ok(unsafe { func(a0, a1, a2, a3) })
    }

    /// Execute a `RegisterFrame`-compiled native function with the caller's register slice.
    pub fn call_register_frame(&self, name: &str, regs: &mut [i64]) -> ZydraResult<i64> {
        let entry = self
            .compiled
            .get(name)
            .ok_or_else(|| ZydraError::NotFound(format!("JIT function '{name}' not found")))?;
        if entry.abi != JitAbi::RegisterFrame {
            return Err(ZydraError::Usage(format!(
                "JIT function '{name}' was compiled with {:?}, not RegisterFrame",
                entry.abi
            )));
        }
        let min_len = usize::from(entry.registers_size).max(usize::from(entry.ins_size));
        if regs.len() < min_len {
            return Err(ZydraError::Usage(format!(
                "register buffer too small for '{name}': got {}, need at least {min_len}",
                regs.len()
            )));
        }
        let ptr = self.module.get_finalized_function(entry.func_id);
        // SAFETY: Signature is `extern "C" fn(*mut i64) -> i64`, `regs` has >= `registers_size` slots.
        let func: unsafe extern "C" fn(*mut i64) -> i64 = unsafe { std::mem::transmute(ptr) };
        Ok(unsafe { func(regs.as_mut_ptr()) })
    }

    /// Convenience bridge executing a JIT-compiled function from [`DexValue`] arguments.
    pub fn call_dex_values(&self, name: &str, args: &[DexValue]) -> ZydraResult<DexValue> {
        let entry = self
            .compiled
            .get(name)
            .ok_or_else(|| ZydraError::NotFound(format!("JIT function '{name}' not found")))?;
        match entry.abi {
            JitAbi::DirectI32 { param_count } => {
                if args.len() != param_count {
                    return Err(ZydraError::Usage(format!(
                        "JIT function '{name}' expects {param_count} args, got {}",
                        args.len()
                    )));
                }
                let ints: Vec<i32> = args
                    .iter()
                    .map(|v| {
                        v.as_i32().ok_or_else(|| {
                            ZydraError::Runtime(format!("non-integer arg for JIT: {v:?}"))
                        })
                    })
                    .collect::<ZydraResult<_>>()?;
                let r = match param_count {
                    0 => self.call_i32_0(name)?,
                    1 => self.call_i32_1(name, ints[0])?,
                    2 => self.call_i32_2(name, ints[0], ints[1])?,
                    3 => self.call_i32_3(name, ints[0], ints[1], ints[2])?,
                    4 => self.call_i32_4(name, ints[0], ints[1], ints[2], ints[3])?,
                    _ => unreachable!(),
                };
                Ok(DexValue::Int(r))
            }
            JitAbi::RegisterFrame => {
                let reg_count = usize::from(entry.registers_size)
                    .max(usize::from(entry.ins_size))
                    .max(args.len())
                    .max(1);
                let ins_count = usize::from(entry.ins_size);
                let arg_base = reg_count.saturating_sub(ins_count.max(args.len()));
                let mut regs = vec![0i64; reg_count];
                for (i, v) in args.iter().enumerate() {
                    let n = v.as_i32().ok_or_else(|| {
                        ZydraError::Runtime(format!("non-integer arg for JIT: {v:?}"))
                    })?;
                    regs[arg_base + i] = i64::from(n);
                }
                let r = self.call_register_frame(name, &mut regs)?;
                Ok(DexValue::Int(r as i32))
            }
        }
    }

    fn require_direct(&self, name: &str, expected_params: usize) -> ZydraResult<&CompiledEntry> {
        let entry = self
            .compiled
            .get(name)
            .ok_or_else(|| ZydraError::NotFound(format!("JIT function '{name}' not found")))?;
        if entry.abi
            != (JitAbi::DirectI32 {
                param_count: expected_params,
            })
        {
            return Err(ZydraError::Usage(format!(
                "JIT function '{name}' ABI mismatch: compiled with {:?}, invoked with {expected_params} i32 params",
                entry.abi
            )));
        }
        Ok(entry)
    }

    /// Compile one or more [`JitMethodIr`] functions ahead-of-time into relocatable native
    /// object file bytes (`.o`, Mach-O on Apple Silicon macOS) via `cranelift-object`.
    pub fn compile_aot_object(
        module_name: &str,
        methods: &[(JitMethodIr, JitAbi)],
    ) -> ZydraResult<Vec<u8>> {
        let mut flag_builder = settings::builder();
        flag_builder
            .set("opt_level", "speed")
            .map_err(|e| ZydraError::Internal(format!("cranelift flag opt_level: {e}")))?;
        flag_builder
            .set("is_pic", "true")
            .map_err(|e| ZydraError::Internal(format!("cranelift flag is_pic: {e}")))?;

        let isa_builder = cranelift_native::builder()
            .map_err(|msg| ZydraError::Internal(format!("host target ISA unsupported: {msg}")))?;
        let isa = isa_builder
            .finish(settings::Flags::new(flag_builder))
            .map_err(|e| ZydraError::Internal(format!("ISA finish failed: {e}")))?;

        let obj_builder = ObjectBuilder::new(isa, module_name, default_libcall_names())
            .map_err(|e| ZydraError::Internal(format!("ObjectBuilder init failed: {e}")))?;
        let mut obj_module = ObjectModule::new(obj_builder);
        let mut ctx = obj_module.make_context();
        let mut fb_ctx = FunctionBuilderContext::new();
        let pointer_ty = obj_module.target_config().pointer_type();
        let default_cc = obj_module.isa().default_call_conv();

        for (ir, abi) in methods {
            let sig = build_signature(*abi, pointer_ty, default_cc);
            let func_id = obj_module
                .declare_function(&ir.name, Linkage::Export, &sig)
                .map_err(|e| ZydraError::Internal(format!("AOT declare '{}': {e}", ir.name)))?;
            ctx.func.signature = sig;
            lower_ir_to_cranelift(ir, *abi, pointer_ty, &mut ctx.func, &mut fb_ctx)?;
            verify_function(&ctx.func, obj_module.isa()).map_err(|e| {
                ZydraError::Internal(format!("AOT verify '{}' failed: {e}", ir.name))
            })?;
            obj_module
                .define_function(func_id, &mut ctx)
                .map_err(|e| ZydraError::Internal(format!("AOT define '{}': {e}", ir.name)))?;
            obj_module.clear_context(&mut ctx);
        }

        let product = obj_module.finish();
        let bytes = product
            .emit()
            .map_err(|e| ZydraError::Internal(format!("AOT object emit failed: {e}")))?;
        debug!(module_name, methods = methods.len(), bytes = bytes.len(), "emitted AOT object file");
        Ok(bytes)
    }

    /// Compile methods to an AOT `.o` file and persist it to disk for install-time caching.
    pub fn write_aot_object_file(
        module_name: &str,
        methods: &[(JitMethodIr, JitAbi)],
        path: &Path,
    ) -> ZydraResult<usize> {
        let bytes = Self::compile_aot_object(module_name, methods)?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(path, &bytes)?;
        Ok(bytes.len())
    }
}

fn build_signature(abi: JitAbi, pointer_ty: types::Type, call_conv: CallConv) -> Signature {
    let mut sig = Signature::new(call_conv);
    match abi {
        JitAbi::DirectI32 { param_count } => {
            for _ in 0..param_count {
                sig.params.push(AbiParam::new(types::I32));
            }
            sig.returns.push(AbiParam::new(types::I32));
        }
        JitAbi::RegisterFrame => {
            sig.params.push(AbiParam::new(pointer_ty));
            sig.returns.push(AbiParam::new(types::I64));
        }
    }
    sig
}

fn lower_ir_to_cranelift(
    ir: &JitMethodIr,
    abi: JitAbi,
    _pointer_ty: types::Type,
    func: &mut cranelift_codegen::ir::Function,
    fb_ctx: &mut FunctionBuilderContext,
) -> ZydraResult<()> {
    let reg_count = usize::from(ir.registers_size)
        .max(usize::from(ir.ins_size))
        .max(1);

    // Validate register indices and branch targets before lowering.
    for (idx, op) in ir.ops.iter().enumerate() {
        validate_op(idx, op, reg_count, ir.ops.len())?;
    }

    let mut builder = FunctionBuilder::new(func, fb_ctx);

    // Identify basic block leaders.
    let mut leaders: BTreeSet<usize> = BTreeSet::new();
    if !ir.ops.is_empty() {
        leaders.insert(0);
    }
    for (idx, op) in ir.ops.iter().enumerate() {
        match *op {
            JitOp::Goto { target } => {
                leaders.insert(target);
                if idx + 1 < ir.ops.len() {
                    leaders.insert(idx + 1);
                }
            }
            JitOp::BranchCmp { target, .. } | JitOp::BranchZero { target, .. } => {
                leaders.insert(target);
                if idx + 1 < ir.ops.len() {
                    leaders.insert(idx + 1);
                }
            }
            JitOp::Return { .. } | JitOp::ReturnVoid => {
                if idx + 1 < ir.ops.len() {
                    leaders.insert(idx + 1);
                }
            }
            _ => {}
        }
    }

    // Entry block initializes all Dalvik virtual registers to establish SSA dominance.
    let entry_block = builder.create_block();
    builder.append_block_params_for_function_params(entry_block);
    builder.switch_to_block(entry_block);

    let mut vars: Vec<Variable> = Vec::with_capacity(reg_count);
    let zero_i32 = builder.ins().iconst(types::I32, 0);
    for _ in 0..reg_count {
        let var = builder.declare_var(types::I32);
        builder.def_var(var, zero_i32);
        vars.push(var);
    }

    let ins_count = usize::from(ir.ins_size);
    let arg_base = reg_count.saturating_sub(ins_count);
    match abi {
        JitAbi::DirectI32 { param_count } => {
            let params: Vec<_> = builder.block_params(entry_block).to_vec();
            for (i, param_val) in params.into_iter().take(param_count).enumerate() {
                builder.def_var(vars[arg_base + i], param_val);
            }
        }
        JitAbi::RegisterFrame => {
            let regs_ptr = builder.block_params(entry_block)[0];
            // Load incoming registers from the caller-provided `*mut i64` array.
            for r in 0..reg_count {
                let byte_off = (r * 8) as i32;
                let wide = builder
                    .ins()
                    .load(types::I64, MemFlags::trusted(), regs_ptr, byte_off);
                let narrow = builder.ins().ireduce(types::I32, wide);
                builder.def_var(vars[r], narrow);
            }
        }
    }

    if ir.ops.is_empty() {
        emit_return_zero(&mut builder, abi);
        builder.seal_all_blocks();
        builder.finalize();
        return Ok(());
    }

    let mut block_map: BTreeMap<usize, Block> = BTreeMap::new();
    for &leader in &leaders {
        block_map.insert(leader, builder.create_block());
    }
    let fallthrough_exit = builder.create_block();

    builder.ins().jump(block_map[&0], &[]);
    let mut terminated = true;

    for (idx, op) in ir.ops.iter().enumerate() {
        if let Some(&blk) = block_map.get(&idx) {
            if !terminated {
                builder.ins().jump(blk, &[]);
            }
            builder.switch_to_block(blk);
            terminated = false;
        }
        if terminated {
            continue;
        }
        trace!(idx, ?op, "lowering JitOp to Cranelift IR");

        match *op {
            JitOp::Nop => {}
            JitOp::Move { dst, src } => {
                let v = builder.use_var(vars[usize::from(src)]);
                builder.def_var(vars[usize::from(dst)], v);
            }
            JitOp::ConstI32 { dst, imm } => {
                let v = builder.ins().iconst(types::I32, i64::from(imm));
                builder.def_var(vars[usize::from(dst)], v);
            }
            JitOp::NegI32 { dst, src } => {
                let a = builder.use_var(vars[usize::from(src)]);
                let res = builder.ins().ineg(a);
                builder.def_var(vars[usize::from(dst)], res);
            }
            JitOp::BinOpI32 { op, dst, lhs, rhs } => {
                let a = builder.use_var(vars[usize::from(lhs)]);
                let b = builder.use_var(vars[usize::from(rhs)]);
                let res = emit_binop(&mut builder, op, a, b);
                builder.def_var(vars[usize::from(dst)], res);
            }
            JitOp::BinOpImmI32 { op, dst, lhs, imm } => {
                let a = builder.use_var(vars[usize::from(lhs)]);
                let b = builder.ins().iconst(types::I32, i64::from(imm));
                let res = emit_binop(&mut builder, op, a, b);
                builder.def_var(vars[usize::from(dst)], res);
            }
            JitOp::RSubImmI32 { dst, lhs, imm } => {
                let a = builder.use_var(vars[usize::from(lhs)]);
                let c = builder.ins().iconst(types::I32, i64::from(imm));
                let res = builder.ins().isub(c, a);
                builder.def_var(vars[usize::from(dst)], res);
            }
            JitOp::Goto { target } => {
                builder.ins().jump(block_map[&target], &[]);
                terminated = true;
            }
            JitOp::BranchCmp {
                cond,
                lhs,
                rhs,
                target,
            } => {
                let a = builder.use_var(vars[usize::from(lhs)]);
                let b = builder.use_var(vars[usize::from(rhs)]);
                let cmp = builder.ins().icmp(cond.to_intcc(), a, b);
                let next_blk = block_map
                    .get(&(idx + 1))
                    .copied()
                    .unwrap_or(fallthrough_exit);
                builder
                    .ins()
                    .brif(cmp, block_map[&target], &[], next_blk, &[]);
                terminated = true;
            }
            JitOp::BranchZero { cond, reg, target } => {
                let a = builder.use_var(vars[usize::from(reg)]);
                let zero = builder.ins().iconst(types::I32, 0);
                let cmp = builder.ins().icmp(cond.to_intcc(), a, zero);
                let next_blk = block_map
                    .get(&(idx + 1))
                    .copied()
                    .unwrap_or(fallthrough_exit);
                builder
                    .ins()
                    .brif(cmp, block_map[&target], &[], next_blk, &[]);
                terminated = true;
            }
            JitOp::Return { reg } => {
                let val = builder.use_var(vars[usize::from(reg)]);
                match abi {
                    JitAbi::DirectI32 { .. } => {
                        builder.ins().return_(&[val]);
                    }
                    JitAbi::RegisterFrame => {
                        let wide = builder.ins().sextend(types::I64, val);
                        builder.ins().return_(&[wide]);
                    }
                }
                terminated = true;
            }
            JitOp::ReturnVoid => {
                emit_return_zero(&mut builder, abi);
                terminated = true;
            }
        }
    }

    if !terminated {
        builder.ins().jump(fallthrough_exit, &[]);
    }
    builder.switch_to_block(fallthrough_exit);
    emit_return_zero(&mut builder, abi);

    builder.seal_all_blocks();
    builder.finalize();
    Ok(())
}

fn emit_return_zero(builder: &mut FunctionBuilder<'_>, abi: JitAbi) {
    match abi {
        JitAbi::DirectI32 { .. } => {
            let z = builder.ins().iconst(types::I32, 0);
            builder.ins().return_(&[z]);
        }
        JitAbi::RegisterFrame => {
            let z = builder.ins().iconst(types::I64, 0);
            builder.ins().return_(&[z]);
        }
    }
}

fn emit_binop(
    builder: &mut FunctionBuilder<'_>,
    op: IntBinOp,
    a: cranelift_codegen::ir::Value,
    b: cranelift_codegen::ir::Value,
) -> cranelift_codegen::ir::Value {
    match op {
        IntBinOp::Add => builder.ins().iadd(a, b),
        IntBinOp::Sub => builder.ins().isub(a, b),
        IntBinOp::Mul => builder.ins().imul(a, b),
        IntBinOp::Div => builder.ins().sdiv(a, b),
        IntBinOp::Rem => builder.ins().srem(a, b),
        IntBinOp::And => builder.ins().band(a, b),
        IntBinOp::Or => builder.ins().bor(a, b),
        IntBinOp::Xor => builder.ins().bxor(a, b),
        IntBinOp::Shl => builder.ins().ishl(a, b),
        IntBinOp::Shr => builder.ins().sshr(a, b),
        IntBinOp::Ushr => builder.ins().ushr(a, b),
    }
}

fn validate_op(idx: usize, op: &JitOp, reg_count: usize, ops_len: usize) -> ZydraResult<()> {
    let check_reg = |r: u16| -> ZydraResult<()> {
        if usize::from(r) >= reg_count {
            return Err(ZydraError::Format(format!(
                "JitOp[{idx}] register v{r} out of bounds (registers_size={reg_count})"
            )));
        }
        Ok(())
    };
    let check_target = |t: usize| -> ZydraResult<()> {
        if t >= ops_len {
            return Err(ZydraError::Format(format!(
                "JitOp[{idx}] branch target {t} out of bounds (ops_len={ops_len})"
            )));
        }
        Ok(())
    };

    match *op {
        JitOp::Nop | JitOp::ReturnVoid => Ok(()),
        JitOp::Move { dst, src } | JitOp::NegI32 { dst, src } => {
            check_reg(dst)?;
            check_reg(src)
        }
        JitOp::ConstI32 { dst, .. } => check_reg(dst),
        JitOp::BinOpI32 { dst, lhs, rhs, .. } => {
            check_reg(dst)?;
            check_reg(lhs)?;
            check_reg(rhs)
        }
        JitOp::BinOpImmI32 { dst, lhs, .. } | JitOp::RSubImmI32 { dst, lhs, .. } => {
            check_reg(dst)?;
            check_reg(lhs)
        }
        JitOp::Goto { target } => check_target(target),
        JitOp::BranchCmp {
            lhs, rhs, target, ..
        } => {
            check_reg(lhs)?;
            check_reg(rhs)?;
            check_target(target)
        }
        JitOp::BranchZero { reg, target, .. } => {
            check_reg(reg)?;
            check_target(target)
        }
        JitOp::Return { reg } => check_reg(reg),
    }
}

fn fetch(insns: &[u16], idx: usize) -> ZydraResult<u16> {
    insns
        .get(idx)
        .copied()
        .ok_or_else(|| ZydraError::Format(format!("truncated Dalvik bytecode at unit {idx}")))
}

fn checked_target(pc: usize, offset: isize, len: usize) -> ZydraResult<usize> {
    let target = (pc as isize) + offset;
    if target < 0 || (target as usize) >= len {
        return Err(ZydraError::Format(format!(
            "Dalvik branch target {target} out of bounds (pc={pc}, len={len})"
        )));
    }
    Ok(target as usize)
}

fn decode_cmp_cond(idx: u8) -> ZydraResult<CmpCond> {
    match idx {
        0 => Ok(CmpCond::Eq),
        1 => Ok(CmpCond::Ne),
        2 => Ok(CmpCond::Lt),
        3 => Ok(CmpCond::Ge),
        4 => Ok(CmpCond::Gt),
        5 => Ok(CmpCond::Le),
        _ => Err(ZydraError::Format(format!("invalid cmp cond index {idx}"))),
    }
}

fn decode_binop(idx: u8) -> ZydraResult<IntBinOp> {
    match idx {
        0 => Ok(IntBinOp::Add),
        1 => Ok(IntBinOp::Sub),
        2 => Ok(IntBinOp::Mul),
        3 => Ok(IntBinOp::Div),
        4 => Ok(IntBinOp::Rem),
        5 => Ok(IntBinOp::And),
        6 => Ok(IntBinOp::Or),
        7 => Ok(IntBinOp::Xor),
        8 => Ok(IntBinOp::Shl),
        9 => Ok(IntBinOp::Shr),
        10 => Ok(IntBinOp::Ushr),
        _ => Err(ZydraError::Format(format!("invalid binop index {idx}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op_11n(op: u8, va: u8, lit4: i8) -> u16 {
        u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from((lit4 as u8) & 0xf) << 12)
    }
    fn op_11x(op: u8, vaa: u8) -> u16 {
        u16::from(op) | (u16::from(vaa) << 8)
    }
    fn op_12x(op: u8, va: u8, vb: u8) -> u16 {
        u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from(vb & 0xf) << 12)
    }
    fn op_10t(op: u8, off: i8) -> u16 {
        u16::from(op) | (u16::from(off as u8) << 8)
    }
    fn op_22t(op: u8, va: u8, vb: u8, off: i16) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from(vb & 0xf) << 12),
            off as u16,
        ]
    }
    fn op_22b(op: u8, vaa: u8, vbb: u8, lit8: i8) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(vaa) << 8),
            u16::from(vbb) | (u16::from(lit8 as u8) << 8),
        ]
    }
    fn op_23x(op: u8, vaa: u8, vbb: u8, vcc: u8) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(vaa) << 8),
            u16::from(vbb) | (u16::from(vcc) << 8),
        ]
    }

    #[test]
    fn jit_compiles_and_executes_add_on_native_arm64() {
        let mut engine = CraneliftJitEngine::new().unwrap();
        let ir = JitMethodIr::new(
            "zydra_add",
            3,
            2, // incoming args in v1, v2
            vec![
                JitOp::BinOpI32 {
                    op: IntBinOp::Add,
                    dst: 0,
                    lhs: 1,
                    rhs: 2,
                },
                JitOp::Return { reg: 0 },
            ],
        );
        engine.compile_direct_i32(&ir).unwrap();
        assert_eq!(engine.call_i32_2("zydra_add", 17, 25).unwrap(), 42);
        assert_eq!(engine.call_i32_2("zydra_add", -100, 35).unwrap(), -65);
        assert_eq!(
            engine
                .call_dex_values("zydra_add", &[DexValue::Int(1000), DexValue::Int(234)])
                .unwrap(),
            DexValue::Int(1234)
        );
    }

    #[test]
    fn jit_compiles_dalvik_bytecode_factorial_and_sum_loops() {
        let mut engine = CraneliftJitEngine::new().unwrap();

        // Factorial in raw Dalvik bytecode:
        // registers_size = 3, ins_size = 1 -> n in v2
        // pc 0 (1u): const/4 v0, 1         ; acc = 1
        // pc 1 (1u): const/4 v1, 1         ; i = 1
        // pc 2 (2u): if-gt v1, v2, +6      ; if i > n -> pc 8 (return v0)
        // pc 4 (1u): mul-int/2addr v0, v1  ; acc *= i
        // pc 5 (2u): add-int/lit8 v1, v1, 1; i += 1
        // pc 7 (1u): goto -5               ; back to pc 2
        // pc 8 (1u): return v0
        let mut fact_insns = Vec::new();
        fact_insns.push(op_11n(0x12, 0, 1)); // pc 0
        fact_insns.push(op_11n(0x12, 1, 1)); // pc 1
        fact_insns.extend_from_slice(&op_22t(0x36, 1, 2, 6)); // pc 2..4 -> pc 8
        fact_insns.push(op_12x(0xb2, 0, 1)); // pc 4
        fact_insns.extend_from_slice(&op_22b(0xd8, 1, 1, 1)); // pc 5..7
        fact_insns.push(op_10t(0x28, -5)); // pc 7 -> pc 2
        fact_insns.push(op_11x(0x0f, 0)); // pc 8

        engine
            .compile_dalvik_direct_i32("dalvik_fact", 3, 1, &fact_insns)
            .unwrap();
        assert_eq!(engine.call_i32_1("dalvik_fact", 0).unwrap(), 1);
        assert_eq!(engine.call_i32_1("dalvik_fact", 1).unwrap(), 1);
        assert_eq!(engine.call_i32_1("dalvik_fact", 5).unwrap(), 120);
        assert_eq!(engine.call_i32_1("dalvik_fact", 10).unwrap(), 3_628_800);

        // Sum 1..=n via RegisterFrame ABI (`fn(*mut i64) -> i64`):
        // registers_size = 3, ins_size = 1 -> n in v2
        let mut sum_insns = Vec::new();
        sum_insns.push(op_11n(0x12, 0, 0)); // pc 0: sum = 0
        sum_insns.push(op_11n(0x12, 1, 1)); // pc 1: i = 1
        sum_insns.extend_from_slice(&op_22t(0x36, 1, 2, 7)); // pc 2..4 -> pc 9
        sum_insns.extend_from_slice(&op_23x(0x90, 0, 0, 1)); // pc 4..6: sum += i
        sum_insns.extend_from_slice(&op_22b(0xd8, 1, 1, 1)); // pc 6..8: i += 1
        sum_insns.push(op_10t(0x28, -6)); // pc 8 -> pc 2
        sum_insns.push(op_11x(0x0f, 0)); // pc 9: return sum

        engine
            .compile_dalvik_register_frame("dalvik_sum", 3, 1, &sum_insns)
            .unwrap();
        let mut regs = [0i64, 0, 100];
        let result = engine.call_register_frame("dalvik_sum", &mut regs).unwrap();
        assert_eq!(result, 5050);
    }

    #[test]
    fn emits_valid_aot_object_bytes_via_cranelift_object() {
        let ir = JitMethodIr::new(
            "aot_mul_add",
            4,
            3, // a in v1, b in v2, c in v3 -> a*b + c
            vec![
                JitOp::BinOpI32 {
                    op: IntBinOp::Mul,
                    dst: 0,
                    lhs: 1,
                    rhs: 2,
                },
                JitOp::BinOpI32 {
                    op: IntBinOp::Add,
                    dst: 0,
                    lhs: 0,
                    rhs: 3,
                },
                JitOp::Return { reg: 0 },
            ],
        );

        let obj_bytes = CraneliftJitEngine::compile_aot_object(
            "zydra_aot_cache",
            &[
                (ir.clone(), JitAbi::DirectI32 { param_count: 3 }),
                (
                    JitMethodIr::new("aot_mul_add_regs", ir.registers_size, ir.ins_size, ir.ops),
                    JitAbi::RegisterFrame,
                ),
            ],
        )
        .unwrap();

        assert!(obj_bytes.len() > 64, "AOT object output unexpectedly tiny");
        // Verify host native object magic: Mach-O 64-bit little-endian on macOS, or ELF on Linux.
        #[cfg(target_os = "macos")]
        assert_eq!(
            &obj_bytes[0..4],
            &[0xcf, 0xfa, 0xed, 0xfe],
            "expected 64-bit Mach-O magic header"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(&obj_bytes[0..4], b"\x7fELF", "expected ELF magic header");

        // Verify exported symbol name appears inside the generated object file.
        let as_lossy = String::from_utf8_lossy(&obj_bytes);
        assert!(as_lossy.contains("aot_mul_add"));
        assert!(as_lossy.contains("aot_mul_add_regs"));
    }

    #[test]
    fn jit_handles_branch_zero_div_neg_and_rejects_non_numeric_dalvik() {
        let mut engine = CraneliftJitEngine::new().unwrap();

        // abs_or_half(x): if x < 0 return -x; else return x / 2;
        let ir = JitMethodIr::new(
            "abs_or_half",
            2,
            1, // x in v1
            vec![
                JitOp::BranchZero {
                    cond: CmpCond::Lt,
                    reg: 1,
                    target: 3,
                },
                JitOp::BinOpImmI32 {
                    op: IntBinOp::Div,
                    dst: 0,
                    lhs: 1,
                    imm: 2,
                },
                JitOp::Return { reg: 0 },
                JitOp::NegI32 { dst: 0, src: 1 },
                JitOp::Return { reg: 0 },
            ],
        );
        engine.compile_direct_i32(&ir).unwrap();
        assert_eq!(engine.call_i32_1("abs_or_half", -19).unwrap(), 19);
        assert_eq!(engine.call_i32_1("abs_or_half", 20).unwrap(), 10);

        // Non-numeric Dalvik opcode (0x22 = new-instance) cleanly rejected as Format error.
        let err = JitMethodIr::from_dalvik_bytecode("non_numeric", 2, 0, &[0x0022, 0x0000])
            .unwrap_err();
        assert!(matches!(err, ZydraError::Format(_)));
    }
}
