//! Shared `DebugSessionState` queried by both [`crate::JdwpServer`] and `zydra-interp` safepoints.

use crate::protocol::{event_kind, type_tag, CLASS_STATUS_READY};
use parking_lot::RwLock;
use std::collections::BTreeMap;
use zydra_abi::DexValue;
use zydra_types::HookSpec;

/// Registered DEX class exposed to JDWP debuggers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugClassInfo {
    pub type_id: u64,
    pub ref_type_tag: u8,
    pub signature: String,
    pub status: i32,
}

/// Code location `(type_tag, class_id, method_id, pc_index)` in JDWP coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DebugLocation {
    pub type_tag: u8,
    pub class_id: u64,
    pub method_id: u64,
    pub index: u64,
}

/// Active stack frame on a VM thread exposed via `ThreadReference.Frames` & `StackFrame.GetValues`.
#[derive(Debug, Clone, PartialEq)]
pub struct DebugStackFrame {
    pub frame_id: u64,
    pub location: DebugLocation,
    pub locals: BTreeMap<i32, DexValue>,
}

/// JDWP thread status constants.
pub const THREAD_STATUS_ZOMBIE: i32 = 0;
pub const THREAD_STATUS_RUNNING: i32 = 1;
pub const THREAD_STATUS_SLEEPING: i32 = 2;
pub const THREAD_STATUS_MONITOR: i32 = 3;
pub const THREAD_STATUS_WAIT: i32 = 4;

/// Registered VM thread exposed to JDWP debuggers.
#[derive(Debug, Clone, PartialEq)]
pub struct DebugThreadInfo {
    pub thread_id: u64,
    pub name: String,
    pub status: i32,
    pub suspend_count: u32,
    pub frames: Vec<DebugStackFrame>,
}

/// Parsed `EventRequest.Set` modifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventModifier {
    Count(i32),
    ThreadOnly(u64),
    ClassOnly(u64),
    ClassMatch(String),
    ClassExclude(String),
    LocationOnly(DebugLocation),
    ExceptionOnly {
        ref_type_id: u64,
        caught: bool,
        uncaught: bool,
    },
    FieldOnly {
        declaring_class_id: u64,
        field_id: u64,
    },
    Step {
        thread_id: u64,
        size: i32,
        depth: i32,
    },
    InstanceOnly(u64),
    SourceNameMatch(String),
}

/// Active JDWP event request installed via `EventRequest.Set`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRequestRecord {
    pub request_id: i32,
    pub event_kind: u8,
    pub suspend_policy: u8,
    pub modifiers: Vec<EventModifier>,
}

impl EventRequestRecord {
    /// Extract the target [`DebugLocation`] if this is a breakpoint with a `LocationOnly` modifier.
    pub fn breakpoint_location(&self) -> Option<DebugLocation> {
        if self.event_kind != event_kind::BREAKPOINT {
            return None;
        }
        self.modifiers.iter().find_map(|m| match *m {
            EventModifier::LocationOnly(loc) => Some(loc),
            _ => None,
        })
    }
}

#[derive(Debug)]
struct InnerState {
    vm_suspend_count: u32,
    next_class_id: u64,
    next_thread_id: u64,
    next_request_id: i32,
    classes: BTreeMap<u64, DebugClassInfo>,
    threads: BTreeMap<u64, DebugThreadInfo>,
    event_requests: BTreeMap<i32, EventRequestRecord>,
    hooks: BTreeMap<String, HookSpec>,
}

impl Default for InnerState {
    fn default() -> Self {
        let mut threads = BTreeMap::new();
        threads.insert(
            1,
            DebugThreadInfo {
                thread_id: 1,
                name: "main".to_string(),
                status: THREAD_STATUS_RUNNING,
                suspend_count: 0,
                frames: Vec::new(),
            },
        );
        Self {
            vm_suspend_count: 0,
            next_class_id: 100,
            next_thread_id: 2,
            next_request_id: 1,
            classes: BTreeMap::new(),
            threads,
            event_requests: BTreeMap::new(),
            hooks: BTreeMap::new(),
        }
    }
}

/// Thread-safe debug session state shared between [`crate::JdwpServer`] and the VM interpreter.
#[derive(Debug, Default)]
pub struct DebugSessionState {
    inner: RwLock<InnerState>,
}

impl DebugSessionState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_suspended(&self) -> bool {
        self.inner.read().vm_suspend_count > 0
    }

    pub fn suspend_vm(&self) {
        let mut g = self.inner.write();
        g.vm_suspend_count = g.vm_suspend_count.saturating_add(1);
        for t in g.threads.values_mut() {
            t.suspend_count = t.suspend_count.saturating_add(1);
        }
    }

    pub fn resume_vm(&self) {
        let mut g = self.inner.write();
        g.vm_suspend_count = g.vm_suspend_count.saturating_sub(1);
        for t in g.threads.values_mut() {
            t.suspend_count = t.suspend_count.saturating_sub(1);
        }
    }

    /// Register a loaded class signature (e.g. `"Lcom/example/Main;"`) and return its `type_id`.
    pub fn register_class(&self, signature: impl Into<String>) -> u64 {
        let sig = signature.into();
        let mut g = self.inner.write();
        if let Some(existing) = g.classes.values().find(|c| c.signature == sig) {
            return existing.type_id;
        }
        let id = g.next_class_id;
        g.next_class_id += 1;
        let tag = if sig.starts_with('[') {
            type_tag::ARRAY
        } else {
            type_tag::CLASS
        };
        g.classes.insert(
            id,
            DebugClassInfo {
                type_id: id,
                ref_type_tag: tag,
                signature: sig,
                status: CLASS_STATUS_READY,
            },
        );
        id
    }

    pub fn classes_by_signature(&self, signature: &str) -> Vec<DebugClassInfo> {
        self.inner
            .read()
            .classes
            .values()
            .filter(|c| c.signature == signature)
            .cloned()
            .collect()
    }

    pub fn all_classes(&self) -> Vec<DebugClassInfo> {
        self.inner.read().classes.values().cloned().collect()
    }

    pub fn register_thread(&self, name: impl Into<String>) -> u64 {
        let mut g = self.inner.write();
        let id = g.next_thread_id;
        g.next_thread_id += 1;
        let suspend_count = g.vm_suspend_count;
        g.threads.insert(
            id,
            DebugThreadInfo {
                thread_id: id,
                name: name.into(),
                status: THREAD_STATUS_RUNNING,
                suspend_count,
                frames: Vec::new(),
            },
        );
        id
    }

    pub fn update_thread_frames(&self, thread_id: u64, frames: Vec<DebugStackFrame>) -> bool {
        let mut g = self.inner.write();
        if let Some(t) = g.threads.get_mut(&thread_id) {
            t.frames = frames;
            true
        } else {
            false
        }
    }

    pub fn all_thread_ids(&self) -> Vec<u64> {
        self.inner.read().threads.keys().copied().collect()
    }

    pub fn get_thread(&self, thread_id: u64) -> Option<DebugThreadInfo> {
        self.inner.read().threads.get(&thread_id).cloned()
    }

    /// Install a JDWP event request (breakpoint, method entry, etc.) and return its `request_id`.
    pub fn add_event_request(
        &self,
        kind: u8,
        suspend_policy: u8,
        modifiers: Vec<EventModifier>,
    ) -> i32 {
        let mut g = self.inner.write();
        let req_id = g.next_request_id;
        g.next_request_id = g.next_request_id.wrapping_add(1).max(1);
        g.event_requests.insert(
            req_id,
            EventRequestRecord {
                request_id: req_id,
                event_kind: kind,
                suspend_policy,
                modifiers,
            },
        );
        req_id
    }

    /// Clear a previously installed JDWP event request matching `(event_kind, request_id)`.
    pub fn clear_event_request(&self, kind: u8, request_id: i32) -> bool {
        let mut g = self.inner.write();
        match g.event_requests.get(&request_id) {
            Some(rec) if rec.event_kind == kind => {
                g.event_requests.remove(&request_id);
                true
            }
            _ => false,
        }
    }

    pub fn clear_all_breakpoints(&self) -> usize {
        let mut g = self.inner.write();
        let before = g.event_requests.len();
        g.event_requests
            .retain(|_, rec| rec.event_kind != event_kind::BREAKPOINT);
        before - g.event_requests.len()
    }

    pub fn list_event_requests(&self) -> Vec<EventRequestRecord> {
        self.inner.read().event_requests.values().cloned().collect()
    }

    /// Safepoint query called by `zydra-interp` to test whether a breakpoint matches `(class_id, method_id, pc)`.
    pub fn should_break(&self, class_id: u64, method_id: u64, pc: u64) -> Option<i32> {
        let g = self.inner.read();
        for rec in g.event_requests.values() {
            if let Some(loc) = rec.breakpoint_location() {
                if loc.class_id == class_id && loc.method_id == method_id && loc.index == pc {
                    return Some(rec.request_id);
                }
            }
        }
        None
    }

    /// Safepoint query called by `zydra-interp` to test whether a `MethodEntry` request matches `class_signature`.
    pub fn matches_method_entry(&self, class_signature: &str) -> Option<i32> {
        let g = self.inner.read();
        for rec in g.event_requests.values() {
            if rec.event_kind != event_kind::METHOD_ENTRY {
                continue;
            }
            if rec.modifiers.is_empty() {
                return Some(rec.request_id);
            }
            for m in &rec.modifiers {
                if let EventModifier::ClassMatch(pat) = m {
                    if wildcard_match(pat, class_signature) {
                        return Some(rec.request_id);
                    }
                }
            }
        }
        None
    }

    pub fn add_hook(&self, hook: HookSpec) {
        self.inner.write().hooks.insert(hook.id.clone(), hook);
    }

    pub fn remove_hook(&self, hook_id: &str) -> bool {
        self.inner.write().hooks.remove(hook_id).is_some()
    }

    pub fn list_hooks(&self) -> Vec<HookSpec> {
        self.inner.read().hooks.values().cloned().collect()
    }
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return text.starts_with(prefix);
    }
    if let Some(suffix) = pattern.strip_prefix('*') {
        return text.ends_with(suffix);
    }
    pattern == text
}
