//! Runtime instrumentation hook engine & bounded trace ring buffer for `RustDexVm`.

use std::collections::{BTreeMap, VecDeque};
use zydra_abi::DexValue;
use zydra_types::{HookKind, HookSpec, ZydraError, ZydraResult};

pub const DEFAULT_HOOK_TRACE_CAPACITY: usize = 1024;

/// Normalize class names like `java.lang.String`, `java/lang/String`, or `Ljava/lang/String;`
/// into canonical DEX descriptor format (`Ljava/lang/String;`). Wildcards (`*`) are preserved.
pub fn normalize_class_descriptor(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed.starts_with('[') {
        return trimmed.to_string();
    }
    if trimmed.starts_with('L') && trimmed.ends_with(';') {
        return trimmed.replace('.', "/");
    }
    format!("L{};", trimmed.replace('.', "/"))
}

/// Phase of a hook trace record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookTracePhase {
    Entry,
    Exit,
    Intercepted,
}

/// Single event recorded into the VM's bounded hook trace ring buffer.
#[derive(Debug, Clone, PartialEq)]
pub struct HookTraceEvent {
    pub seq: u64,
    pub hook_id: String,
    pub phase: HookTracePhase,
    pub class_descriptor: String,
    pub method_name: String,
    pub proto_descriptor: String,
    pub args: Vec<DexValue>,
    pub return_value: Option<DexValue>,
}

/// Outcome of evaluating installed hooks on method entry.
#[derive(Debug, Clone)]
pub enum HookEntryDecision {
    /// Proceed with method execution; emit exit trace events for `trace_hook_ids` on return.
    Proceed { trace_hook_ids: Vec<String> },
    /// Short-circuit the method immediately and return `value`.
    ShortCircuit { hook_id: String, value: DexValue },
}

/// Runtime hook registry and ring-buffer trace logger.
#[derive(Debug)]
pub struct HookEngine {
    hooks: BTreeMap<String, HookSpec>,
    trace_log: VecDeque<HookTraceEvent>,
    trace_capacity: usize,
    next_seq: u64,
}

impl Default for HookEngine {
    fn default() -> Self {
        Self::new(DEFAULT_HOOK_TRACE_CAPACITY)
    }
}

impl HookEngine {
    pub fn new(trace_capacity: usize) -> Self {
        Self {
            hooks: BTreeMap::new(),
            trace_log: VecDeque::with_capacity(trace_capacity.min(1024)),
            trace_capacity: trace_capacity.max(1),
            next_seq: 1,
        }
    }

    pub fn install(&mut self, hook: HookSpec) -> ZydraResult<()> {
        if hook.id.trim().is_empty() {
            return Err(ZydraError::Usage("hook id cannot be empty".into()));
        }
        self.hooks.insert(hook.id.clone(), hook);
        Ok(())
    }

    pub fn remove(&mut self, hook_id: &str) -> ZydraResult<()> {
        self.hooks
            .remove(hook_id)
            .map(|_| ())
            .ok_or_else(|| ZydraError::NotFound(format!("hook '{hook_id}' not found")))
    }

    pub fn list(&self) -> Vec<HookSpec> {
        self.hooks.values().cloned().collect()
    }

    pub fn trace_events(&self) -> Vec<HookTraceEvent> {
        self.trace_log.iter().cloned().collect()
    }

    pub fn clear_trace(&mut self) {
        self.trace_log.clear();
    }

    /// Evaluate hooks at method entry.
    pub fn on_method_entry(
        &mut self,
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        args: &[DexValue],
    ) -> HookEntryDecision {
        let mut trace_hook_ids = Vec::new();
        let mut short_circuit: Option<(String, DexValue)> = None;

        for hook in self.hooks.values() {
            if !hook.enabled {
                continue;
            }
            if !hook_matches(hook, class_descriptor, method_name, proto_descriptor) {
                continue;
            }
            match &hook.hook {
                HookKind::Trace => {
                    trace_hook_ids.push(hook.id.clone());
                }
                HookKind::ReturnBool { value } => {
                    short_circuit = Some((hook.id.clone(), DexValue::Bool(*value)));
                    break;
                }
                HookKind::ReturnInt { value } => {
                    short_circuit = Some((hook.id.clone(), DexValue::Int(*value)));
                    break;
                }
                HookKind::ReturnNull => {
                    short_circuit = Some((hook.id.clone(), DexValue::Null));
                    break;
                }
                HookKind::ReturnString { value } => {
                    short_circuit = Some((hook.id.clone(), DexValue::String(value.clone())));
                    break;
                }
                HookKind::SslPinningBypass => {
                    let bypass_val = ssl_bypass_return_value(proto_descriptor);
                    short_circuit = Some((hook.id.clone(), bypass_val));
                    break;
                }
            }
        }

        if let Some((hook_id, value)) = short_circuit {
            self.push_trace(HookTraceEvent {
                seq: self.next_seq,
                hook_id: hook_id.clone(),
                phase: HookTracePhase::Intercepted,
                class_descriptor: class_descriptor.to_string(),
                method_name: method_name.to_string(),
                proto_descriptor: proto_descriptor.to_string(),
                args: args.to_vec(),
                return_value: Some(value.clone()),
            });
            return HookEntryDecision::ShortCircuit { hook_id, value };
        }

        for hook_id in &trace_hook_ids {
            self.push_trace(HookTraceEvent {
                seq: self.next_seq,
                hook_id: hook_id.clone(),
                phase: HookTracePhase::Entry,
                class_descriptor: class_descriptor.to_string(),
                method_name: method_name.to_string(),
                proto_descriptor: proto_descriptor.to_string(),
                args: args.to_vec(),
                return_value: None,
            });
        }

        HookEntryDecision::Proceed { trace_hook_ids }
    }

    /// Record exit trace entries for any `HookKind::Trace` hooks that matched on entry.
    pub fn on_method_exit(
        &mut self,
        trace_hook_ids: &[String],
        class_descriptor: &str,
        method_name: &str,
        proto_descriptor: &str,
        result: &DexValue,
    ) {
        for hook_id in trace_hook_ids {
            self.push_trace(HookTraceEvent {
                seq: self.next_seq,
                hook_id: hook_id.clone(),
                phase: HookTracePhase::Exit,
                class_descriptor: class_descriptor.to_string(),
                method_name: method_name.to_string(),
                proto_descriptor: proto_descriptor.to_string(),
                args: Vec::new(),
                return_value: Some(result.clone()),
            });
        }
    }

    fn push_trace(&mut self, mut event: HookTraceEvent) {
        event.seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        if self.trace_log.len() >= self.trace_capacity {
            self.trace_log.pop_front();
        }
        self.trace_log.push_back(event);
    }
}

fn hook_matches(
    hook: &HookSpec,
    class_descriptor: &str,
    method_name: &str,
    proto_descriptor: &str,
) -> bool {
    if matches!(hook.hook, HookKind::SslPinningBypass)
        && hook.class_name == "*"
        && hook.method_name == "*"
    {
        return is_known_ssl_pinning_method(class_descriptor, method_name);
    }

    let class_ok = if hook.class_name == "*" {
        true
    } else {
        normalize_class_descriptor(&hook.class_name) == class_descriptor
    };
    if !class_ok {
        return false;
    }

    let method_ok = hook.method_name == "*" || hook.method_name == method_name;
    if !method_ok {
        return false;
    }

    if let Some(desc) = &hook.descriptor {
        if desc != "*" && desc != proto_descriptor {
            return false;
        }
    }
    true
}

/// Well-known Android TLS certificate pinning & trust verification methods intercepted
/// when a wildcard `HookKind::SslPinningBypass` hook is installed.
pub fn is_known_ssl_pinning_method(class_descriptor: &str, method_name: &str) -> bool {
    let cls = class_descriptor;
    let is_ssl_class = cls.contains("X509TrustManager")
        || cls.contains("TrustManagerImpl")
        || cls.contains("HostnameVerifier")
        || cls.contains("CertificatePinner")
        || cls.contains("NetworkSecurityTrustManager")
        || cls.contains("PinningTrustManager")
        || cls.contains("SSLContext");
    if !is_ssl_class {
        return false;
    }
    matches!(
        method_name,
        "checkServerTrusted"
            | "checkClientTrusted"
            | "verify"
            | "check"
            | "checkTrustedRecursive"
    )
}

fn ssl_bypass_return_value(proto_descriptor: &str) -> DexValue {
    let ret = proto_descriptor
        .rsplit_once(')')
        .map(|(_, r)| r)
        .unwrap_or("V");
    match ret {
        "V" => DexValue::Void,
        "Z" => DexValue::Bool(true),
        "I" => DexValue::Int(1),
        _ => DexValue::Null,
    }
}
