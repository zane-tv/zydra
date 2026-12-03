//! Per-instance bounded mark-and-sweep Garbage Collected heap for Zydra's DEX VM.
//!
//! Enforces a strict `heap_limit_bytes` memory cap per Android instance so 10-20 concurrent
//! instances fit predictably on a 16 GB Apple Silicon Mac without runaway heap growth.

use std::collections::{BTreeMap, HashMap, HashSet};
use tracing::{debug, trace};
use zydra_abi::DexValue;
use zydra_types::{ZydraError, ZydraResult};

/// Fixed per-object metadata overhead counted toward `heap_limit_bytes`.
const OBJECT_HEADER_BYTES: usize = 32;
/// Fixed per-field entry overhead (BTree node + key string header).
const FIELD_ENTRY_OVERHEAD_BYTES: usize = 24;
/// Fixed size of a primitive or reference `DexValue` slot.
const VALUE_SLOT_BYTES: usize = 16;

/// Opaque handle to a live object in [`GcHeap`].
///
/// Handle `0` is reserved as [`ObjectRef::NULL`] and is never allocated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjectRef(pub u32);

impl ObjectRef {
    pub const NULL: Self = Self(0);

    pub const fn id(self) -> u32 {
        self.0
    }

    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    pub const fn to_dex_value(self) -> DexValue {
        if self.0 == 0 {
            DexValue::Null
        } else {
            DexValue::ObjectRef(self.0)
        }
    }
}

impl From<ObjectRef> for u32 {
    fn from(value: ObjectRef) -> Self {
        value.0
    }
}

impl From<u32> for ObjectRef {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

/// Opaque handle to a weak reference tracked by [`GcHeap`].
///
/// Automatically cleared to `None` whenever its target object is swept during GC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WeakRef(pub u32);

impl WeakRef {
    pub const fn id(self) -> u32 {
        self.0
    }
}

/// Typed Android/Java heap object stored inside [`GcHeap`].
#[derive(Debug, Clone, PartialEq)]
pub enum HeapObject {
    Instance {
        class_name: String,
        fields: BTreeMap<String, DexValue>,
    },
    Array {
        elem_type: String,
        elements: Vec<DexValue>,
    },
    String(String),
}

impl HeapObject {
    /// Deterministic byte-size accounting used to enforce `heap_limit_bytes`.
    pub fn estimated_bytes(&self) -> usize {
        match self {
            Self::Instance { class_name, fields } => {
                let fields_bytes: usize = fields
                    .iter()
                    .map(|(k, v)| {
                        FIELD_ENTRY_OVERHEAD_BYTES
                            .saturating_add(k.len())
                            .saturating_add(dex_value_bytes(v))
                    })
                    .sum();
                OBJECT_HEADER_BYTES
                    .saturating_add(class_name.len())
                    .saturating_add(fields_bytes)
            }
            Self::Array {
                elem_type,
                elements,
            } => {
                let elems_bytes: usize = elements.iter().map(dex_value_bytes).sum();
                OBJECT_HEADER_BYTES
                    .saturating_add(elem_type.len())
                    .saturating_add(elems_bytes)
            }
            Self::String(s) => OBJECT_HEADER_BYTES.saturating_add(s.len()),
        }
    }

    /// Extract outgoing `ObjectRef` edges for reachability tracing.
    fn trace_children(&self, out: &mut Vec<u32>) {
        match self {
            Self::Instance { fields, .. } => {
                for value in fields.values() {
                    if let DexValue::ObjectRef(id) = value {
                        if *id != 0 {
                            out.push(*id);
                        }
                    }
                }
            }
            Self::Array { elements, .. } => {
                for value in elements {
                    if let DexValue::ObjectRef(id) = value {
                        if *id != 0 {
                            out.push(*id);
                        }
                    }
                }
            }
            Self::String(_) => {}
        }
    }
}

fn dex_value_bytes(value: &DexValue) -> usize {
    match value {
        DexValue::String(s) => VALUE_SLOT_BYTES.saturating_add(s.len()),
        _ => VALUE_SLOT_BYTES,
    }
}

/// Statistics returned from a mark-and-sweep collection cycle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GcStats {
    pub collected_objects: usize,
    pub freed_bytes: usize,
    pub live_objects: usize,
    pub used_bytes: usize,
    pub cleared_weak_refs: usize,
    pub total_collections: u64,
}

#[derive(Debug, Clone)]
struct HeapSlot {
    object: HeapObject,
    size_bytes: usize,
}

/// Bounded mark-and-sweep garbage collected heap for a single virtual Android instance.
#[derive(Debug)]
pub struct GcHeap {
    slots: HashMap<u32, HeapSlot>,
    roots: HashSet<u32>,
    weak_refs: HashMap<u32, Option<u32>>,
    next_object_id: u32,
    next_weak_id: u32,
    used_bytes: usize,
    heap_limit_bytes: usize,
    total_collections: u64,
}

impl GcHeap {
    /// Create a bounded heap with an exact hard cap in bytes.
    pub fn new(heap_limit_bytes: usize) -> Self {
        Self {
            slots: HashMap::new(),
            roots: HashSet::new(),
            weak_refs: HashMap::new(),
            next_object_id: 1,
            next_weak_id: 1,
            used_bytes: 0,
            heap_limit_bytes,
            total_collections: 0,
        }
    }

    /// Create a bounded heap capped at `limit_mb` MiB.
    pub fn with_limit_mb(limit_mb: u32) -> Self {
        Self::new((limit_mb as usize).saturating_mul(1024 * 1024))
    }

    pub fn heap_limit_bytes(&self) -> usize {
        self.heap_limit_bytes
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn live_objects(&self) -> usize {
        self.slots.len()
    }

    pub fn total_collections(&self) -> u64 {
        self.total_collections
    }

    pub fn contains(&self, obj_ref: ObjectRef) -> bool {
        !obj_ref.is_null() && self.slots.contains_key(&obj_ref.0)
    }

    /// Add an object handle to the persistent root set.
    pub fn add_root(&mut self, obj_ref: ObjectRef) {
        if !obj_ref.is_null() {
            self.roots.insert(obj_ref.0);
        }
    }

    /// Remove an object handle from the persistent root set.
    pub fn remove_root(&mut self, obj_ref: ObjectRef) {
        self.roots.remove(&obj_ref.0);
    }

    pub fn is_rooted(&self, obj_ref: ObjectRef) -> bool {
        self.roots.contains(&obj_ref.0)
    }

    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    /// Allocate a new [`HeapObject`]. Automatically triggers GC if needed.
    pub fn alloc(&mut self, object: HeapObject) -> ZydraResult<ObjectRef> {
        self.alloc_with_roots(object, &[])
    }

    /// Allocate a new [`HeapObject`], keeping `extra_roots` alive if an automatic GC runs.
    ///
    /// Returns [`ZydraError::ResourceExhausted`] if `used_bytes + object_size > heap_limit_bytes`
    /// even after mark-and-sweep collection.
    pub fn alloc_with_roots(
        &mut self,
        object: HeapObject,
        extra_roots: &[u32],
    ) -> ZydraResult<ObjectRef> {
        let size_bytes = object.estimated_bytes();

        if self.used_bytes.saturating_add(size_bytes) > self.heap_limit_bytes {
            // Also preserve any objects referenced by the incoming object itself during GC.
            let mut protected = Vec::with_capacity(extra_roots.len() + 4);
            protected.extend_from_slice(extra_roots);
            object.trace_children(&mut protected);
            let stats = self.collect(&protected);
            debug!(
                collected = stats.collected_objects,
                freed_bytes = stats.freed_bytes,
                used_bytes = stats.used_bytes,
                limit_bytes = self.heap_limit_bytes,
                requested_bytes = size_bytes,
                "auto-GC triggered on allocation"
            );
        }

        if self.used_bytes.saturating_add(size_bytes) > self.heap_limit_bytes {
            return Err(ZydraError::ResourceExhausted(format!(
                "GC heap limit exceeded: used={}B + requested={}B > limit={}B",
                self.used_bytes, size_bytes, self.heap_limit_bytes
            )));
        }

        let id = self.allocate_object_id()?;
        self.slots.insert(id, HeapSlot { object, size_bytes });
        self.used_bytes = self.used_bytes.saturating_add(size_bytes);
        trace!(id, size_bytes, used_bytes = self.used_bytes, "allocated heap object");
        Ok(ObjectRef(id))
    }

    pub fn alloc_instance(&mut self, class_name: impl Into<String>) -> ZydraResult<ObjectRef> {
        self.alloc_instance_with_roots(class_name, &[])
    }

    pub fn alloc_instance_with_roots(
        &mut self,
        class_name: impl Into<String>,
        extra_roots: &[u32],
    ) -> ZydraResult<ObjectRef> {
        self.alloc_with_roots(
            HeapObject::Instance {
                class_name: class_name.into(),
                fields: BTreeMap::new(),
            },
            extra_roots,
        )
    }

    pub fn alloc_array(
        &mut self,
        elem_type: impl Into<String>,
        len: usize,
        default_val: DexValue,
    ) -> ZydraResult<ObjectRef> {
        self.alloc_array_with_roots(elem_type, len, default_val, &[])
    }

    pub fn alloc_array_with_roots(
        &mut self,
        elem_type: impl Into<String>,
        len: usize,
        default_val: DexValue,
        extra_roots: &[u32],
    ) -> ZydraResult<ObjectRef> {
        let elem_type = elem_type.into();
        // Pre-check capacity before allocating a potentially huge Vec in Rust memory.
        let estimated = OBJECT_HEADER_BYTES
            .saturating_add(elem_type.len())
            .saturating_add(len.saturating_mul(dex_value_bytes(&default_val)));
        if estimated > self.heap_limit_bytes {
            return Err(ZydraError::ResourceExhausted(format!(
                "array allocation ({estimated}B for len={len}) exceeds GC heap limit ({}B)",
                self.heap_limit_bytes
            )));
        }
        self.alloc_with_roots(
            HeapObject::Array {
                elem_type,
                elements: vec![default_val; len],
            },
            extra_roots,
        )
    }

    pub fn alloc_string(&mut self, value: impl Into<String>) -> ZydraResult<ObjectRef> {
        self.alloc_string_with_roots(value, &[])
    }

    pub fn alloc_string_with_roots(
        &mut self,
        value: impl Into<String>,
        extra_roots: &[u32],
    ) -> ZydraResult<ObjectRef> {
        self.alloc_with_roots(HeapObject::String(value.into()), extra_roots)
    }

    pub fn get(&self, obj_ref: ObjectRef) -> Option<&HeapObject> {
        if obj_ref.is_null() {
            return None;
        }
        self.slots.get(&obj_ref.0).map(|slot| &slot.object)
    }

    pub fn class_name(&self, obj_ref: ObjectRef) -> ZydraResult<&str> {
        match self.get(obj_ref) {
            Some(HeapObject::Instance { class_name, .. }) => Ok(class_name.as_str()),
            Some(HeapObject::Array { elem_type, .. }) => Ok(elem_type.as_str()),
            Some(HeapObject::String(_)) => Ok("Ljava/lang/String;"),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException / dangling object ref {}",
                obj_ref.0
            ))),
        }
    }

    pub fn get_string(&self, obj_ref: ObjectRef) -> ZydraResult<&str> {
        match self.get(obj_ref) {
            Some(HeapObject::String(s)) => Ok(s.as_str()),
            Some(_) => Err(ZydraError::Runtime(format!(
                "object {} is not a java.lang.String",
                obj_ref.0
            ))),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException reading string ref {}",
                obj_ref.0
            ))),
        }
    }

    /// Read a field from a `HeapObject::Instance` (returns `DexValue::Null` if unset).
    pub fn get_field(&self, obj_ref: ObjectRef, field: &str) -> ZydraResult<DexValue> {
        match self.get(obj_ref) {
            Some(HeapObject::Instance { fields, .. }) => {
                Ok(fields.get(field).cloned().unwrap_or(DexValue::Null))
            }
            Some(_) => Err(ZydraError::Runtime(format!(
                "object {} is not an Instance; cannot read field '{field}'",
                obj_ref.0
            ))),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException reading field '{field}' on ref {}",
                obj_ref.0
            ))),
        }
    }

    /// Check whether a field exists on a `HeapObject::Instance`.
    pub fn has_field(&self, obj_ref: ObjectRef, field: &str) -> ZydraResult<bool> {
        match self.get(obj_ref) {
            Some(HeapObject::Instance { fields, .. }) => Ok(fields.contains_key(field)),
            Some(_) => Err(ZydraError::Runtime(format!(
                "object {} is not an Instance",
                obj_ref.0
            ))),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException checking field '{field}' on ref {}",
                obj_ref.0
            ))),
        }
    }

    /// Return a snapshot of all field names & values on a `HeapObject::Instance`.
    pub fn fields_snapshot(&self, obj_ref: ObjectRef) -> ZydraResult<Vec<(String, DexValue)>> {
        match self.get(obj_ref) {
            Some(HeapObject::Instance { fields, .. }) => {
                Ok(fields.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            }
            Some(_) => Err(ZydraError::Runtime(format!(
                "object {} is not an Instance",
                obj_ref.0
            ))),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException inspecting fields on ref {}",
                obj_ref.0
            ))),
        }
    }

    /// Write a field on a `HeapObject::Instance`, enforcing `heap_limit_bytes` on growth.
    pub fn set_field(
        &mut self,
        obj_ref: ObjectRef,
        field: impl Into<String>,
        value: DexValue,
    ) -> ZydraResult<()> {
        self.set_field_with_roots(obj_ref, field, value, &[])
    }

    /// Write a field on a `HeapObject::Instance`, keeping `extra_roots` live if GC runs on growth.
    pub fn set_field_with_roots(
        &mut self,
        obj_ref: ObjectRef,
        field: impl Into<String>,
        value: DexValue,
        extra_roots: &[u32],
    ) -> ZydraResult<()> {
        let field = field.into();
        let delta = {
            let slot = self.slots.get(&obj_ref.0).ok_or_else(|| {
                ZydraError::Runtime(format!(
                    "NullPointerException writing field '{field}' on ref {}",
                    obj_ref.0
                ))
            })?;
            match &slot.object {
                HeapObject::Instance { fields, .. } => {
                    let old_entry = fields
                        .get(&field)
                        .map(|prev| {
                            FIELD_ENTRY_OVERHEAD_BYTES
                                .saturating_add(field.len())
                                .saturating_add(dex_value_bytes(prev))
                        })
                        .unwrap_or(0);
                    let new_entry = FIELD_ENTRY_OVERHEAD_BYTES
                        .saturating_add(field.len())
                        .saturating_add(dex_value_bytes(&value));
                    new_entry as isize - old_entry as isize
                }
                _ => {
                    return Err(ZydraError::Runtime(format!(
                        "object {} is not an Instance; cannot write field '{field}'",
                        obj_ref.0
                    )));
                }
            }
        };

        if delta > 0 {
            self.ensure_capacity_for_growth(delta as usize, obj_ref, &value, extra_roots)?;
        }

        let slot = self.slots.get_mut(&obj_ref.0).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "object {} disappeared during field write",
                obj_ref.0
            ))
        })?;
        if let HeapObject::Instance { fields, .. } = &mut slot.object {
            fields.insert(field, value);
        }
        let new_size = slot.object.estimated_bytes();
        self.used_bytes = self
            .used_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(new_size);
        slot.size_bytes = new_size;
        Ok(())
    }

    /// Remove a field from a `HeapObject::Instance` and reclaim its byte accounting.
    pub fn remove_field(&mut self, obj_ref: ObjectRef, field: &str) -> ZydraResult<Option<DexValue>> {
        let slot = self.slots.get_mut(&obj_ref.0).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "NullPointerException removing field '{field}' on ref {}",
                obj_ref.0
            ))
        })?;
        let removed = match &mut slot.object {
            HeapObject::Instance { fields, .. } => fields.remove(field),
            _ => {
                return Err(ZydraError::Runtime(format!(
                    "object {} is not an Instance",
                    obj_ref.0
                )));
            }
        };
        let new_size = slot.object.estimated_bytes();
        self.used_bytes = self
            .used_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(new_size);
        slot.size_bytes = new_size;
        Ok(removed)
    }

    pub fn array_len(&self, obj_ref: ObjectRef) -> ZydraResult<usize> {
        match self.get(obj_ref) {
            Some(HeapObject::Array { elements, .. }) => Ok(elements.len()),
            Some(_) => Err(ZydraError::Runtime(format!(
                "object {} is not an Array",
                obj_ref.0
            ))),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException reading array length on ref {}",
                obj_ref.0
            ))),
        }
    }

    pub fn array_get(&self, obj_ref: ObjectRef, index: usize) -> ZydraResult<DexValue> {
        match self.get(obj_ref) {
            Some(HeapObject::Array { elements, .. }) => elements.get(index).cloned().ok_or_else(|| {
                ZydraError::Runtime(format!(
                    "ArrayIndexOutOfBoundsException: index {index} out of bounds for length {}",
                    elements.len()
                ))
            }),
            Some(_) => Err(ZydraError::Runtime(format!(
                "object {} is not an Array",
                obj_ref.0
            ))),
            None => Err(ZydraError::Runtime(format!(
                "NullPointerException indexing array ref {}",
                obj_ref.0
            ))),
        }
    }

    pub fn array_set(
        &mut self,
        obj_ref: ObjectRef,
        index: usize,
        value: DexValue,
    ) -> ZydraResult<()> {
        self.array_set_with_roots(obj_ref, index, value, &[])
    }

    pub fn array_set_with_roots(
        &mut self,
        obj_ref: ObjectRef,
        index: usize,
        value: DexValue,
        extra_roots: &[u32],
    ) -> ZydraResult<()> {
        let delta = {
            let slot = self.slots.get(&obj_ref.0).ok_or_else(|| {
                ZydraError::Runtime(format!(
                    "NullPointerException writing array ref {}",
                    obj_ref.0
                ))
            })?;
            match &slot.object {
                HeapObject::Array { elements, .. } => {
                    let prev = elements.get(index).ok_or_else(|| {
                        ZydraError::Runtime(format!(
                            "ArrayIndexOutOfBoundsException: index {index} out of bounds for length {}",
                            elements.len()
                        ))
                    })?;
                    dex_value_bytes(&value) as isize - dex_value_bytes(prev) as isize
                }
                _ => {
                    return Err(ZydraError::Runtime(format!(
                        "object {} is not an Array",
                        obj_ref.0
                    )));
                }
            }
        };

        if delta > 0 {
            self.ensure_capacity_for_growth(delta as usize, obj_ref, &value, extra_roots)?;
        }

        let slot = self.slots.get_mut(&obj_ref.0).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "object {} disappeared during array write",
                obj_ref.0
            ))
        })?;
        if let HeapObject::Array { elements, .. } = &mut slot.object {
            elements[index] = value;
        }
        let new_size = slot.object.estimated_bytes();
        self.used_bytes = self
            .used_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(new_size);
        slot.size_bytes = new_size;
        Ok(())
    }

    /// Append an element to a backing `HeapObject::Array` (used by `ArrayList`), enforcing heap cap.
    pub fn array_push_with_roots(
        &mut self,
        obj_ref: ObjectRef,
        value: DexValue,
        extra_roots: &[u32],
    ) -> ZydraResult<()> {
        match self.get(obj_ref) {
            Some(HeapObject::Array { .. }) => {}
            Some(_) => {
                return Err(ZydraError::Runtime(format!(
                    "object {} is not an Array",
                    obj_ref.0
                )));
            }
            None => {
                return Err(ZydraError::Runtime(format!(
                    "NullPointerException pushing to array ref {}",
                    obj_ref.0
                )));
            }
        }
        let growth = dex_value_bytes(&value);
        self.ensure_capacity_for_growth(growth, obj_ref, &value, extra_roots)?;

        let slot = self.slots.get_mut(&obj_ref.0).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "object {} disappeared during array push",
                obj_ref.0
            ))
        })?;
        if let HeapObject::Array { elements, .. } = &mut slot.object {
            elements.push(value);
        }
        let new_size = slot.object.estimated_bytes();
        self.used_bytes = self
            .used_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(new_size);
        slot.size_bytes = new_size;
        Ok(())
    }

    /// Remove and return the element at `index` from a `HeapObject::Array`.
    pub fn array_remove(&mut self, obj_ref: ObjectRef, index: usize) -> ZydraResult<DexValue> {
        let slot = self.slots.get_mut(&obj_ref.0).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "NullPointerException removing from array ref {}",
                obj_ref.0
            ))
        })?;
        let removed = match &mut slot.object {
            HeapObject::Array { elements, .. } => {
                if index >= elements.len() {
                    return Err(ZydraError::Runtime(format!(
                        "ArrayIndexOutOfBoundsException: index {index} out of bounds for length {}",
                        elements.len()
                    )));
                }
                elements.remove(index)
            }
            _ => {
                return Err(ZydraError::Runtime(format!(
                    "object {} is not an Array",
                    obj_ref.0
                )));
            }
        };
        let new_size = slot.object.estimated_bytes();
        self.used_bytes = self
            .used_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(new_size);
        slot.size_bytes = new_size;
        Ok(removed)
    }

    /// Clear all elements from a `HeapObject::Array`.
    pub fn array_clear(&mut self, obj_ref: ObjectRef) -> ZydraResult<()> {
        let slot = self.slots.get_mut(&obj_ref.0).ok_or_else(|| {
            ZydraError::Runtime(format!(
                "NullPointerException clearing array ref {}",
                obj_ref.0
            ))
        })?;
        match &mut slot.object {
            HeapObject::Array { elements, .. } => elements.clear(),
            _ => {
                return Err(ZydraError::Runtime(format!(
                    "object {} is not an Array",
                    obj_ref.0
                )));
            }
        }
        let new_size = slot.object.estimated_bytes();
        self.used_bytes = self
            .used_bytes
            .saturating_sub(slot.size_bytes)
            .saturating_add(new_size);
        slot.size_bytes = new_size;
        Ok(())
    }

    /// Create a weak reference to an existing live object.
    pub fn create_weak_ref(&mut self, target: ObjectRef) -> ZydraResult<WeakRef> {
        if !self.contains(target) {
            return Err(ZydraError::NotFound(format!(
                "cannot create weak ref for unknown object {}",
                target.0
            )));
        }
        let id = self.next_weak_id;
        self.next_weak_id = self
            .next_weak_id
            .checked_add(1)
            .ok_or_else(|| ZydraError::ResourceExhausted("weak reference ID space exhausted".into()))?;
        self.weak_refs.insert(id, Some(target.0));
        Ok(WeakRef(id))
    }

    /// Upgrade a weak reference; returns `None` if its target has been collected.
    pub fn upgrade_weak_ref(&self, weak: WeakRef) -> Option<ObjectRef> {
        self.weak_refs
            .get(&weak.0)
            .copied()
            .flatten()
            .filter(|id| self.slots.contains_key(id))
            .map(ObjectRef)
    }

    pub fn live_weak_refs(&self) -> usize {
        self.weak_refs
            .values()
            .filter(|target| target.is_some())
            .count()
    }

    /// Run stop-the-world mark-and-sweep garbage collection starting from persistent roots
    /// combined with `extra_roots` (e.g. active VM stack frames and static fields).
    pub fn collect(&mut self, extra_roots: &[u32]) -> GcStats {
        let mut marked: HashSet<u32> = HashSet::new();
        let mut worklist: Vec<u32> = Vec::with_capacity(self.roots.len() + extra_roots.len());

        for &id in &self.roots {
            if id != 0 && self.slots.contains_key(&id) && marked.insert(id) {
                worklist.push(id);
            }
        }
        for &id in extra_roots {
            if id != 0 && self.slots.contains_key(&id) && marked.insert(id) {
                worklist.push(id);
            }
        }

        // Iterative mark phase (safe for arbitrarily deep or cyclic object graphs).
        let mut children_buf = Vec::new();
        while let Some(id) = worklist.pop() {
            if let Some(slot) = self.slots.get(&id) {
                children_buf.clear();
                slot.object.trace_children(&mut children_buf);
                for &child_id in &children_buf {
                    if self.slots.contains_key(&child_id) && marked.insert(child_id) {
                        worklist.push(child_id);
                    }
                }
            }
        }

        // Sweep phase: reclaim every unmarked object.
        let mut collected_objects = 0usize;
        let mut freed_bytes = 0usize;
        self.slots.retain(|id, slot| {
            if marked.contains(id) {
                true
            } else {
                collected_objects += 1;
                freed_bytes = freed_bytes.saturating_add(slot.size_bytes);
                false
            }
        });
        self.used_bytes = self.used_bytes.saturating_sub(freed_bytes);

        // Clear weak references pointing to swept objects.
        let mut cleared_weak_refs = 0usize;
        for target_opt in self.weak_refs.values_mut() {
            if let Some(target_id) = *target_opt {
                if !marked.contains(&target_id) {
                    *target_opt = None;
                    cleared_weak_refs += 1;
                }
            }
        }

        // Prune any dangling persistent roots that pointed to non-existent objects.
        self.roots.retain(|id| marked.contains(id));

        self.total_collections += 1;

        GcStats {
            collected_objects,
            freed_bytes,
            live_objects: self.slots.len(),
            used_bytes: self.used_bytes,
            cleared_weak_refs,
            total_collections: self.total_collections,
        }
    }

    fn ensure_capacity_for_growth(
        &mut self,
        growth_bytes: usize,
        target_obj: ObjectRef,
        value: &DexValue,
        extra_roots: &[u32],
    ) -> ZydraResult<()> {
        if self.used_bytes.saturating_add(growth_bytes) <= self.heap_limit_bytes {
            return Ok(());
        }
        let mut protected = Vec::with_capacity(extra_roots.len() + 2);
        protected.extend_from_slice(extra_roots);
        protected.push(target_obj.0);
        if let DexValue::ObjectRef(val_id) = value {
            if *val_id != 0 {
                protected.push(*val_id);
            }
        }
        self.collect(&protected);
        if self.used_bytes.saturating_add(growth_bytes) > self.heap_limit_bytes {
            return Err(ZydraError::ResourceExhausted(format!(
                "GC heap limit exceeded on mutation: used={}B + growth={}B > limit={}B",
                self.used_bytes, growth_bytes, self.heap_limit_bytes
            )));
        }
        Ok(())
    }

    fn allocate_object_id(&mut self) -> ZydraResult<u32> {
        let start = self.next_object_id;
        loop {
            let candidate = self.next_object_id;
            self.next_object_id = self.next_object_id.wrapping_add(1);
            if self.next_object_id == 0 {
                self.next_object_id = 1;
            }
            if candidate != 0 && !self.slots.contains_key(&candidate) {
                return Ok(candidate);
            }
            if self.next_object_id == start {
                return Err(ZydraError::ResourceExhausted(
                    "GC object handle space exhausted".into(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocate_and_read_write_instance_fields() {
        let mut heap = GcHeap::new(64 * 1024);
        let obj = heap.alloc_instance("Lcom/example/User;").unwrap();
        assert_eq!(heap.live_objects(), 1);
        assert!(heap.used_bytes() > 0);
        assert_eq!(heap.class_name(obj).unwrap(), "Lcom/example/User;");

        assert_eq!(heap.get_field(obj, "age").unwrap(), DexValue::Null);
        heap.set_field(obj, "age", DexValue::Int(28)).unwrap();
        heap.set_field(obj, "name", DexValue::String("Alice".into()))
            .unwrap();

        assert_eq!(heap.get_field(obj, "age").unwrap(), DexValue::Int(28));
        assert_eq!(
            heap.get_field(obj, "name").unwrap(),
            DexValue::String("Alice".into())
        );

        let before_remove = heap.used_bytes();
        let removed = heap.remove_field(obj, "name").unwrap();
        assert_eq!(removed, Some(DexValue::String("Alice".into())));
        assert!(heap.used_bytes() < before_remove);
    }

    #[test]
    fn array_and_string_operations() {
        let mut heap = GcHeap::new(64 * 1024);
        let s = heap.alloc_string("hello zydra").unwrap();
        assert_eq!(heap.get_string(s).unwrap(), "hello zydra");

        let arr = heap.alloc_array("[I", 4, DexValue::Int(0)).unwrap();
        assert_eq!(heap.array_len(arr).unwrap(), 4);
        heap.array_set(arr, 2, DexValue::Int(99)).unwrap();
        assert_eq!(heap.array_get(arr, 2).unwrap(), DexValue::Int(99));
        assert!(heap.array_get(arr, 4).is_err());
    }

    #[test]
    fn mark_and_sweep_traces_transitive_and_cyclic_reachability() {
        let mut heap = GcHeap::new(64 * 1024);

        // Live chain: root -> child -> leaf
        let root = heap.alloc_instance("LNode;").unwrap();
        let child = heap.alloc_instance("LNode;").unwrap();
        let leaf = heap.alloc_string("reachable").unwrap();
        heap.set_field(root, "next", child.to_dex_value()).unwrap();
        heap.set_field(child, "val", leaf.to_dex_value()).unwrap();

        // Cyclic unreachable island: a <-> b
        let cycle_a = heap.alloc_instance("LCycle;").unwrap();
        let cycle_b = heap.alloc_instance("LCycle;").unwrap();
        heap.set_field(cycle_a, "peer", cycle_b.to_dex_value())
            .unwrap();
        heap.set_field(cycle_b, "peer", cycle_a.to_dex_value())
            .unwrap();

        // Unreachable array holding an unreachable string
        let dead_str = heap.alloc_string("garbage").unwrap();
        let dead_arr = heap.alloc_array("[Ljava/lang/String;", 1, DexValue::Null).unwrap();
        heap.array_set(dead_arr, 0, dead_str.to_dex_value()).unwrap();

        assert_eq!(heap.live_objects(), 7);
        let stats = heap.collect(&[root.id()]);
        assert_eq!(stats.collected_objects, 4);
        assert_eq!(stats.live_objects, 3);
        assert!(stats.freed_bytes > 0);
        assert_eq!(stats.used_bytes, heap.used_bytes());
        assert_eq!(stats.total_collections, 1);

        assert!(heap.contains(root));
        assert!(heap.contains(child));
        assert!(heap.contains(leaf));
        assert!(!heap.contains(cycle_a));
        assert!(!heap.contains(cycle_b));
        assert!(!heap.contains(dead_arr));
        assert!(!heap.contains(dead_str));
    }

    #[test]
    fn weak_references_cleared_when_target_collected() {
        let mut heap = GcHeap::new(64 * 1024);
        let kept = heap.alloc_string("kept").unwrap();
        let temp = heap.alloc_string("ephemeral").unwrap();

        heap.add_root(kept);
        let weak_kept = heap.create_weak_ref(kept).unwrap();
        let weak_temp = heap.create_weak_ref(temp).unwrap();

        assert_eq!(heap.upgrade_weak_ref(weak_kept), Some(kept));
        assert_eq!(heap.upgrade_weak_ref(weak_temp), Some(temp));
        assert_eq!(heap.live_weak_refs(), 2);

        let stats = heap.collect(&[]);
        assert_eq!(stats.collected_objects, 1);
        assert_eq!(stats.cleared_weak_refs, 1);
        assert_eq!(heap.upgrade_weak_ref(weak_kept), Some(kept));
        assert_eq!(heap.upgrade_weak_ref(weak_temp), None);
        assert_eq!(heap.live_weak_refs(), 1);
    }

    #[test]
    fn enforces_strict_heap_limit_after_gc() {
        // Tiny 256-byte cap.
        let mut heap = GcHeap::new(256);

        // Fill with rooted objects until we cannot allocate any more.
        let r1 = heap.alloc_string("a".repeat(64)).unwrap(); // 32 + 64 = 96B
        heap.add_root(r1);
        let r2 = heap.alloc_string("b".repeat(64)).unwrap(); // 96B -> total 192B
        heap.add_root(r2);

        // Next 96B allocation exceeds 256B even after GC -> ResourceExhausted!
        let err = heap
            .alloc_string("c".repeat(64))
            .expect_err("expected ResourceExhausted when rooted objects fill heap");
        assert!(matches!(err, ZydraError::ResourceExhausted(_)));
        assert_eq!(heap.total_collections(), 1);

        // Once r2 is unrooted, auto-GC reclaims it and the new allocation succeeds!
        heap.remove_root(r2);
        let r3 = heap.alloc_string("c".repeat(64)).unwrap();
        assert!(heap.contains(r3));
        assert!(!heap.contains(r2));
        assert!(heap.used_bytes() <= heap.heap_limit_bytes());
    }

    #[test]
    fn rejects_single_oversized_allocation_and_oversized_field_growth() {
        let mut heap = GcHeap::new(200);
        let err = heap.alloc_string("x".repeat(300)).unwrap_err();
        assert!(matches!(err, ZydraError::ResourceExhausted(_)));
        assert_eq!(heap.used_bytes(), 0);

        let obj = heap.alloc_instance("LTest;").unwrap();
        heap.add_root(obj);
        let err = heap
            .set_field(obj, "big", DexValue::String("y".repeat(300)))
            .unwrap_err();
        assert!(matches!(err, ZydraError::ResourceExhausted(_)));
        assert!(heap.used_bytes() <= 200);
    }
}
