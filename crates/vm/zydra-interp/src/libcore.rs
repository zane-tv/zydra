//! Built-in AOSP `libcore` native intrinsics (`java.lang.*`, `java.util.*`).

use std::time::{SystemTime, UNIX_EPOCH};
use zydra_abi::DexValue;
use zydra_gc::{GcHeap, HeapObject, ObjectRef};
use zydra_types::{ZydraError, ZydraResult};

const MAP_ENTRY_PREFIX: &str = "__map:";
const LIST_ITEMS_FIELD: &str = "__list_items";
const SB_BUF_FIELD: &str = "__sb_buf";

/// Attempt to dispatch a built-in AOSP `libcore` intrinsic.
///
/// Returns `Some(result)` when the method is handled by `libcore`, or `None` if execution
/// should continue to user-registered native methods or DEX bytecode.
pub fn dispatch_libcore(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    class_descriptor: &str,
    method_name: &str,
    proto_descriptor: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match class_descriptor {
        "Ljava/lang/Object;" => dispatch_object(heap, method_name, args),
        "Ljava/lang/String;" => dispatch_string(heap, extra_roots, method_name, proto_descriptor, args),
        "Ljava/lang/StringBuilder;" => {
            dispatch_string_builder(heap, extra_roots, method_name, args)
        }
        "Ljava/lang/Math;" => dispatch_math(method_name, proto_descriptor, args),
        "Ljava/lang/System;" => dispatch_system(heap, extra_roots, method_name, args),
        "Ljava/util/HashMap;" => dispatch_hash_map(heap, extra_roots, method_name, args),
        "Ljava/util/ArrayList;" => dispatch_array_list(heap, extra_roots, method_name, args),
        _ => None,
    }
}

/// Extract a Rust `String` from either `DexValue::String` or a heap `HeapObject::String`.
pub fn resolve_string_value(heap: &GcHeap, val: &DexValue) -> ZydraResult<String> {
    match val {
        DexValue::String(s) => Ok(s.clone()),
        DexValue::ObjectRef(id) => Ok(heap.get_string(ObjectRef(*id))?.to_string()),
        DexValue::Null => Ok("null".to_string()),
        DexValue::Int(v) => Ok(v.to_string()),
        DexValue::Long(v) => Ok(v.to_string()),
        DexValue::Bool(b) => Ok(b.to_string()),
        DexValue::Char(c) => Ok(char::from_u32(u32::from(*c)).unwrap_or('\u{FFFD}').to_string()),
        DexValue::Byte(v) => Ok(v.to_string()),
        DexValue::Short(v) => Ok(v.to_string()),
        DexValue::Float(v) => Ok(v.to_string()),
        DexValue::Double(v) => Ok(v.to_string()),
        DexValue::Void => Ok(String::new()),
    }
}

fn require_obj_ref(val: Option<&DexValue>, ctx: &str) -> ZydraResult<ObjectRef> {
    match val {
        Some(DexValue::ObjectRef(id)) if *id != 0 => Ok(ObjectRef(*id)),
        _ => Err(ZydraError::Runtime(format!(
            "NullPointerException: expected non-null object reference in {ctx}"
        ))),
    }
}

fn require_i32(val: Option<&DexValue>, ctx: &str) -> ZydraResult<i32> {
    val.and_then(DexValue::as_i32)
        .ok_or_else(|| ZydraError::Runtime(format!("expected int argument in {ctx}")))
}

fn dispatch_object(
    heap: &GcHeap,
    method_name: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "<init>" => Some(Ok(DexValue::Void)),
        "hashCode" => Some(match args.first() {
            Some(DexValue::ObjectRef(id)) => Ok(DexValue::Int(*id as i32)),
            Some(DexValue::String(s)) => Ok(DexValue::Int(java_string_hash(s))),
            _ => Ok(DexValue::Int(0)),
        }),
        "equals" => Some(Ok(DexValue::Bool(args.first() == args.get(1)))),
        "getClass" => Some(match args.first() {
            Some(DexValue::ObjectRef(id)) => heap
                .class_name(ObjectRef(*id))
                .map(|c| DexValue::String(c.to_string())),
            Some(DexValue::String(_)) => Ok(DexValue::String("Ljava/lang/String;".into())),
            _ => Err(ZydraError::Runtime("NullPointerException in Object.getClass".into())),
        }),
        "toString" => Some(match args.first() {
            Some(DexValue::ObjectRef(id)) => {
                if let Some(HeapObject::String(s)) = heap.get(ObjectRef(*id)) {
                    Ok(DexValue::String(s.clone()))
                } else {
                    heap.class_name(ObjectRef(*id))
                        .map(|c| DexValue::String(format!("{c}@{id:x}")))
                }
            }
            Some(DexValue::String(s)) => Ok(DexValue::String(s.clone())),
            _ => Ok(DexValue::String("null".into())),
        }),
        _ => None,
    }
}

fn dispatch_string(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    method_name: &str,
    proto_descriptor: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "<init>" => Some(Ok(DexValue::Void)),
        "length" => Some((|| {
            let s = resolve_string_value(
                heap,
                args.first().ok_or_else(|| {
                    ZydraError::Runtime("String.length missing receiver".into())
                })?,
            )?;
            Ok(DexValue::Int(s.encode_utf16().count() as i32))
        })()),
        "isEmpty" => Some((|| {
            let s = resolve_string_value(
                heap,
                args.first().ok_or_else(|| {
                    ZydraError::Runtime("String.isEmpty missing receiver".into())
                })?,
            )?;
            Ok(DexValue::Bool(s.is_empty()))
        })()),
        "equals" => Some((|| {
            let a = resolve_string_value(
                heap,
                args.first().ok_or_else(|| {
                    ZydraError::Runtime("String.equals missing receiver".into())
                })?,
            )?;
            let Some(other) = args.get(1) else {
                return Ok(DexValue::Bool(false));
            };
            let is_str = match other {
                DexValue::String(_) => true,
                DexValue::ObjectRef(id) => matches!(heap.get(ObjectRef(*id)), Some(HeapObject::String(_))),
                _ => false,
            };
            if !is_str {
                return Ok(DexValue::Bool(false));
            }
            let b = resolve_string_value(heap, other)?;
            Ok(DexValue::Bool(a == b))
        })()),
        "concat" => Some((|| {
            let a = resolve_string_value(
                heap,
                args.first().ok_or_else(|| {
                    ZydraError::Runtime("String.concat missing receiver".into())
                })?,
            )?;
            let b = resolve_string_value(
                heap,
                args.get(1).ok_or_else(|| {
                    ZydraError::Runtime("String.concat missing argument".into())
                })?,
            )?;
            let combined = format!("{a}{b}");
            alloc_like_receiver(heap, extra_roots, args.first(), combined)
        })()),
        "substring" => Some((|| {
            let s = resolve_string_value(
                heap,
                args.first().ok_or_else(|| {
                    ZydraError::Runtime("String.substring missing receiver".into())
                })?,
            )?;
            let chars: Vec<char> = s.chars().collect();
            let start = require_i32(args.get(1), "String.substring(start)")?;
            let end = if let Some(end_val) = args.get(2) {
                require_i32(Some(end_val), "String.substring(end)")?
            } else {
                chars.len() as i32
            };
            if start < 0 || end < start || (end as usize) > chars.len() {
                return Err(ZydraError::Runtime(format!(
                    "StringIndexOutOfBoundsException: [{start}..{end}) for len {}",
                    chars.len()
                )));
            }
            let sub: String = chars[start as usize..end as usize].iter().collect();
            alloc_like_receiver(heap, extra_roots, args.first(), sub)
        })()),
        "charAt" => Some((|| {
            let s = resolve_string_value(
                heap,
                args.first().ok_or_else(|| {
                    ZydraError::Runtime("String.charAt missing receiver".into())
                })?,
            )?;
            let idx = require_i32(args.get(1), "String.charAt")?;
            let utf16: Vec<u16> = s.encode_utf16().collect();
            if idx < 0 || (idx as usize) >= utf16.len() {
                return Err(ZydraError::Runtime(format!(
                    "StringIndexOutOfBoundsException: index {idx} for len {}",
                    utf16.len()
                )));
            }
            Ok(DexValue::Char(utf16[idx as usize]))
        })()),
        "contains" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            let needle = resolve_string_value(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            Ok(DexValue::Bool(s.contains(&needle)))
        })()),
        "startsWith" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            let prefix = resolve_string_value(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            Ok(DexValue::Bool(s.starts_with(&prefix)))
        })()),
        "endsWith" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            let suffix = resolve_string_value(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            Ok(DexValue::Bool(s.ends_with(&suffix)))
        })()),
        "toUpperCase" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            alloc_like_receiver(heap, extra_roots, args.first(), s.to_uppercase())
        })()),
        "toLowerCase" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            alloc_like_receiver(heap, extra_roots, args.first(), s.to_lowercase())
        })()),
        "trim" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            alloc_like_receiver(heap, extra_roots, args.first(), s.trim().to_string())
        })()),
        "indexOf" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            let needle = if proto_descriptor.starts_with("(I)") {
                let ch = char::from_u32(require_i32(args.get(1), "String.indexOf")? as u32)
                    .unwrap_or('\0');
                ch.to_string()
            } else {
                resolve_string_value(heap, args.get(1).unwrap_or(&DexValue::Null))?
            };
            let pos = s
                .find(&needle)
                .map(|byte_idx| s[..byte_idx].encode_utf16().count() as i32)
                .unwrap_or(-1);
            Ok(DexValue::Int(pos))
        })()),
        "hashCode" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            Ok(DexValue::Int(java_string_hash(&s)))
        })()),
        "valueOf" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            Ok(DexValue::String(s))
        })()),
        "toString" => Some((|| {
            let s = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            Ok(DexValue::String(s))
        })()),
        _ => None,
    }
}

fn alloc_like_receiver(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    receiver: Option<&DexValue>,
    value: String,
) -> ZydraResult<DexValue> {
    if matches!(receiver, Some(DexValue::ObjectRef(_))) {
        let obj = heap.alloc_string_with_roots(value, extra_roots)?;
        Ok(obj.to_dex_value())
    } else {
        Ok(DexValue::String(value))
    }
}

fn java_string_hash(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    h
}

fn dispatch_string_builder(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    method_name: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "<init>" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "StringBuilder.<init>")?;
            let initial = if let Some(arg) = args.get(1) {
                resolve_string_value(heap, arg)?
            } else {
                String::new()
            };
            heap.set_field_with_roots(this_ref, SB_BUF_FIELD, DexValue::String(initial), extra_roots)?;
            Ok(DexValue::Void)
        })()),
        "append" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "StringBuilder.append")?;
            let mut buf = match heap.get_field(this_ref, SB_BUF_FIELD)? {
                DexValue::String(s) => s,
                _ => String::new(),
            };
            let piece = resolve_string_value(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            buf.push_str(&piece);
            heap.set_field_with_roots(this_ref, SB_BUF_FIELD, DexValue::String(buf), extra_roots)?;
            Ok(this_ref.to_dex_value())
        })()),
        "toString" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "StringBuilder.toString")?;
            let text = match heap.get_field(this_ref, SB_BUF_FIELD)? {
                DexValue::String(s) => s,
                _ => String::new(),
            };
            let s_ref = heap.alloc_string_with_roots(text, extra_roots)?;
            Ok(s_ref.to_dex_value())
        })()),
        "length" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "StringBuilder.length")?;
            let len = match heap.get_field(this_ref, SB_BUF_FIELD)? {
                DexValue::String(s) => s.encode_utf16().count() as i32,
                _ => 0,
            };
            Ok(DexValue::Int(len))
        })()),
        _ => None,
    }
}

fn dispatch_math(
    method_name: &str,
    proto_descriptor: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "abs" => Some((|| match (proto_descriptor, args.first()) {
            ("(J)J", Some(DexValue::Long(v))) => Ok(DexValue::Long(v.wrapping_abs())),
            ("(D)D", Some(DexValue::Double(v))) => Ok(DexValue::Double(v.abs())),
            ("(F)F", Some(DexValue::Float(v))) => Ok(DexValue::Float(v.abs())),
            _ => {
                let v = require_i32(args.first(), "Math.abs")?;
                Ok(DexValue::Int(v.wrapping_abs()))
            }
        })()),
        "min" => Some((|| {
            let a = require_i32(args.first(), "Math.min(a)")?;
            let b = require_i32(args.get(1), "Math.min(b)")?;
            Ok(DexValue::Int(a.min(b)))
        })()),
        "max" => Some((|| {
            let a = require_i32(args.first(), "Math.max(a)")?;
            let b = require_i32(args.get(1), "Math.max(b)")?;
            Ok(DexValue::Int(a.max(b)))
        })()),
        "pow" => Some((|| {
            let (Some(DexValue::Double(a)), Some(DexValue::Double(b))) = (args.first(), args.get(1))
            else {
                return Err(ZydraError::Runtime("Math.pow expects (DD)D".into()));
            };
            Ok(DexValue::Double(a.powf(*b)))
        })()),
        "sqrt" => Some((|| {
            let Some(DexValue::Double(a)) = args.first() else {
                return Err(ZydraError::Runtime("Math.sqrt expects (D)D".into()));
            };
            Ok(DexValue::Double(a.sqrt()))
        })()),
        _ => None,
    }
}

fn dispatch_system(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    method_name: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "currentTimeMillis" => Some({
            let ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            Ok(DexValue::Long(ms))
        }),
        "nanoTime" => Some({
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0);
            Ok(DexValue::Long(ns))
        }),
        "gc" => Some({
            heap.collect(extra_roots);
            Ok(DexValue::Void)
        }),
        "getProperty" => Some((|| {
            let key = resolve_string_value(heap, args.first().unwrap_or(&DexValue::Null))?;
            let val = match key.as_str() {
                "os.name" => Some("Linux"),
                "os.arch" => Some("aarch64"),
                "java.vm.name" => Some("ZydraVM"),
                "java.vm.version" => Some("0.1.0"),
                "file.separator" => Some("/"),
                "line.separator" => Some("\n"),
                _ => None,
            };
            match val {
                Some(v) => Ok(DexValue::String(v.to_string())),
                None => Ok(args.get(1).cloned().unwrap_or(DexValue::Null)),
            }
        })()),
        "arraycopy" => Some((|| {
            let src = require_obj_ref(args.first(), "System.arraycopy(src)")?;
            let src_pos = require_i32(args.get(1), "System.arraycopy(srcPos)")?;
            let dst = require_obj_ref(args.get(2), "System.arraycopy(dst)")?;
            let dst_pos = require_i32(args.get(3), "System.arraycopy(dstPos)")?;
            let len = require_i32(args.get(4), "System.arraycopy(len)")?;
            if src_pos < 0 || dst_pos < 0 || len < 0 {
                return Err(ZydraError::Runtime(
                    "ArrayIndexOutOfBoundsException in System.arraycopy".into(),
                ));
            }
            let mut snapshot = Vec::with_capacity(len as usize);
            for i in 0..len as usize {
                snapshot.push(heap.array_get(src, src_pos as usize + i)?);
            }
            for (i, item) in snapshot.into_iter().enumerate() {
                heap.array_set_with_roots(dst, dst_pos as usize + i, item, extra_roots)?;
            }
            Ok(DexValue::Void)
        })()),
        _ => None,
    }
}

fn map_field_key(heap: &GcHeap, key_val: &DexValue) -> ZydraResult<String> {
    let key_str = match key_val {
        DexValue::String(s) => format!("s:{s}"),
        DexValue::ObjectRef(id) => {
            if let Some(HeapObject::String(s)) = heap.get(ObjectRef(*id)) {
                format!("s:{s}")
            } else {
                format!("r:{id}")
            }
        }
        DexValue::Int(v) => format!("i:{v}"),
        DexValue::Long(v) => format!("j:{v}"),
        DexValue::Bool(b) => format!("z:{b}"),
        DexValue::Null => "null".to_string(),
        other => format!("v:{other:?}"),
    };
    Ok(format!("{MAP_ENTRY_PREFIX}{key_str}"))
}

fn dispatch_hash_map(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    method_name: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "<init>" => Some(Ok(DexValue::Void)),
        "put" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.put")?;
            let key = map_field_key(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            let prev = if heap.has_field(this_ref, &key)? {
                heap.get_field(this_ref, &key)?
            } else {
                DexValue::Null
            };
            let val = args.get(2).cloned().unwrap_or(DexValue::Null);
            heap.set_field_with_roots(this_ref, key, val, extra_roots)?;
            Ok(prev)
        })()),
        "get" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.get")?;
            let key = map_field_key(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            heap.get_field(this_ref, &key)
        })()),
        "containsKey" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.containsKey")?;
            let key = map_field_key(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            Ok(DexValue::Bool(heap.has_field(this_ref, &key)?))
        })()),
        "remove" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.remove")?;
            let key = map_field_key(heap, args.get(1).unwrap_or(&DexValue::Null))?;
            Ok(heap.remove_field(this_ref, &key)?.unwrap_or(DexValue::Null))
        })()),
        "size" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.size")?;
            let count = heap
                .fields_snapshot(this_ref)?
                .into_iter()
                .filter(|(k, _)| k.starts_with(MAP_ENTRY_PREFIX))
                .count();
            Ok(DexValue::Int(count as i32))
        })()),
        "isEmpty" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.isEmpty")?;
            let empty = !heap
                .fields_snapshot(this_ref)?
                .iter()
                .any(|(k, _)| k.starts_with(MAP_ENTRY_PREFIX));
            Ok(DexValue::Bool(empty))
        })()),
        "clear" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "HashMap.clear")?;
            let keys: Vec<String> = heap
                .fields_snapshot(this_ref)?
                .into_iter()
                .filter_map(|(k, _)| k.starts_with(MAP_ENTRY_PREFIX).then_some(k))
                .collect();
            for k in keys {
                let _ = heap.remove_field(this_ref, &k)?;
            }
            Ok(DexValue::Void)
        })()),
        _ => None,
    }
}

fn ensure_array_list_backing(
    heap: &mut GcHeap,
    this_ref: ObjectRef,
    extra_roots: &[u32],
) -> ZydraResult<ObjectRef> {
    if let DexValue::ObjectRef(arr_id) = heap.get_field(this_ref, LIST_ITEMS_FIELD)? {
        if arr_id != 0 && heap.contains(ObjectRef(arr_id)) {
            return Ok(ObjectRef(arr_id));
        }
    }
    let mut protected = Vec::with_capacity(extra_roots.len() + 1);
    protected.extend_from_slice(extra_roots);
    protected.push(this_ref.id());
    let arr = heap.alloc_array_with_roots("[Ljava/lang/Object;", 0, DexValue::Null, &protected)?;
    heap.set_field_with_roots(this_ref, LIST_ITEMS_FIELD, arr.to_dex_value(), &protected)?;
    Ok(arr)
}

fn dispatch_array_list(
    heap: &mut GcHeap,
    extra_roots: &[u32],
    method_name: &str,
    args: &[DexValue],
) -> Option<ZydraResult<DexValue>> {
    match method_name {
        "<init>" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.<init>")?;
            let _ = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            Ok(DexValue::Void)
        })()),
        "add" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.add")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            let elem = args.get(1).cloned().unwrap_or(DexValue::Null);
            heap.array_push_with_roots(arr, elem, extra_roots)?;
            Ok(DexValue::Bool(true))
        })()),
        "get" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.get")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            let idx = require_i32(args.get(1), "ArrayList.get")?;
            if idx < 0 {
                return Err(ZydraError::Runtime(format!(
                    "IndexOutOfBoundsException: {idx}"
                )));
            }
            heap.array_get(arr, idx as usize)
        })()),
        "set" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.set")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            let idx = require_i32(args.get(1), "ArrayList.set")?;
            if idx < 0 {
                return Err(ZydraError::Runtime(format!(
                    "IndexOutOfBoundsException: {idx}"
                )));
            }
            let prev = heap.array_get(arr, idx as usize)?;
            let val = args.get(2).cloned().unwrap_or(DexValue::Null);
            heap.array_set_with_roots(arr, idx as usize, val, extra_roots)?;
            Ok(prev)
        })()),
        "remove" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.remove")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            let idx = require_i32(args.get(1), "ArrayList.remove")?;
            if idx < 0 {
                return Err(ZydraError::Runtime(format!(
                    "IndexOutOfBoundsException: {idx}"
                )));
            }
            heap.array_remove(arr, idx as usize)
        })()),
        "size" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.size")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            Ok(DexValue::Int(heap.array_len(arr)? as i32))
        })()),
        "isEmpty" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.isEmpty")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            Ok(DexValue::Bool(heap.array_len(arr)? == 0))
        })()),
        "clear" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.clear")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            heap.array_clear(arr)?;
            Ok(DexValue::Void)
        })()),
        "contains" => Some((|| {
            let this_ref = require_obj_ref(args.first(), "ArrayList.contains")?;
            let arr = ensure_array_list_backing(heap, this_ref, extra_roots)?;
            let target = args.get(1).unwrap_or(&DexValue::Null);
            let len = heap.array_len(arr)?;
            for i in 0..len {
                if &heap.array_get(arr, i)? == target {
                    return Ok(DexValue::Bool(true));
                }
            }
            Ok(DexValue::Bool(false))
        })()),
        _ => None,
    }
}
