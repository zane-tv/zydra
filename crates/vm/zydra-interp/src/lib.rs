//! Clean-room register-based Dalvik/DEX Virtual Machine (`RustDexVm`) implementing
//! [`zydra_abi::DexEngine`].
//!
//! Includes:
//! - Self-contained binary DEX 035+ parser ([`dex::DexModule`]) and serializer ([`dex::DexBuilder`])
//! - Programmatic IR method registration ([`RustDexVm::register_ir_method`])
//! - Register-based Dalvik bytecode interpreter with full GC root tracking
//! - Built-in AOSP `libcore` intrinsics (`Object`, `String`, `StringBuilder`, `Math`, `System`,
//!   `HashMap`, `ArrayList`)
//! - Runtime Instrumentation Hook Engine with trace ring buffer & SSL pinning bypass
//! - Per-method invocation counters for hot-method Cranelift JIT promotion

pub mod dex;
pub mod hooks;
pub mod libcore;

use crate::dex::{DexCodeItem, DexConstantPool, DexModule};
use crate::hooks::{
    normalize_class_descriptor, HookEngine, HookEntryDecision, HookTraceEvent,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use tracing::{debug, trace};
use zydra_abi::{DexEngine, DexValue, NativeMethodFn};
use zydra_gc::{GcHeap, GcStats, ObjectRef};
use zydra_types::{HookSpec, ZydraError, ZydraResult, DEFAULT_INSTANCE_GC_HEAP_MB};

/// Default invocation count before a method is marked hot for JIT promotion.
pub const DEFAULT_JIT_THRESHOLD: u64 = 64;
/// Default maximum call stack recursion depth.
pub const DEFAULT_MAX_CALL_DEPTH: usize = 256;
/// Default instruction step budget per top-level invocation to prevent infinite hangs.
pub const DEFAULT_MAX_STEPS: u64 = 10_000_000;

/// Canonical lookup key for a Dalvik method.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MethodKey {
    pub class_descriptor: String,
    pub method_name: String,
    pub proto_descriptor: String,
}

impl MethodKey {
    pub fn new(
        class_descriptor: impl AsRef<str>,
        method_name: impl Into<String>,
        proto_descriptor: impl Into<String>,
    ) -> Self {
        Self {
            class_descriptor: normalize_class_descriptor(class_descriptor.as_ref()),
            method_name: method_name.into(),
            proto_descriptor: proto_descriptor.into(),
        }
    }
}

/// Programmatic Dalvik IR method definition accepted by [`RustDexVm::register_ir_method`].
#[derive(Debug, Clone)]
pub struct IrMethod {
    pub class_descriptor: String,
    pub method_name: String,
    pub proto_descriptor: String,
    pub registers_size: u16,
    pub ins_size: u16,
    pub insns: Vec<u16>,
    pub pool: DexConstantPool,
}

/// Metadata exposed for hot methods eligible for Cranelift JIT compilation.
#[derive(Debug, Clone)]
pub struct HotMethodInfo {
    pub key: MethodKey,
    pub invocation_count: u64,
    pub registers_size: u16,
    pub ins_size: u16,
    pub insns: Vec<u16>,
}

/// Safepoint snapshot passed to an optional JDWP / debugger callback during bytecode execution.
#[derive(Debug, Clone)]
pub struct SafepointContext<'a> {
    pub class_descriptor: &'a str,
    pub method_name: &'a str,
    pub proto_descriptor: &'a str,
    pub pc: usize,
    pub registers: &'a [DexValue],
}

/// Callback invoked at method entry/loop safepoints (e.g. wired to `zydra-jdwp`).
pub type SafepointCallback = Box<dyn Fn(&SafepointContext<'_>) -> ZydraResult<()> + Send + Sync>;

/// Optional callback invoked when a method crosses `jit_threshold` or has a compiled native body.
/// Return `Some(Ok(val))` to execute via JIT, or `None` to continue in the interpreter.
pub type JitDispatchCallback =
    Box<dyn Fn(&MethodKey, &DexCodeItem, &[DexValue]) -> Option<ZydraResult<DexValue>> + Send + Sync>;

#[derive(Debug, Clone)]
struct LoadedMethod {
    key: MethodKey,
    code: DexCodeItem,
    pool: Arc<DexConstantPool>,
}

/// Clean-room register-based Dalvik/DEX Virtual Machine.
pub struct RustDexVm {
    heap: GcHeap,
    modules: Vec<DexModule>,
    classes: HashMap<String, Option<String>>, // class_descriptor -> superclass_descriptor
    methods: HashMap<MethodKey, Arc<LoadedMethod>>,
    natives: HashMap<MethodKey, NativeMethodFn>,
    static_fields: BTreeMap<(String, String), DexValue>,
    hooks: HookEngine,
    invocation_counts: HashMap<MethodKey, u64>,
    jit_threshold: u64,
    jit_callback: Option<JitDispatchCallback>,
    safepoint_callback: Option<SafepointCallback>,
    jdwp_port: Option<u16>,
    active_frame_roots: Vec<Vec<u32>>,
    call_depth: usize,
    max_call_depth: usize,
    max_steps: u64,
    steps_executed: u64,
}

impl Default for RustDexVm {
    fn default() -> Self {
        Self::with_heap_limit_mb(DEFAULT_INSTANCE_GC_HEAP_MB)
    }
}

impl RustDexVm {
    /// Create a VM with an exact GC heap cap in bytes.
    pub fn new(heap_limit_bytes: usize) -> Self {
        Self {
            heap: GcHeap::new(heap_limit_bytes),
            modules: Vec::new(),
            classes: HashMap::new(),
            methods: HashMap::new(),
            natives: HashMap::new(),
            static_fields: BTreeMap::new(),
            hooks: HookEngine::default(),
            invocation_counts: HashMap::new(),
            jit_threshold: DEFAULT_JIT_THRESHOLD,
            jit_callback: None,
            safepoint_callback: None,
            jdwp_port: None,
            active_frame_roots: Vec::new(),
            call_depth: 0,
            max_call_depth: DEFAULT_MAX_CALL_DEPTH,
            max_steps: DEFAULT_MAX_STEPS,
            steps_executed: 0,
        }
    }

    /// Create a VM with a GC heap cap specified in MiB.
    pub fn with_heap_limit_mb(limit_mb: u32) -> Self {
        Self::new((limit_mb as usize).saturating_mul(1024 * 1024))
    }

    pub fn heap(&self) -> &GcHeap {
        &self.heap
    }

    pub fn heap_mut(&mut self) -> &mut GcHeap {
        &mut self.heap
    }

    pub fn set_jdwp_port(&mut self, port: Option<u16>) {
        self.jdwp_port = port;
    }

    pub fn set_jit_threshold(&mut self, threshold: u64) {
        self.jit_threshold = threshold.max(1);
    }

    pub fn jit_threshold(&self) -> u64 {
        self.jit_threshold
    }

    pub fn set_jit_dispatcher(&mut self, callback: JitDispatchCallback) {
        self.jit_callback = Some(callback);
    }

    pub fn set_safepoint_callback(&mut self, callback: SafepointCallback) {
        self.safepoint_callback = Some(callback);
    }

    pub fn set_max_steps(&mut self, max_steps: u64) {
        self.max_steps = max_steps;
    }

    pub fn loaded_modules(&self) -> &[DexModule] {
        &self.modules
    }

    pub fn loaded_classes(&self) -> Vec<String> {
        let mut list: Vec<String> = self.classes.keys().cloned().collect();
        list.sort();
        list
    }

    pub fn loaded_methods(&self) -> Vec<MethodKey> {
        let mut list: Vec<MethodKey> = self.methods.keys().cloned().collect();
        list.sort();
        list
    }

    /// Return the invocation count for a specific method.
    pub fn invocation_count(
        &self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
    ) -> u64 {
        let key = MethodKey::new(class_descriptor, method_name, proto_descriptor);
        self.invocation_counts.get(&key).copied().unwrap_or(0)
    }

    /// List all bytecode methods whose invocation count has reached or exceeded `jit_threshold`.
    pub fn hot_methods(&self) -> Vec<HotMethodInfo> {
        let mut out = Vec::new();
        for (key, &count) in &self.invocation_counts {
            if count >= self.jit_threshold {
                if let Some(loaded) = self.methods.get(key) {
                    out.push(HotMethodInfo {
                        key: key.clone(),
                        invocation_count: count,
                        registers_size: loaded.code.registers_size,
                        ins_size: loaded.code.ins_size,
                        insns: loaded.code.insns.clone(),
                    });
                }
            }
        }
        out.sort_by(|a, b| b.invocation_count.cmp(&a.invocation_count));
        out
    }

    /// Return all events currently in the hook trace ring buffer.
    pub fn hook_trace_events(&self) -> Vec<HookTraceEvent> {
        self.hooks.trace_events()
    }

    /// Clear the hook trace ring buffer.
    pub fn clear_hook_trace(&mut self) {
        self.hooks.clear_trace();
    }

    /// Run an explicit GC cycle scanning persistent roots, active stack frames, and static fields.
    pub fn collect_garbage(&mut self) -> GcStats {
        let roots = self.collect_all_roots(&[]);
        self.heap.collect(&roots)
    }

    /// Read a static field directly (useful for inspection & testing).
    pub fn get_static_field(&self, class_descriptor: &str, field_name: &str) -> DexValue {
        let norm = normalize_class_descriptor(class_descriptor);
        self.static_fields
            .get(&(norm, field_name.to_string()))
            .cloned()
            .unwrap_or(DexValue::Null)
    }

    /// Set a static field directly.
    pub fn set_static_field(
        &mut self,
        class_descriptor: &str,
        field_name: impl Into<String>,
        value: DexValue,
    ) {
        let norm = normalize_class_descriptor(class_descriptor);
        self.static_fields.insert((norm, field_name.into()), value);
    }

    /// Programmatically register a Dalvik register-IR method without needing a binary DEX container.
    pub fn register_ir_method(&mut self, method: IrMethod) {
        let key = MethodKey::new(
            &method.class_descriptor,
            method.method_name,
            method.proto_descriptor,
        );
        self.classes
            .entry(key.class_descriptor.clone())
            .or_insert_with(|| Some("Ljava/lang/Object;".to_string()));
        let loaded = Arc::new(LoadedMethod {
            key: key.clone(),
            code: DexCodeItem {
                registers_size: method.registers_size,
                ins_size: method.ins_size,
                outs_size: 0,
                tries_size: 0,
                debug_info_off: 0,
                insns: method.insns,
            },
            pool: Arc::new(method.pool),
        });
        self.methods.insert(key, loaded);
    }

    /// Helper to resolve a `DexValue::String` or `DexValue::ObjectRef` string to a Rust `String`.
    pub fn read_string(&self, value: &DexValue) -> ZydraResult<String> {
        libcore::resolve_string_value(&self.heap, value)
    }

    fn collect_all_roots(&self, current_regs: &[DexValue]) -> Vec<u32> {
        let mut roots = Vec::new();
        for frame in &self.active_frame_roots {
            roots.extend_from_slice(frame);
        }
        for val in current_regs {
            if let DexValue::ObjectRef(id) = val {
                if *id != 0 {
                    roots.push(*id);
                }
            }
        }
        for val in self.static_fields.values() {
            if let DexValue::ObjectRef(id) = val {
                if *id != 0 {
                    roots.push(*id);
                }
            }
        }
        roots
    }

    fn extract_frame_roots(regs: &[DexValue]) -> Vec<u32> {
        regs.iter()
            .filter_map(|v| match v {
                DexValue::ObjectRef(id) if *id != 0 => Some(*id),
                _ => None,
            })
            .collect()
    }

    fn resolve_loaded_method(&self, key: &MethodKey) -> Option<Arc<LoadedMethod>> {
        if let Some(m) = self.methods.get(key) {
            return Some(Arc::clone(m));
        }
        // Walk superclass chain for virtual/inherited methods.
        let mut current = self.classes.get(&key.class_descriptor).and_then(|s| s.clone());
        let mut hops = 0usize;
        while let Some(super_cls) = current {
            if hops > 32 {
                break;
            }
            hops += 1;
            let super_key = MethodKey {
                class_descriptor: super_cls.clone(),
                method_name: key.method_name.clone(),
                proto_descriptor: key.proto_descriptor.clone(),
            };
            if let Some(m) = self.methods.get(&super_key) {
                return Some(Arc::clone(m));
            }
            current = self.classes.get(&super_cls).and_then(|s| s.clone());
        }
        None
    }

    fn invoke_internal(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        args: &[DexValue],
    ) -> ZydraResult<DexValue> {
        if self.call_depth >= self.max_call_depth {
            return Err(ZydraError::Runtime(format!(
                "StackOverflowError: exceeded max call depth {}",
                self.max_call_depth
            )));
        }

        let norm_class = normalize_class_descriptor(class_descriptor);
        let key = MethodKey {
            class_descriptor: norm_class.clone(),
            method_name: method_name.to_string(),
            proto_descriptor: proto_descriptor.to_string(),
        };

        // 1. Runtime Instrumentation Hook check on method entry.
        let trace_hook_ids = match self
            .hooks
            .on_method_entry(&key.class_descriptor, &key.method_name, &key.proto_descriptor, args)
        {
            HookEntryDecision::ShortCircuit { hook_id, value } => {
                debug!(
                    hook_id,
                    class = %key.class_descriptor,
                    method = %key.method_name,
                    "method short-circuited by runtime hook"
                );
                return Ok(value);
            }
            HookEntryDecision::Proceed { trace_hook_ids } => trace_hook_ids,
        };

        // Increment invocation counter for JIT hotness tracking.
        let count = {
            let entry = self.invocation_counts.entry(key.clone()).or_insert(0);
            *entry = entry.saturating_add(1);
            *entry
        };

        // Protect any ObjectRef arguments from GC during native/libcore calls.
        let arg_roots = Self::extract_frame_roots(args);
        self.active_frame_roots.push(arg_roots);
        self.call_depth += 1;

        let exec_res = self.dispatch_method(&key, args, count);

        self.call_depth -= 1;
        self.active_frame_roots.pop();

        if let Ok(ref value) = exec_res {
            if !trace_hook_ids.is_empty() {
                self.hooks.on_method_exit(
                    &trace_hook_ids,
                    &key.class_descriptor,
                    &key.method_name,
                    &key.proto_descriptor,
                    value,
                );
            }
        }

        exec_res
    }

    fn dispatch_method(
        &mut self,
        key: &MethodKey,
        args: &[DexValue],
        invocation_count: u64,
    ) -> ZydraResult<DexValue> {
        // 1. Custom registered native methods take priority (JNI overrides).
        if let Some(handler) = self.natives.get(key) {
            return handler(args);
        }

        // 2. Built-in AOSP libcore intrinsics.
        let extra_roots = self.collect_all_roots(&[]);
        if let Some(res) = libcore::dispatch_libcore(
            &mut self.heap,
            &extra_roots,
            &key.class_descriptor,
            &key.method_name,
            &key.proto_descriptor,
            args,
        ) {
            return res;
        }

        // 3. Loaded DEX / IR bytecode method (with virtual dispatch if receiver has a concrete class).
        let effective_key = if let Some(DexValue::ObjectRef(id)) = args.first() {
            if let Ok(runtime_cls) = self.heap.class_name(ObjectRef(*id)) {
                let candidate = MethodKey::new(runtime_cls, &key.method_name, &key.proto_descriptor);
                if self.methods.contains_key(&candidate) {
                    candidate
                } else {
                    key.clone()
                }
            } else {
                key.clone()
            }
        } else {
            key.clone()
        };

        let loaded = self.resolve_loaded_method(&effective_key).ok_or_else(|| {
            ZydraError::NotFound(format!(
                "NoSuchMethodError: {}.{}{}",
                key.class_descriptor, key.method_name, key.proto_descriptor
            ))
        })?;

        // 4. Optional JIT dispatch if method reached hotness threshold.
        if invocation_count >= self.jit_threshold {
            if let Some(ref jit_cb) = self.jit_callback {
                if let Some(jit_res) = jit_cb(&loaded.key, &loaded.code, args) {
                    return jit_res;
                }
            }
        }

        // 5. Execute in the register-based Dalvik interpreter loop.
        self.execute_bytecode(&loaded, args)
    }

    fn execute_bytecode(
        &mut self,
        loaded: &Arc<LoadedMethod>,
        args: &[DexValue],
    ) -> ZydraResult<DexValue> {
        let code = &loaded.code;
        let pool = &loaded.pool;
        let insns = &code.insns;
        let reg_count = usize::from(code.registers_size).max(args.len()).max(1);
        let mut regs = vec![DexValue::Int(0); reg_count];

        // Dalvik convention: incoming arguments occupy the last `ins_size` registers.
        let ins_count = usize::from(code.ins_size);
        let arg_base = if ins_count > 0 && ins_count <= reg_count {
            reg_count - ins_count
        } else {
            reg_count.saturating_sub(args.len())
        };
        for (i, arg) in args.iter().enumerate() {
            if arg_base + i < regs.len() {
                regs[arg_base + i] = arg.clone();
            }
        }

        let mut last_result = DexValue::Void;
        let mut pc: usize = 0;

        while pc < insns.len() {
            self.steps_executed = self.steps_executed.saturating_add(1);
            if self.steps_executed > self.max_steps {
                return Err(ZydraError::Runtime(format!(
                    "execution step limit ({}) exceeded in {}.{}",
                    self.max_steps, loaded.key.class_descriptor, loaded.key.method_name
                )));
            }

            if let Some(ref sp_cb) = self.safepoint_callback {
                let ctx = SafepointContext {
                    class_descriptor: &loaded.key.class_descriptor,
                    method_name: &loaded.key.method_name,
                    proto_descriptor: &loaded.key.proto_descriptor,
                    pc,
                    registers: &regs,
                };
                sp_cb(&ctx)?;
            }

            let u0 = insns[pc];
            let op = (u0 & 0xff) as u8;
            trace!(pc, op = format!("0x{op:02x}"), method = %loaded.key.method_name, "dalvik step");

            match op {
                // nop (10x)
                0x00 => {
                    pc += 1;
                }
                // move / move-wide / move-object (12x)
                0x01 | 0x04 | 0x07 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let val = reg_get(&regs, vb)?.clone();
                    reg_set(&mut regs, va, val)?;
                    pc += 1;
                }
                // move/from16 / move-wide/from16 / move-object/from16 (22x)
                0x02 | 0x05 | 0x08 => {
                    let va = ((u0 >> 8) & 0xff) as usize;
                    let vb = fetch_unit(insns, pc + 1)? as usize;
                    let val = reg_get(&regs, vb)?.clone();
                    reg_set(&mut regs, va, val)?;
                    pc += 2;
                }
                // move-result / move-result-wide / move-result-object (11x)
                0x0a..=0x0c => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    reg_set(&mut regs, vaa, last_result.clone())?;
                    pc += 1;
                }
                // return-void (10x)
                0x0e => {
                    return Ok(DexValue::Void);
                }
                // return / return-wide / return-object (11x)
                0x0f..=0x11 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    return Ok(reg_get(&regs, vaa)?.clone());
                }
                // const/4 vA, #+B (11n)
                0x12 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let raw = ((u0 >> 12) & 0x0f) as i32;
                    let imm = (raw << 28) >> 28; // sign-extend 4-bit
                    reg_set(&mut regs, va, DexValue::Int(imm))?;
                    pc += 1;
                }
                // const/16 vAA, #+BBBB (21s)
                0x13 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let imm = (fetch_unit(insns, pc + 1)? as i16) as i32;
                    reg_set(&mut regs, vaa, DexValue::Int(imm))?;
                    pc += 2;
                }
                // const vAA, #+BBBBBBBB (31i)
                0x14 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let lo = u32::from(fetch_unit(insns, pc + 1)?);
                    let hi = u32::from(fetch_unit(insns, pc + 2)?);
                    let imm = ((hi << 16) | lo) as i32;
                    reg_set(&mut regs, vaa, DexValue::Int(imm))?;
                    pc += 3;
                }
                // const/high16 vAA, #+BBBB0000 (21h)
                0x15 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let hi = u32::from(fetch_unit(insns, pc + 1)?);
                    reg_set(&mut regs, vaa, DexValue::Int((hi << 16) as i32))?;
                    pc += 2;
                }
                // const-wide/16 (21s)
                0x16 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let imm = (fetch_unit(insns, pc + 1)? as i16) as i64;
                    reg_set(&mut regs, vaa, DexValue::Long(imm))?;
                    pc += 2;
                }
                // const-wide/32 (31i)
                0x17 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let lo = u32::from(fetch_unit(insns, pc + 1)?);
                    let hi = u32::from(fetch_unit(insns, pc + 2)?);
                    let imm = (((hi << 16) | lo) as i32) as i64;
                    reg_set(&mut regs, vaa, DexValue::Long(imm))?;
                    pc += 3;
                }
                // const-string vAA, string@BBBB (21c)
                0x1a => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let str_idx = fetch_unit(insns, pc + 1)? as usize;
                    let s = pool.strings.get(str_idx).ok_or_else(|| {
                        ZydraError::Format(format!("const-string index {str_idx} OOB"))
                    })?;
                    let roots = self.collect_all_roots(&regs);
                    let obj = self.heap.alloc_string_with_roots(s.clone(), &roots)?;
                    reg_set(&mut regs, vaa, obj.to_dex_value())?;
                    pc += 2;
                }
                // const-string/jumbo vAA, string@BBBBBBBB (31c)
                0x1b => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let lo = u32::from(fetch_unit(insns, pc + 1)?);
                    let hi = u32::from(fetch_unit(insns, pc + 2)?);
                    let str_idx = ((hi << 16) | lo) as usize;
                    let s = pool.strings.get(str_idx).ok_or_else(|| {
                        ZydraError::Format(format!("const-string/jumbo index {str_idx} OOB"))
                    })?;
                    let roots = self.collect_all_roots(&regs);
                    let obj = self.heap.alloc_string_with_roots(s.clone(), &roots)?;
                    reg_set(&mut regs, vaa, obj.to_dex_value())?;
                    pc += 3;
                }
                // array-length vA, vB (12x)
                0x21 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let arr_ref = as_obj_ref(reg_get(&regs, vb)?, "array-length")?;
                    let len = self.heap.array_len(arr_ref)?;
                    reg_set(&mut regs, va, DexValue::Int(len as i32))?;
                    pc += 1;
                }
                // new-instance vAA, type@BBBB (21c)
                0x22 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let type_idx = fetch_unit(insns, pc + 1)? as usize;
                    let ty = pool.types.get(type_idx).ok_or_else(|| {
                        ZydraError::Format(format!("new-instance type index {type_idx} OOB"))
                    })?;
                    let roots = self.collect_all_roots(&regs);
                    let obj = self
                        .heap
                        .alloc_instance_with_roots(normalize_class_descriptor(ty), &roots)?;
                    reg_set(&mut regs, vaa, obj.to_dex_value())?;
                    pc += 2;
                }
                // new-array vA, vB, type@CCCC (22c)
                0x23 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let type_idx = fetch_unit(insns, pc + 1)? as usize;
                    let ty = pool.types.get(type_idx).ok_or_else(|| {
                        ZydraError::Format(format!("new-array type index {type_idx} OOB"))
                    })?;
                    let size = reg_i32(&regs, vb)?;
                    if size < 0 {
                        return Err(ZydraError::Runtime(format!(
                            "NegativeArraySizeException: {size}"
                        )));
                    }
                    let default_elem = default_array_element(ty);
                    let roots = self.collect_all_roots(&regs);
                    let arr = self.heap.alloc_array_with_roots(
                        ty.clone(),
                        size as usize,
                        default_elem,
                        &roots,
                    )?;
                    reg_set(&mut regs, va, arr.to_dex_value())?;
                    pc += 2;
                }
                // goto +AA (10t)
                0x28 => {
                    let offset = ((u0 >> 8) as u8 as i8) as isize;
                    pc = apply_branch(pc, offset, insns.len())?;
                }
                // goto/16 +AAAA (20t)
                0x29 => {
                    let offset = (fetch_unit(insns, pc + 1)? as i16) as isize;
                    pc = apply_branch(pc, offset, insns.len())?;
                }
                // goto/32 +AAAAAAAA (30t)
                0x2a => {
                    let lo = u32::from(fetch_unit(insns, pc + 1)?);
                    let hi = u32::from(fetch_unit(insns, pc + 2)?);
                    let offset = (((hi << 16) | lo) as i32) as isize;
                    pc = apply_branch(pc, offset, insns.len())?;
                }
                // if-eq / if-ne / if-lt / if-ge / if-gt / if-le (22t)
                0x32..=0x37 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let offset = (fetch_unit(insns, pc + 1)? as i16) as isize;
                    let lhs = reg_get(&regs, va)?;
                    let rhs = reg_get(&regs, vb)?;
                    let take = match op {
                        0x32 => dex_eq(lhs, rhs),
                        0x33 => !dex_eq(lhs, rhs),
                        0x34 => dex_as_i32(lhs)? < dex_as_i32(rhs)?,
                        0x35 => dex_as_i32(lhs)? >= dex_as_i32(rhs)?,
                        0x36 => dex_as_i32(lhs)? > dex_as_i32(rhs)?,
                        0x37 => dex_as_i32(lhs)? <= dex_as_i32(rhs)?,
                        _ => unreachable!(),
                    };
                    if take {
                        pc = apply_branch(pc, offset, insns.len())?;
                    } else {
                        pc += 2;
                    }
                }
                // if-eqz / if-nez / if-ltz / if-gez / if-gtz / if-lez (21t)
                0x38..=0x3d => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let offset = (fetch_unit(insns, pc + 1)? as i16) as isize;
                    let val = reg_get(&regs, vaa)?;
                    let take = match op {
                        0x38 => dex_is_zero(val),
                        0x39 => !dex_is_zero(val),
                        0x3a => dex_as_i32(val)? < 0,
                        0x3b => dex_as_i32(val)? >= 0,
                        0x3c => dex_as_i32(val)? > 0,
                        0x3d => dex_as_i32(val)? <= 0,
                        _ => unreachable!(),
                    };
                    if take {
                        pc = apply_branch(pc, offset, insns.len())?;
                    } else {
                        pc += 2;
                    }
                }
                // aget* (23x)
                0x44..=0x4a => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let u1 = fetch_unit(insns, pc + 1)?;
                    let vbb = (u1 & 0xff) as usize;
                    let vcc = ((u1 >> 8) & 0xff) as usize;
                    let arr_ref = as_obj_ref(reg_get(&regs, vbb)?, "aget")?;
                    let idx = reg_i32(&regs, vcc)?;
                    if idx < 0 {
                        return Err(ZydraError::Runtime(format!(
                            "ArrayIndexOutOfBoundsException: {idx}"
                        )));
                    }
                    let elem = self.heap.array_get(arr_ref, idx as usize)?;
                    reg_set(&mut regs, vaa, elem)?;
                    pc += 2;
                }
                // aput* (23x)
                0x4b..=0x51 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let u1 = fetch_unit(insns, pc + 1)?;
                    let vbb = (u1 & 0xff) as usize;
                    let vcc = ((u1 >> 8) & 0xff) as usize;
                    let val = reg_get(&regs, vaa)?.clone();
                    let arr_ref = as_obj_ref(reg_get(&regs, vbb)?, "aput")?;
                    let idx = reg_i32(&regs, vcc)?;
                    if idx < 0 {
                        return Err(ZydraError::Runtime(format!(
                            "ArrayIndexOutOfBoundsException: {idx}"
                        )));
                    }
                    let roots = self.collect_all_roots(&regs);
                    self.heap
                        .array_set_with_roots(arr_ref, idx as usize, val, &roots)?;
                    pc += 2;
                }
                // iget* (22c)
                0x52..=0x58 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let field_idx = fetch_unit(insns, pc + 1)? as usize;
                    let field = pool.fields.get(field_idx).ok_or_else(|| {
                        ZydraError::Format(format!("iget field index {field_idx} OOB"))
                    })?;
                    let obj_ref = as_obj_ref(reg_get(&regs, vb)?, "iget")?;
                    let val = self.heap.get_field(obj_ref, &field.name)?;
                    let val = if matches!(val, DexValue::Null) && is_int_type(&field.type_descriptor) {
                        DexValue::Int(0)
                    } else {
                        val
                    };
                    reg_set(&mut regs, va, val)?;
                    pc += 2;
                }
                // iput* (22c)
                0x59..=0x5f => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let field_idx = fetch_unit(insns, pc + 1)? as usize;
                    let field = pool.fields.get(field_idx).ok_or_else(|| {
                        ZydraError::Format(format!("iput field index {field_idx} OOB"))
                    })?;
                    let val = reg_get(&regs, va)?.clone();
                    let obj_ref = as_obj_ref(reg_get(&regs, vb)?, "iput")?;
                    let roots = self.collect_all_roots(&regs);
                    self.heap
                        .set_field_with_roots(obj_ref, field.name.clone(), val, &roots)?;
                    pc += 2;
                }
                // sget* (21c)
                0x60..=0x66 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let field_idx = fetch_unit(insns, pc + 1)? as usize;
                    let field = pool.fields.get(field_idx).ok_or_else(|| {
                        ZydraError::Format(format!("sget field index {field_idx} OOB"))
                    })?;
                    let cls = normalize_class_descriptor(&field.class_descriptor);
                    let val = self
                        .static_fields
                        .get(&(cls, field.name.clone()))
                        .cloned()
                        .unwrap_or_else(|| default_field_value(&field.type_descriptor));
                    reg_set(&mut regs, vaa, val)?;
                    pc += 2;
                }
                // sput* (21c)
                0x67..=0x6d => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let field_idx = fetch_unit(insns, pc + 1)? as usize;
                    let field = pool.fields.get(field_idx).ok_or_else(|| {
                        ZydraError::Format(format!("sput field index {field_idx} OOB"))
                    })?;
                    let val = reg_get(&regs, vaa)?.clone();
                    let cls = normalize_class_descriptor(&field.class_descriptor);
                    self.static_fields.insert((cls, field.name.clone()), val);
                    pc += 2;
                }
                // invoke-virtual / super / direct / static / interface (35c)
                0x6e..=0x72 => {
                    let arg_count = ((u0 >> 12) & 0x0f) as usize;
                    let vg = ((u0 >> 8) & 0x0f) as usize;
                    let method_idx = fetch_unit(insns, pc + 1)? as usize;
                    let u2 = fetch_unit(insns, pc + 2)?;
                    let reg_slots = [
                        (u2 & 0x0f) as usize,
                        ((u2 >> 4) & 0x0f) as usize,
                        ((u2 >> 8) & 0x0f) as usize,
                        ((u2 >> 12) & 0x0f) as usize,
                        vg,
                    ];
                    if arg_count > 5 {
                        return Err(ZydraError::Format(format!(
                            "invalid invoke 35c arg_count {arg_count}"
                        )));
                    }
                    let mref = pool.methods.get(method_idx).ok_or_else(|| {
                        ZydraError::Format(format!("invoke method index {method_idx} OOB"))
                    })?;
                    let mut call_args = Vec::with_capacity(arg_count);
                    for &slot in &reg_slots[..arg_count] {
                        call_args.push(reg_get(&regs, slot)?.clone());
                    }
                    self.active_frame_roots.push(Self::extract_frame_roots(&regs));
                    let call_res = self.invoke_internal(
                        &mref.class_descriptor,
                        &mref.name,
                        &mref.proto_descriptor,
                        &call_args,
                    );
                    self.active_frame_roots.pop();
                    last_result = call_res?;
                    pc += 3;
                }
                // invoke-*/range (3rc)
                0x74..=0x78 => {
                    let arg_count = ((u0 >> 8) & 0xff) as usize;
                    let method_idx = fetch_unit(insns, pc + 1)? as usize;
                    let first_reg = fetch_unit(insns, pc + 2)? as usize;
                    let mref = pool.methods.get(method_idx).ok_or_else(|| {
                        ZydraError::Format(format!("invoke/range method index {method_idx} OOB"))
                    })?;
                    let mut call_args = Vec::with_capacity(arg_count);
                    for i in 0..arg_count {
                        call_args.push(reg_get(&regs, first_reg + i)?.clone());
                    }
                    self.active_frame_roots.push(Self::extract_frame_roots(&regs));
                    let call_res = self.invoke_internal(
                        &mref.class_descriptor,
                        &mref.name,
                        &mref.proto_descriptor,
                        &call_args,
                    );
                    self.active_frame_roots.pop();
                    last_result = call_res?;
                    pc += 3;
                }
                // neg-int (12x)
                0x7b => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let v = reg_i32(&regs, vb)?;
                    reg_set(&mut regs, va, DexValue::Int(v.wrapping_neg()))?;
                    pc += 1;
                }
                // int binary ops 3-reg (23x): add, sub, mul, div, rem, and, or, xor, shl, shr, ushr
                0x90..=0x9a => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let u1 = fetch_unit(insns, pc + 1)?;
                    let vbb = (u1 & 0xff) as usize;
                    let vcc = ((u1 >> 8) & 0xff) as usize;
                    let a = reg_i32(&regs, vbb)?;
                    let b = reg_i32(&regs, vcc)?;
                    let res = eval_int_binop(op - 0x90, a, b)?;
                    reg_set(&mut regs, vaa, DexValue::Int(res))?;
                    pc += 2;
                }
                // int binary ops /2addr (12x)
                0xb0..=0xba => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let a = reg_i32(&regs, va)?;
                    let b = reg_i32(&regs, vb)?;
                    let res = eval_int_binop(op - 0xb0, a, b)?;
                    reg_set(&mut regs, va, DexValue::Int(res))?;
                    pc += 1;
                }
                // int binary ops /lit16 (22s)
                0xd0..=0xd7 => {
                    let va = ((u0 >> 8) & 0x0f) as usize;
                    let vb = ((u0 >> 12) & 0x0f) as usize;
                    let lit = (fetch_unit(insns, pc + 1)? as i16) as i32;
                    let a = reg_i32(&regs, vb)?;
                    let res = eval_int_lit_op(op - 0xd0, a, lit)?;
                    reg_set(&mut regs, va, DexValue::Int(res))?;
                    pc += 2;
                }
                // int binary ops /lit8 (22b)
                0xd8..=0xe2 => {
                    let vaa = ((u0 >> 8) & 0xff) as usize;
                    let u1 = fetch_unit(insns, pc + 1)?;
                    let vbb = (u1 & 0xff) as usize;
                    let lit = ((u1 >> 8) as u8 as i8) as i32;
                    let a = reg_i32(&regs, vbb)?;
                    let res = eval_int_lit_op(op - 0xd8, a, lit)?;
                    reg_set(&mut regs, vaa, DexValue::Int(res))?;
                    pc += 2;
                }
                other => {
                    return Err(ZydraError::Runtime(format!(
                        "unsupported Dalvik opcode 0x{other:02x} at pc={pc} in {}.{}",
                        loaded.key.class_descriptor, loaded.key.method_name
                    )));
                }
            }
        }

        Ok(DexValue::Void)
    }
}

impl DexEngine for RustDexVm {
    fn load_dex_bytes(&mut self, name: &str, bytes: &[u8]) -> ZydraResult<usize> {
        let module = DexModule::parse(name, bytes)?;
        let pool = Arc::new(module.pool.clone());
        let mut loaded_methods = 0usize;

        for cls in &module.classes {
            let norm_cls = normalize_class_descriptor(&cls.class_descriptor);
            let norm_super = cls
                .superclass_descriptor
                .as_deref()
                .map(normalize_class_descriptor);
            self.classes.insert(norm_cls.clone(), norm_super);

            for m in cls.direct_methods.iter().chain(cls.virtual_methods.iter()) {
                if let Some(code) = &m.code {
                    let key = MethodKey {
                        class_descriptor: norm_cls.clone(),
                        method_name: m.name.clone(),
                        proto_descriptor: m.proto_descriptor.clone(),
                    };
                    self.methods.insert(
                        key.clone(),
                        Arc::new(LoadedMethod {
                            key,
                            code: code.clone(),
                            pool: Arc::clone(&pool),
                        }),
                    );
                    loaded_methods += 1;
                }
            }
        }

        self.modules.push(module);
        Ok(loaded_methods)
    }

    fn invoke_method(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        args: &[DexValue],
    ) -> ZydraResult<DexValue> {
        self.steps_executed = 0;
        self.invoke_internal(class_descriptor, method_name, proto_descriptor, args)
    }

    fn register_native(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        handler: NativeMethodFn,
    ) {
        let key = MethodKey::new(class_descriptor, method_name, proto_descriptor);
        self.natives.insert(key, handler);
    }

    fn install_hook(&mut self, hook: HookSpec) -> ZydraResult<()> {
        self.hooks.install(hook)
    }

    fn remove_hook(&mut self, hook_id: &str) -> ZydraResult<()> {
        self.hooks.remove(hook_id)
    }

    fn list_hooks(&self) -> Vec<HookSpec> {
        self.hooks.list()
    }

    fn heap_usage_bytes(&self) -> usize {
        self.heap.used_bytes()
    }

    fn heap_limit_bytes(&self) -> usize {
        self.heap.heap_limit_bytes()
    }

    fn gc_collect(&mut self) -> usize {
        let stats = self.collect_garbage();
        stats.freed_bytes
    }

    fn jdwp_port(&self) -> Option<u16> {
        self.jdwp_port
    }
}

fn fetch_unit(insns: &[u16], idx: usize) -> ZydraResult<u16> {
    insns.get(idx).copied().ok_or_else(|| {
        ZydraError::Format(format!(
            "truncated Dalvik instruction at code unit offset {idx}"
        ))
    })
}

fn reg_get(regs: &[DexValue], idx: usize) -> ZydraResult<&DexValue> {
    regs.get(idx).ok_or_else(|| {
        ZydraError::Runtime(format!(
            "register v{idx} out of bounds (frame has {} registers)",
            regs.len()
        ))
    })
}

fn reg_set(regs: &mut [DexValue], idx: usize, val: DexValue) -> ZydraResult<()> {
    let len = regs.len();
    let slot = regs.get_mut(idx).ok_or_else(|| {
        ZydraError::Runtime(format!(
            "register v{idx} out of bounds (frame has {len} registers)"
        ))
    })?;
    *slot = val;
    Ok(())
}

fn dex_as_i32(val: &DexValue) -> ZydraResult<i32> {
    match val {
        DexValue::Int(v) => Ok(*v),
        DexValue::Bool(b) => Ok(i32::from(*b)),
        DexValue::Byte(v) => Ok(i32::from(*v)),
        DexValue::Short(v) => Ok(i32::from(*v)),
        DexValue::Char(v) => Ok(i32::from(*v)),
        DexValue::Long(v) => Ok(*v as i32),
        DexValue::Null => Ok(0),
        other => Err(ZydraError::Runtime(format!(
            "expected integer register value, got {other:?}"
        ))),
    }
}

fn reg_i32(regs: &[DexValue], idx: usize) -> ZydraResult<i32> {
    dex_as_i32(reg_get(regs, idx)?)
}

fn as_obj_ref(val: &DexValue, op: &str) -> ZydraResult<ObjectRef> {
    match val {
        DexValue::ObjectRef(id) if *id != 0 => Ok(ObjectRef(*id)),
        _ => Err(ZydraError::Runtime(format!(
            "NullPointerException in {op} (got {val:?})"
        ))),
    }
}

fn dex_eq(lhs: &DexValue, rhs: &DexValue) -> bool {
    match (lhs, rhs) {
        (DexValue::Int(a), DexValue::Int(b)) => a == b,
        (DexValue::Bool(a), DexValue::Bool(b)) => a == b,
        (DexValue::Int(a), DexValue::Bool(b)) | (DexValue::Bool(b), DexValue::Int(a)) => {
            *a == i32::from(*b)
        }
        (DexValue::ObjectRef(a), DexValue::ObjectRef(b)) => a == b,
        (DexValue::Null, DexValue::Null) => true,
        (DexValue::Null, DexValue::Int(0)) | (DexValue::Int(0), DexValue::Null) => true,
        (DexValue::String(a), DexValue::String(b)) => a == b,
        _ => lhs == rhs,
    }
}

fn dex_is_zero(val: &DexValue) -> bool {
    match val {
        DexValue::Int(0) | DexValue::Long(0) | DexValue::Bool(false) | DexValue::Null => true,
        DexValue::ObjectRef(0) => true,
        DexValue::Byte(0) | DexValue::Short(0) | DexValue::Char(0) => true,
        _ => false,
    }
}

fn apply_branch(pc: usize, offset: isize, len: usize) -> ZydraResult<usize> {
    let target = (pc as isize) + offset;
    if target < 0 || (target as usize) >= len {
        return Err(ZydraError::Format(format!(
            "branch target {target} out of bounds (pc={pc}, offset={offset}, len={len})"
        )));
    }
    Ok(target as usize)
}

fn eval_int_binop(sub_op: u8, a: i32, b: i32) -> ZydraResult<i32> {
    match sub_op {
        0 => Ok(a.wrapping_add(b)),
        1 => Ok(a.wrapping_sub(b)),
        2 => Ok(a.wrapping_mul(b)),
        3 => {
            if b == 0 {
                return Err(ZydraError::Runtime(
                    "ArithmeticException: divide by zero".into(),
                ));
            }
            Ok(a.wrapping_div(b))
        }
        4 => {
            if b == 0 {
                return Err(ZydraError::Runtime(
                    "ArithmeticException: remainder by zero".into(),
                ));
            }
            Ok(a.wrapping_rem(b))
        }
        5 => Ok(a & b),
        6 => Ok(a | b),
        7 => Ok(a ^ b),
        8 => Ok(a.wrapping_shl((b & 0x1f) as u32)),
        9 => Ok(a.wrapping_shr((b & 0x1f) as u32)),
        10 => Ok(((a as u32).wrapping_shr((b & 0x1f) as u32)) as i32),
        _ => Err(ZydraError::Runtime(format!("unknown int binop {sub_op}"))),
    }
}

fn eval_int_lit_op(sub_op: u8, a: i32, lit: i32) -> ZydraResult<i32> {
    match sub_op {
        0 => Ok(a.wrapping_add(lit)), // add-int/lit*
        1 => Ok(lit.wrapping_sub(a)), // rsub-int
        2 => Ok(a.wrapping_mul(lit)), // mul-int/lit*
        3 => {
            if lit == 0 {
                return Err(ZydraError::Runtime(
                    "ArithmeticException: divide by zero".into(),
                ));
            }
            Ok(a.wrapping_div(lit))
        }
        4 => {
            if lit == 0 {
                return Err(ZydraError::Runtime(
                    "ArithmeticException: remainder by zero".into(),
                ));
            }
            Ok(a.wrapping_rem(lit))
        }
        5 => Ok(a & lit),
        6 => Ok(a | lit),
        7 => Ok(a ^ lit),
        8 => Ok(a.wrapping_shl((lit & 0x1f) as u32)),
        9 => Ok(a.wrapping_shr((lit & 0x1f) as u32)),
        10 => Ok(((a as u32).wrapping_shr((lit & 0x1f) as u32)) as i32),
        _ => Err(ZydraError::Runtime(format!("unknown int lit op {sub_op}"))),
    }
}

fn is_int_type(desc: &str) -> bool {
    matches!(desc, "I" | "B" | "S" | "C" | "Z")
}

fn default_field_value(desc: &str) -> DexValue {
    match desc {
        "I" => DexValue::Int(0),
        "J" => DexValue::Long(0),
        "Z" => DexValue::Bool(false),
        "B" => DexValue::Byte(0),
        "S" => DexValue::Short(0),
        "C" => DexValue::Char(0),
        "F" => DexValue::Float(0.0),
        "D" => DexValue::Double(0.0),
        _ => DexValue::Null,
    }
}

fn default_array_element(array_desc: &str) -> DexValue {
    let elem = array_desc.strip_prefix('[').unwrap_or(array_desc);
    default_field_value(elem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dex::{DexBuilder, DexFieldRef, DexMethodRef};
    use crate::hooks::HookTracePhase;
    use zydra_types::HookKind;

    // Tiny Dalvik bytecode encoding helpers for crystal-clear tests.
    fn op_10x(op: u8) -> u16 {
        u16::from(op)
    }
    fn op_11x(op: u8, vaa: u8) -> u16 {
        u16::from(op) | (u16::from(vaa) << 8)
    }
    fn op_12x(op: u8, va: u8, vb: u8) -> u16 {
        u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from(vb & 0xf) << 12)
    }
    fn op_11n(op: u8, va: u8, lit4: i8) -> u16 {
        u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from((lit4 as u8) & 0xf) << 12)
    }
    fn op_10t(op: u8, off: i8) -> u16 {
        u16::from(op) | (u16::from(off as u8) << 8)
    }
    fn op_21s(op: u8, vaa: u8, imm: i16) -> [u16; 2] {
        [u16::from(op) | (u16::from(vaa) << 8), imm as u16]
    }
    fn op_21c(op: u8, vaa: u8, idx: u16) -> [u16; 2] {
        [u16::from(op) | (u16::from(vaa) << 8), idx]
    }
    fn op_22c(op: u8, va: u8, vb: u8, idx: u16) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from(vb & 0xf) << 12),
            idx,
        ]
    }
    fn op_22t(op: u8, va: u8, vb: u8, off: i16) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(va & 0xf) << 8) | (u16::from(vb & 0xf) << 12),
            off as u16,
        ]
    }
    fn op_21t(op: u8, vaa: u8, off: i16) -> [u16; 2] {
        [u16::from(op) | (u16::from(vaa) << 8), off as u16]
    }
    fn op_23x(op: u8, vaa: u8, vbb: u8, vcc: u8) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(vaa) << 8),
            u16::from(vbb) | (u16::from(vcc) << 8),
        ]
    }
    fn op_22b(op: u8, vaa: u8, vbb: u8, lit8: i8) -> [u16; 2] {
        [
            u16::from(op) | (u16::from(vaa) << 8),
            u16::from(vbb) | (u16::from(lit8 as u8) << 8),
        ]
    }
    fn op_35c(op: u8, method_idx: u16, args: &[u8]) -> [u16; 3] {
        let count = args.len() as u16;
        let c = u16::from(*args.first().unwrap_or(&0) & 0xf);
        let d = u16::from(*args.get(1).unwrap_or(&0) & 0xf);
        let e = u16::from(*args.get(2).unwrap_or(&0) & 0xf);
        let f = u16::from(*args.get(3).unwrap_or(&0) & 0xf);
        let g = u16::from(*args.get(4).unwrap_or(&0) & 0xf);
        [
            u16::from(op) | (g << 8) | (count << 12),
            method_idx,
            c | (d << 4) | (e << 8) | (f << 12),
        ]
    }

    #[test]
    fn parses_binary_dex_035_and_executes_fibonacci_loop() {
        // Compute fib(n) iteratively in real Dalvik bytecode inside a binary DEX 035 file:
        // registers_size = 5, ins_size = 1 -> n is in v4.
        // v0 = a = 0, v1 = b = 1, v2 = i = 0, v3 = tmp
        // pc 0: const/4 v0, 0
        // pc 1: const/4 v1, 1
        // pc 2: const/4 v2, 0
        // pc 3..5: if-ge v2, v4, +6  (target = pc 9)
        // pc 5..7: add-int v3, v0, v1
        // pc 7: move v0, v1
        // pc 8: move v1, v3  -- wait let's put add-int/lit8 & goto cleanly!
        // Let's trace exact code-unit PCs:
        // pc 0 (1u): const/4 v0, 0
        // pc 1 (1u): const/4 v1, 1
        // pc 2 (1u): const/4 v2, 0
        // pc 3 (2u): if-ge v2, v4, +7  -> target = 3 + 7 = 10
        // pc 5 (2u): add-int v3, v0, v1
        // pc 7 (1u): move v0, v1
        // pc 8 (1u): move v1, v3
        // Wait: increment v2 before goto:
        // pc 5 (2u): add-int v3, v0, v1
        // pc 7 (1u): move v0, v1
        // pc 8 (1u): move v1, v3
        // pc 9 (2u): add-int/lit8 v2, v2, 1
        // pc 11 (1u): goto -8  -> target = 11 - 8 = 3
        // pc 12 (1u): return v0
        // So at pc 3, offset to pc 12 is +9!
        let mut insns = Vec::new();
        insns.push(op_11n(0x12, 0, 0)); // pc 0
        insns.push(op_11n(0x12, 1, 1)); // pc 1
        insns.push(op_11n(0x12, 2, 0)); // pc 2
        insns.extend_from_slice(&op_22t(0x35, 2, 4, 9)); // pc 3..5 -> target 12
        insns.extend_from_slice(&op_23x(0x90, 3, 0, 1)); // pc 5..7
        insns.push(op_12x(0x01, 0, 1)); // pc 7
        insns.push(op_12x(0x01, 1, 3)); // pc 8
        insns.extend_from_slice(&op_22b(0xd8, 2, 2, 1)); // pc 9..11
        insns.push(op_10t(0x28, -8)); // pc 11 -> target 3
        insns.push(op_11x(0x0f, 0)); // pc 12

        let mut builder = DexBuilder::new();
        let fib_idx = builder.intern_method("Lcom/example/Algo;", "fib", "I", &["I"]);
        builder.add_class(
            "Lcom/example/Algo;",
            "Ljava/lang/Object;",
            vec![(
                fib_idx,
                0x0009, // public static
                Some(DexCodeItem {
                    registers_size: 5,
                    ins_size: 1,
                    outs_size: 0,
                    tries_size: 0,
                    debug_info_off: 0,
                    insns,
                }),
            )],
            vec![],
        );
        let dex_bytes = builder.build();

        let mut vm = RustDexVm::new(4 * 1024 * 1024);
        let count = vm.load_dex_bytes("classes.dex", &dex_bytes).unwrap();
        assert_eq!(count, 1);

        let res = vm
            .invoke_method("Lcom/example/Algo;", "fib", "(I)I", &[DexValue::Int(10)])
            .unwrap();
        assert_eq!(res, DexValue::Int(55));

        let res2 = vm
            .invoke_method("com.example.Algo", "fib", "(I)I", &[DexValue::Int(12)])
            .unwrap();
        assert_eq!(res2, DexValue::Int(144));
    }

    #[test]
    fn executes_objects_fields_statics_arrays_and_strings() {
        let mut pool = DexConstantPool::default();
        pool.types.push("Lcom/example/Counter;".into()); // type 0
        pool.types.push("[I".into()); // type 1
        pool.types.push("Ljava/lang/StringBuilder;".into()); // type 2
        pool.strings.push("sum=".into()); // str 0
        pool.fields.push(DexFieldRef {
            class_descriptor: "Lcom/example/Counter;".into(),
            type_descriptor: "I".into(),
            name: "value".into(),
        }); // field 0
        pool.fields.push(DexFieldRef {
            class_descriptor: "Lcom/example/Counter;".into(),
            type_descriptor: "I".into(),
            name: "sTotal".into(),
        }); // field 1
        pool.methods.push(DexMethodRef {
            class_descriptor: "Ljava/lang/StringBuilder;".into(),
            proto_descriptor: "()V".into(),
            name: "<init>".into(),
        }); // method 0
        pool.methods.push(DexMethodRef {
            class_descriptor: "Ljava/lang/StringBuilder;".into(),
            proto_descriptor: "(Ljava/lang/String;)Ljava/lang/StringBuilder;".into(),
            name: "append".into(),
        }); // method 1
        pool.methods.push(DexMethodRef {
            class_descriptor: "Ljava/lang/StringBuilder;".into(),
            proto_descriptor: "(I)Ljava/lang/StringBuilder;".into(),
            name: "append".into(),
        }); // method 2
        pool.methods.push(DexMethodRef {
            class_descriptor: "Ljava/lang/StringBuilder;".into(),
            proto_descriptor: "()Ljava/lang/String;".into(),
            name: "toString".into(),
        }); // method 3

        let mut insns = Vec::new();
        // v0 = new Counter(); v0.value = 30
        insns.extend_from_slice(&op_21c(0x22, 0, 0));
        insns.extend_from_slice(&op_21s(0x13, 1, 30));
        insns.extend_from_slice(&op_22c(0x59, 1, 0, 0)); // iput v1, v0, field@0
        // sTotal = 12
        insns.extend_from_slice(&op_21s(0x13, 2, 12));
        insns.extend_from_slice(&op_21c(0x67, 2, 1)); // sput v2, field@1
        // v3 = new int[2]; v3[0] = v0.value; v3[1] = sTotal; v4 = v3[0] + v3[1] + v3.length
        insns.push(op_11n(0x12, 4, 2)); // size = 2
        insns.extend_from_slice(&op_22c(0x23, 3, 4, 1)); // new-array v3, v4, [I
        insns.extend_from_slice(&op_22c(0x52, 5, 0, 0)); // iget v5, v0, value
        insns.push(op_11n(0x12, 6, 0));
        insns.extend_from_slice(&op_23x(0x4b, 5, 3, 6)); // aput v5, v3, v6(0)
        insns.extend_from_slice(&op_21c(0x60, 5, 1)); // sget v5, sTotal
        insns.push(op_11n(0x12, 6, 1));
        insns.extend_from_slice(&op_23x(0x4b, 5, 3, 6)); // aput v5, v3, v6(1)
        insns.push(op_11n(0x12, 6, 0));
        insns.extend_from_slice(&op_23x(0x44, 4, 3, 6)); // aget v4, v3, 0 (30)
        insns.push(op_11n(0x12, 6, 1));
        insns.extend_from_slice(&op_23x(0x44, 5, 3, 6)); // aget v5, v3, 1 (12)
        insns.push(op_12x(0xb0, 4, 5)); // add-int/2addr v4, v5 -> 42
        insns.push(op_12x(0x21, 5, 3)); // array-length v5, v3 -> 2
        insns.push(op_12x(0xb0, 4, 5)); // add-int/2addr v4, v5 -> 44

        // Build String "sum=44" via StringBuilder
        insns.extend_from_slice(&op_21c(0x22, 0, 2)); // new StringBuilder
        insns.extend_from_slice(&op_35c(0x70, 0, &[0])); // invoke-direct <init>
        insns.extend_from_slice(&op_21c(0x1a, 1, 0)); // const-string "sum="
        insns.extend_from_slice(&op_35c(0x6e, 1, &[0, 1])); // append("sum=")
        insns.extend_from_slice(&op_35c(0x6e, 2, &[0, 4])); // append(44)
        insns.extend_from_slice(&op_35c(0x6e, 3, &[0])); // toString()
        insns.push(op_11x(0x0c, 2)); // move-result-object v2
        insns.push(op_11x(0x11, 2)); // return-object v2

        let mut vm = RustDexVm::new(4 * 1024 * 1024);
        vm.register_ir_method(IrMethod {
            class_descriptor: "Lcom/example/Demo;".into(),
            method_name: "run".into(),
            proto_descriptor: "()Ljava/lang/String;".into(),
            registers_size: 8,
            ins_size: 0,
            insns,
            pool,
        });

        let ret = vm
            .invoke_method("Lcom/example/Demo;", "run", "()Ljava/lang/String;", &[])
            .unwrap();
        assert_eq!(vm.read_string(&ret).unwrap(), "sum=44");
        assert_eq!(
            vm.get_static_field("Lcom/example/Counter;", "sTotal"),
            DexValue::Int(12)
        );
    }

    #[test]
    fn libcore_collections_math_and_custom_native_work() {
        let mut vm = RustDexVm::new(4 * 1024 * 1024);

        // HashMap
        let map = vm.heap_mut().alloc_instance("Ljava/util/HashMap;").unwrap();
        vm.invoke_method(
            "Ljava/util/HashMap;",
            "<init>",
            "()V",
            &[map.to_dex_value()],
        )
        .unwrap();
        vm.invoke_method(
            "Ljava/util/HashMap;",
            "put",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[
                map.to_dex_value(),
                DexValue::String("token".into()),
                DexValue::Int(777),
            ],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_method(
                "Ljava/util/HashMap;",
                "get",
                "(Ljava/lang/Object;)Ljava/lang/Object;",
                &[map.to_dex_value(), DexValue::String("token".into())],
            )
            .unwrap(),
            DexValue::Int(777)
        );
        assert_eq!(
            vm.invoke_method("Ljava/util/HashMap;", "size", "()I", &[map.to_dex_value()])
                .unwrap(),
            DexValue::Int(1)
        );

        // ArrayList
        let list = vm.heap_mut().alloc_instance("Ljava/util/ArrayList;").unwrap();
        vm.invoke_method(
            "Ljava/util/ArrayList;",
            "<init>",
            "()V",
            &[list.to_dex_value()],
        )
        .unwrap();
        vm.invoke_method(
            "Ljava/util/ArrayList;",
            "add",
            "(Ljava/lang/Object;)Z",
            &[list.to_dex_value(), DexValue::String("first".into())],
        )
        .unwrap();
        assert_eq!(
            vm.invoke_method(
                "Ljava/util/ArrayList;",
                "get",
                "(I)Ljava/lang/Object;",
                &[list.to_dex_value(), DexValue::Int(0)],
            )
            .unwrap(),
            DexValue::String("first".into())
        );

        // Math & System
        assert_eq!(
            vm.invoke_method("Ljava/lang/Math;", "max", "(II)I", &[DexValue::Int(7), DexValue::Int(19)])
                .unwrap(),
            DexValue::Int(19)
        );
        let vm_name = vm
            .invoke_method(
                "Ljava/lang/System;",
                "getProperty",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[DexValue::String("java.vm.name".into())],
            )
            .unwrap();
        assert_eq!(vm_name, DexValue::String("ZydraVM".into()));

        // Custom JNI native method
        vm.register_native(
            "Lcom/example/NativeBridge;",
            "secretMul",
            "(II)I",
            Box::new(|args| {
                let a = args[0].as_i32().unwrap();
                let b = args[1].as_i32().unwrap();
                Ok(DexValue::Int(a * b))
            }),
        );
        assert_eq!(
            vm.invoke_method(
                "Lcom/example/NativeBridge;",
                "secretMul",
                "(II)I",
                &[DexValue::Int(6), DexValue::Int(7)],
            )
            .unwrap(),
            DexValue::Int(42)
        );
    }

    #[test]
    fn runtime_hooks_trace_return_overrides_and_ssl_pinning_bypass() {
        let mut vm = RustDexVm::new(4 * 1024 * 1024);

        // Register a method returning false (simulating failed cert pinning check).
        vm.register_ir_method(IrMethod {
            class_descriptor: "Lokhttp3/CertificatePinner;".into(),
            method_name: "check".into(),
            proto_descriptor: "(Ljava/lang/String;)Z".into(),
            registers_size: 2,
            ins_size: 1,
            insns: vec![op_11n(0x12, 0, 0), op_11x(0x0f, 0)], // const/4 v0, 0; return v0
            pool: DexConstantPool::default(),
        });

        // Register a simple adder for Trace + ReturnInt tests.
        vm.register_ir_method(IrMethod {
            class_descriptor: "Lcom/example/Calc;".into(),
            method_name: "add".into(),
            proto_descriptor: "(II)I".into(),
            registers_size: 3,
            ins_size: 2,
            insns: vec![
                op_23x(0x90, 0, 1, 2)[0],
                op_23x(0x90, 0, 1, 2)[1],
                op_11x(0x0f, 0),
            ],
            pool: DexConstantPool::default(),
        });

        // Without hook, CertificatePinner.check returns 0 (false).
        assert_eq!(
            vm.invoke_method(
                "Lokhttp3/CertificatePinner;",
                "check",
                "(Ljava/lang/String;)Z",
                &[DexValue::String("api.example.com".into())],
            )
            .unwrap(),
            DexValue::Int(0)
        );

        // Install global wildcard SSL pinning bypass hook.
        vm.install_hook(HookSpec {
            id: "ssl-bypass".into(),
            class_name: "*".into(),
            method_name: "*".into(),
            descriptor: None,
            hook: HookKind::SslPinningBypass,
            enabled: true,
        })
        .unwrap();

        assert_eq!(
            vm.invoke_method(
                "Lokhttp3/CertificatePinner;",
                "check",
                "(Ljava/lang/String;)Z",
                &[DexValue::String("api.example.com".into())],
            )
            .unwrap(),
            DexValue::Bool(true)
        );

        // Install Trace hook on Calc.add.
        vm.install_hook(HookSpec {
            id: "trace-add".into(),
            class_name: "com.example.Calc".into(),
            method_name: "add".into(),
            descriptor: None,
            hook: HookKind::Trace,
            enabled: true,
        })
        .unwrap();
        assert_eq!(
            vm.invoke_method(
                "Lcom/example/Calc;",
                "add",
                "(II)I",
                &[DexValue::Int(10), DexValue::Int(20)],
            )
            .unwrap(),
            DexValue::Int(30)
        );

        let traces = vm.hook_trace_events();
        assert!(traces
            .iter()
            .any(|e| e.hook_id == "ssl-bypass" && e.phase == HookTracePhase::Intercepted));
        assert!(traces
            .iter()
            .any(|e| e.hook_id == "trace-add" && e.phase == HookTracePhase::Entry));
        assert!(traces.iter().any(|e| {
            e.hook_id == "trace-add"
                && e.phase == HookTracePhase::Exit
                && e.return_value == Some(DexValue::Int(30))
        }));

        // Install ReturnInt override and verify.
        vm.install_hook(HookSpec {
            id: "override-add".into(),
            class_name: "Lcom/example/Calc;".into(),
            method_name: "add".into(),
            descriptor: None,
            hook: HookKind::ReturnInt { value: 999 },
            enabled: true,
        })
        .unwrap();
        assert_eq!(
            vm.invoke_method(
                "Lcom/example/Calc;",
                "add",
                "(II)I",
                &[DexValue::Int(1), DexValue::Int(2)],
            )
            .unwrap(),
            DexValue::Int(999)
        );
        assert_eq!(vm.list_hooks().len(), 3);
        vm.remove_hook("override-add").unwrap();
        assert_eq!(vm.list_hooks().len(), 2);
    }

    #[test]
    fn bytecode_allocation_enforces_gc_heap_cap_and_tracks_hot_methods() {
        let mut pool = DexConstantPool::default();
        pool.types.push("[I".into());

        // Allocate an int[100] (1632+ bytes) inside a 256-byte heap -> ResourceExhausted.
        let mut insns = Vec::new();
        insns.extend_from_slice(&op_21s(0x13, 0, 100));
        insns.extend_from_slice(&op_22c(0x23, 1, 0, 0));
        insns.push(op_10x(0x0e));

        let mut vm = RustDexVm::new(256);
        vm.register_ir_method(IrMethod {
            class_descriptor: "Lcom/example/Oom;".into(),
            method_name: "boom".into(),
            proto_descriptor: "()V".into(),
            registers_size: 2,
            ins_size: 0,
            insns,
            pool,
        });

        let err = vm
            .invoke_method("Lcom/example/Oom;", "boom", "()V", &[])
            .unwrap_err();
        assert!(matches!(err, ZydraError::ResourceExhausted(_)));

        // Hot-method promotion tracking
        let mut vm2 = RustDexVm::new(1024 * 1024);
        vm2.set_jit_threshold(5);
        vm2.register_ir_method(IrMethod {
            class_descriptor: "Lcom/example/Hot;".into(),
            method_name: "inc".into(),
            proto_descriptor: "(I)I".into(),
            registers_size: 2,
            ins_size: 1,
            insns: vec![
                op_22b(0xd8, 0, 1, 1)[0],
                op_22b(0xd8, 0, 1, 1)[1],
                op_11x(0x0f, 0),
            ],
            pool: DexConstantPool::default(),
        });
        for i in 0..5 {
            let v = vm2
                .invoke_method("Lcom/example/Hot;", "inc", "(I)I", &[DexValue::Int(i)])
                .unwrap();
            assert_eq!(v, DexValue::Int(i + 1));
        }
        assert_eq!(vm2.invocation_count("Lcom/example/Hot;", "inc", "(I)I"), 5);
        let hot = vm2.hot_methods();
        assert_eq!(hot.len(), 1);
        assert_eq!(hot[0].key.method_name, "inc");
    }

    #[test]
    fn covers_branch_zero_div_return_hooks_safepoints_and_bad_dex() {
        let mut vm = RustDexVm::new(1024 * 1024);

        // Invalid DEX rejected cleanly
        let err = vm.load_dex_bytes("bad.dex", b"not-a-dex").unwrap_err();
        assert!(matches!(err, ZydraError::Format(_)));

        // Method using if-eqz, const (32-bit), sub-int, mul-int, div-int:
        // if (v1 == 0) return -1; else return (v1 * 10 - 4) / 2;
        // registers_size = 3, ins_size = 1 -> arg in v2
        let mut insns = Vec::new();
        insns.extend_from_slice(&op_21t(0x38, 2, 11)); // pc 0..2: if-eqz v2 -> pc 11
        // v0 = 100000 via 32-bit const (0x14), then sub 99990 -> 10 (tests 31i const & sub-int)
        insns.push(u16::from(0x14u8) | (0u16 << 8)); // pc 2: const v0, 100_000
        insns.push((100_000u32 & 0xffff) as u16); // pc 3
        insns.push((100_000u32 >> 16) as u16); // pc 4
        insns.push(u16::from(0x14u8) | (1u16 << 8)); // pc 5: const v1, 99_990
        insns.push((99_990u32 & 0xffff) as u16); // pc 6
        insns.push((99_990u32 >> 16) as u16); // pc 7
        insns.extend_from_slice(&op_23x(0x91, 0, 0, 1)); // pc 8..10: sub-int v0, v0, v1 -> 10
        insns.push(op_10t(0x28, 4)); // pc 10: goto +4 -> pc 14
        // pc 11: zero branch
        insns.push(op_11n(0x12, 0, -1)); // pc 11: const/4 v0, -1
        insns.push(op_11x(0x0f, 0)); // pc 12: return v0
        insns.push(op_10x(0x00)); // pc 13: nop
        // pc 14: v0 = (v2 * v0 - 4) / 2
        insns.extend_from_slice(&op_23x(0x92, 0, 2, 0)); // pc 14..16: mul-int v0, v2, v0
        insns.push(op_11n(0x12, 1, 4)); // pc 16: const/4 v1, 4
        insns.push(op_12x(0xb1, 0, 1)); // pc 17: sub-int/2addr v0, v1
        insns.push(op_11n(0x12, 1, 2)); // pc 18: const/4 v1, 2
        insns.extend_from_slice(&op_23x(0x93, 0, 0, 1)); // pc 19..21: div-int v0, v0, v1
        insns.push(op_11x(0x0f, 0)); // pc 21: return v0

        vm.register_ir_method(IrMethod {
            class_descriptor: "Lcom/example/MathOps;".into(),
            method_name: "compute".into(),
            proto_descriptor: "(I)I".into(),
            registers_size: 3,
            ins_size: 1,
            insns,
            pool: DexConstantPool::default(),
        });

        let steps = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let steps_clone = std::sync::Arc::clone(&steps);
        vm.set_safepoint_callback(Box::new(move |_ctx| {
            steps_clone.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        }));

        assert_eq!(
            vm.invoke_method("Lcom/example/MathOps;", "compute", "(I)I", &[DexValue::Int(0)])
                .unwrap(),
            DexValue::Int(-1)
        );
        assert_eq!(
            vm.invoke_method("Lcom/example/MathOps;", "compute", "(I)I", &[DexValue::Int(6)])
                .unwrap(),
            DexValue::Int(28)
        );
        assert!(steps.load(std::sync::atomic::Ordering::Relaxed) > 5);

        // Test ReturnBool, ReturnNull, ReturnString hooks
        vm.install_hook(HookSpec {
            id: "ret-bool".into(),
            class_name: "Lcom/example/Flags;".into(),
            method_name: "isPro".into(),
            descriptor: None,
            hook: HookKind::ReturnBool { value: true },
            enabled: true,
        })
        .unwrap();
        assert_eq!(
            vm.invoke_method("Lcom/example/Flags;", "isPro", "()Z", &[])
                .unwrap(),
            DexValue::Bool(true)
        );

        vm.install_hook(HookSpec {
            id: "ret-null".into(),
            class_name: "Lcom/example/Flags;".into(),
            method_name: "getBanner".into(),
            descriptor: None,
            hook: HookKind::ReturnNull,
            enabled: true,
        })
        .unwrap();
        assert_eq!(
            vm.invoke_method("Lcom/example/Flags;", "getBanner", "()Ljava/lang/String;", &[])
                .unwrap(),
            DexValue::Null
        );

        vm.install_hook(HookSpec {
            id: "ret-str".into(),
            class_name: "Lcom/example/Flags;".into(),
            method_name: "getDeviceId".into(),
            descriptor: None,
            hook: HookKind::ReturnString {
                value: "spoofed-id".into(),
            },
            enabled: true,
        })
        .unwrap();
        assert_eq!(
            vm.invoke_method("Lcom/example/Flags;", "getDeviceId", "()Ljava/lang/String;", &[])
                .unwrap(),
            DexValue::String("spoofed-id".into())
        );
    }
}
