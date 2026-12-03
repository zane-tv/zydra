//! Clean-room Android `JNIEnv` / `JavaVM` C-ABI and Rust bridge (`JniBridge`).
//!
//! Maps standard Android NDK `<jni.h>` calls (`GetVersion`, `FindClass`, `GetMethodID`,
//! `CallIntMethod`, `NewStringUTF`, `GetStringUTFChars`, `RegisterNatives`, etc.) cleanly onto
//! `zydra_abi::DexValue` and pluggable Rust callbacks.

use parking_lot::RwLock;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{Arc, LazyLock};
use zydra_abi::{DexValue, NativeMethodFn};
use zydra_types::{ZydraError, ZydraResult};

// --- Standard JNI constants ---
pub const JNI_VERSION_1_2: i32 = 0x0001_0002;
pub const JNI_VERSION_1_4: i32 = 0x0001_0004;
pub const JNI_VERSION_1_6: i32 = 0x0001_0006;

pub const JNI_OK: i32 = 0;
pub const JNI_ERR: i32 = -1;
pub const JNI_EDETACHED: i32 = -2;
pub const JNI_EVERSION: i32 = -3;

pub const JNI_FALSE: u8 = 0;
pub const JNI_TRUE: u8 = 1;

// --- Standard Android NDK `<jni.h>` vtable slot indices ---
pub const JNI_INVOKE_SLOT_DESTROY_JAVA_VM: usize = 3;
pub const JNI_INVOKE_SLOT_ATTACH_CURRENT_THREAD: usize = 4;
pub const JNI_INVOKE_SLOT_DETACH_CURRENT_THREAD: usize = 5;
pub const JNI_INVOKE_SLOT_GET_ENV: usize = 6;
pub const JNI_INVOKE_SLOT_ATTACH_CURRENT_THREAD_AS_DAEMON: usize = 7;

pub const JNI_ENV_SLOT_GET_VERSION: usize = 4;
pub const JNI_ENV_SLOT_FIND_CLASS: usize = 6;
pub const JNI_ENV_SLOT_NEW_GLOBAL_REF: usize = 21;
pub const JNI_ENV_SLOT_DELETE_GLOBAL_REF: usize = 22;
pub const JNI_ENV_SLOT_DELETE_LOCAL_REF: usize = 23;
pub const JNI_ENV_SLOT_GET_METHOD_ID: usize = 33;
pub const JNI_ENV_SLOT_CALL_INT_METHOD: usize = 49;
pub const JNI_ENV_SLOT_NEW_STRING_UTF: usize = 167;
pub const JNI_ENV_SLOT_GET_STRING_UTF_LENGTH: usize = 168;
pub const JNI_ENV_SLOT_GET_STRING_UTF_CHARS: usize = 169;
pub const JNI_ENV_SLOT_RELEASE_STRING_UTF_CHARS: usize = 170;
pub const JNI_ENV_SLOT_REGISTER_NATIVES: usize = 215;
pub const JNI_ENV_SLOT_UNREGISTER_NATIVES: usize = 216;
pub const JNI_ENV_SLOT_EXCEPTION_CHECK: usize = 228;

const JNI_INVOKE_TABLE_LEN: usize = 8;
const JNI_NATIVE_TABLE_LEN: usize = 232;

/// Opaque JNI `jobject` handle (`0` == Java `null`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct JObject(pub usize);

/// Opaque JNI `jclass` handle (`0` == Java `null`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct JClass(pub usize);

/// Opaque JNI `jstring` handle (`0` == Java `null`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct JString(pub usize);

/// Opaque JNI `jmethodID` handle (`0` == invalid).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct JMethodId(pub usize);

/// C-ABI `JNINativeMethod` passed to `RegisterNatives`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RawJniNativeMethod {
    pub name: *const c_char,
    pub signature: *const c_char,
    pub fn_ptr: *const c_void,
}

/// Safe Rust descriptor for a native method registered via JNI `RegisterNatives`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JniNativeMethodSpec {
    pub name: String,
    pub signature: String,
    pub fn_ptr: usize,
}

/// Record of a native method registered on a class.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredNative {
    pub class_name: String,
    pub method_name: String,
    pub signature: String,
    pub fn_ptr: usize,
}

/// Callback bridging JNI `Call*Method` invocations into the DEX VM / Android Framework.
pub type MethodDispatchCallback =
    Arc<dyn Fn(&str, &str, &str, Option<DexValue>, &[DexValue]) -> ZydraResult<DexValue> + Send + Sync>;

/// Notification callback fired whenever native code calls `RegisterNatives`.
pub type RegisterNativeCallback = Arc<dyn Fn(&str, &str, &str, usize) + Send + Sync>;

#[derive(Debug, Clone)]
struct MethodMeta {
    class_name: String,
    method_name: String,
    signature: String,
}

struct JniState {
    next_handle: usize,
    classes: HashMap<usize, String>,
    class_by_name: HashMap<String, JClass>,
    methods: HashMap<usize, MethodMeta>,
    method_by_key: HashMap<(String, String, String), JMethodId>,
    objects: HashMap<usize, DexValue>,
    c_strings: HashMap<usize, CString>,
    registered_c_natives: HashMap<(String, String, String), usize>,
    registered_rust_natives: HashMap<(String, String, String), NativeMethodFn>,
    pending_exception: Option<String>,
    method_callback: Option<MethodDispatchCallback>,
    register_callback: Option<RegisterNativeCallback>,
}

impl Default for JniState {
    fn default() -> Self {
        Self {
            next_handle: 1,
            classes: HashMap::new(),
            class_by_name: HashMap::new(),
            methods: HashMap::new(),
            method_by_key: HashMap::new(),
            objects: HashMap::new(),
            c_strings: HashMap::new(),
            registered_c_natives: HashMap::new(),
            registered_rust_natives: HashMap::new(),
            pending_exception: None,
            method_callback: None,
            register_callback: None,
        }
    }
}

impl JniState {
    fn alloc_handle(&mut self) -> usize {
        let h = self.next_handle;
        self.next_handle = self.next_handle.checked_add(1).unwrap_or(1);
        h
    }
}

/// Thread-safe JNI runtime bridge connecting C-ABI `JNIEnv`/`JavaVM` calls to `zydra_abi::DexValue`.
pub struct JniBridge {
    state: RwLock<JniState>,
}

impl Default for JniBridge {
    fn default() -> Self {
        Self {
            state: RwLock::new(JniState::default()),
        }
    }
}

impl JniBridge {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Install a callback handling `Call*Method` dispatches (e.g. wired to `DexEngine`).
    pub fn set_method_callback(&self, cb: MethodDispatchCallback) {
        self.state.write().method_callback = Some(cb);
    }

    /// Install a callback observing every `RegisterNatives` registration.
    pub fn set_register_native_callback(&self, cb: RegisterNativeCallback) {
        self.state.write().register_callback = Some(cb);
    }

    /// JNI `GetVersion` -> `JNI_VERSION_1_6` (`0x0001_0006`).
    pub fn get_version(&self) -> i32 {
        JNI_VERSION_1_6
    }

    /// JNI `FindClass`: resolves or interns a JVM internal class name (e.g. `com/example/NativeBridge`).
    pub fn find_class(&self, class_name: &str) -> ZydraResult<JClass> {
        if class_name.is_empty() {
            return Err(ZydraError::Runtime("JNI FindClass called with empty name".into()));
        }
        let mut st = self.state.write();
        if let Some(&existing) = st.class_by_name.get(class_name) {
            return Ok(existing);
        }
        let handle = JClass(st.alloc_handle());
        st.classes.insert(handle.0, class_name.to_string());
        st.class_by_name.insert(class_name.to_string(), handle);
        Ok(handle)
    }

    /// Look up the class name associated with a `JClass` handle.
    pub fn class_name(&self, class: JClass) -> Option<String> {
        self.state.read().classes.get(&class.0).cloned()
    }

    /// JNI `GetMethodID`: interns a method identifier for `(class, name, signature)`.
    pub fn get_method_id(
        &self,
        class: JClass,
        method_name: &str,
        signature: &str,
    ) -> ZydraResult<JMethodId> {
        if method_name.is_empty() || signature.is_empty() {
            return Err(ZydraError::Runtime(
                "JNI GetMethodID requires non-empty method name and signature".into(),
            ));
        }
        let mut st = self.state.write();
        let class_name = st.classes.get(&class.0).cloned().ok_or_else(|| {
            ZydraError::NotFound(format!("invalid JClass handle {}", class.0))
        })?;
        let key = (
            class_name.clone(),
            method_name.to_string(),
            signature.to_string(),
        );
        if let Some(&existing) = st.method_by_key.get(&key) {
            return Ok(existing);
        }
        let id = JMethodId(st.alloc_handle());
        st.methods.insert(
            id.0,
            MethodMeta {
                class_name,
                method_name: method_name.to_string(),
                signature: signature.to_string(),
            },
        );
        st.method_by_key.insert(key, id);
        Ok(id)
    }

    /// Store a [`DexValue`] in the JNI object table and return its `JObject` handle.
    pub fn new_object(&self, value: DexValue) -> JObject {
        let mut st = self.state.write();
        let handle = JObject(st.alloc_handle());
        st.objects.insert(handle.0, value);
        handle
    }

    /// Read the [`DexValue`] backing a `JObject` handle.
    pub fn get_object_value(&self, obj: JObject) -> Option<DexValue> {
        if obj.0 == 0 {
            return Some(DexValue::Null);
        }
        self.state.read().objects.get(&obj.0).cloned()
    }

    /// Dispatch a JNI method call against the installed [`MethodDispatchCallback`] or a registered
    /// Rust [`NativeMethodFn`].
    pub fn call_method(
        &self,
        obj: JObject,
        method_id: JMethodId,
        args: &[DexValue],
    ) -> ZydraResult<DexValue> {
        let (meta, receiver, callback) = {
            let st = self.state.read();
            let meta = st.methods.get(&method_id.0).cloned().ok_or_else(|| {
                ZydraError::NotFound(format!("invalid JMethodId handle {}", method_id.0))
            })?;
            let receiver = if obj.0 == 0 {
                None
            } else {
                st.objects.get(&obj.0).cloned()
            };
            // Check Rust-registered native handlers first before falling back to VM callback.
            let key = (
                meta.class_name.clone(),
                meta.method_name.clone(),
                meta.signature.clone(),
            );
            if let Some(handler) = st.registered_rust_natives.get(&key) {
                return handler(args);
            }
            (meta, receiver, st.method_callback.clone())
        };

        let Some(cb) = callback else {
            return Err(ZydraError::Runtime(format!(
                "no JNI method dispatch callback registered for {}.{}{}",
                meta.class_name, meta.method_name, meta.signature
            )));
        };

        cb(
            &meta.class_name,
            &meta.method_name,
            &meta.signature,
            receiver,
            args,
        )
    }

    /// JNI `CallIntMethod`: invokes a method and extracts its `i32` return value from `DexValue`.
    pub fn call_int_method(
        &self,
        obj: JObject,
        method_id: JMethodId,
        args: &[DexValue],
    ) -> ZydraResult<i32> {
        let val = self.call_method(obj, method_id, args)?;
        val.as_i32().ok_or_else(|| {
            ZydraError::Runtime(format!(
                "JNI CallIntMethod expected integer DexValue, got {val:?}"
            ))
        })
    }

    /// JNI `NewStringUTF`: allocates a tracked `DexValue::String` and caches its NUL-terminated buffer.
    pub fn new_string_utf(&self, text: &str) -> ZydraResult<JString> {
        let cstr = CString::new(text).map_err(|e| {
            ZydraError::Runtime(format!("JNI NewStringUTF received interior NUL: {e}"))
        })?;
        let mut st = self.state.write();
        let handle = JString(st.alloc_handle());
        st.objects
            .insert(handle.0, DexValue::String(text.to_string()));
        st.c_strings.insert(handle.0, cstr);
        Ok(handle)
    }

    /// Safe Rust accessor for the UTF-8 contents of a `JString`.
    pub fn get_string_utf(&self, jstr: JString) -> ZydraResult<String> {
        let st = self.state.read();
        match st.objects.get(&jstr.0) {
            Some(DexValue::String(s)) => Ok(s.clone()),
            _ => Err(ZydraError::NotFound(format!(
                "invalid JString handle {}",
                jstr.0
            ))),
        }
    }

    /// JNI `GetStringUTFChars`: returns a stable NUL-terminated UTF-8 pointer valid until released.
    pub fn get_string_utf_chars(&self, jstr: JString) -> ZydraResult<*const c_char> {
        let mut st = self.state.write();
        if let Some(existing) = st.c_strings.get(&jstr.0) {
            return Ok(existing.as_ptr());
        }
        let text = match st.objects.get(&jstr.0) {
            Some(DexValue::String(s)) => s.clone(),
            _ => {
                return Err(ZydraError::NotFound(format!(
                    "invalid JString handle {}",
                    jstr.0
                )));
            }
        };
        let cstr = CString::new(text)
            .map_err(|e| ZydraError::Runtime(format!("string contains interior NUL: {e}")))?;
        let ptr = cstr.as_ptr();
        st.c_strings.insert(jstr.0, cstr);
        Ok(ptr)
    }

    /// JNI `ReleaseStringUTFChars`: no-op if string remains referenced, safe for null pointers.
    pub fn release_string_utf_chars(&self, jstr: JString, chars: *const c_char) {
        if jstr.0 == 0 || chars.is_null() {
            return;
        }
        // Keep the CString alive until DeleteLocalRef if re-requested, or drop only if pointer matches.
        let mut st = self.state.write();
        if let Some(existing) = st.c_strings.get(&jstr.0) {
            if existing.as_ptr() == chars {
                st.c_strings.remove(&jstr.0);
            }
        }
    }

    /// JNI `RegisterNatives`: registers C-ABI function pointers on `class`.
    pub fn register_natives(
        &self,
        class: JClass,
        methods: &[JniNativeMethodSpec],
    ) -> ZydraResult<usize> {
        let (class_name, cb) = {
            let mut st = self.state.write();
            let class_name = st.classes.get(&class.0).cloned().ok_or_else(|| {
                ZydraError::NotFound(format!("invalid JClass handle {}", class.0))
            })?;
            for m in methods {
                if m.name.is_empty() || m.signature.is_empty() || m.fn_ptr == 0 {
                    return Err(ZydraError::Usage(format!(
                        "invalid RegisterNatives entry for `{class_name}`"
                    )));
                }
                st.registered_c_natives.insert(
                    (class_name.clone(), m.name.clone(), m.signature.clone()),
                    m.fn_ptr,
                );
            }
            (class_name, st.register_callback.clone())
        };

        if let Some(callback) = cb {
            for m in methods {
                callback(&class_name, &m.name, &m.signature, m.fn_ptr);
            }
        }
        Ok(methods.len())
    }

    /// Register a pure-Rust [`NativeMethodFn`] handler directly on a JNI class.
    pub fn register_rust_native(
        &self,
        class: JClass,
        method_name: &str,
        signature: &str,
        handler: NativeMethodFn,
    ) -> ZydraResult<()> {
        let mut st = self.state.write();
        let class_name = st.classes.get(&class.0).cloned().ok_or_else(|| {
            ZydraError::NotFound(format!("invalid JClass handle {}", class.0))
        })?;
        st.registered_rust_natives.insert(
            (class_name, method_name.to_string(), signature.to_string()),
            handler,
        );
        Ok(())
    }

    /// Look up a native C function pointer registered via `RegisterNatives`.
    pub fn lookup_native(
        &self,
        class_name: &str,
        method_name: &str,
        signature: &str,
    ) -> Option<usize> {
        self.state
            .read()
            .registered_c_natives
            .get(&(
                class_name.to_string(),
                method_name.to_string(),
                signature.to_string(),
            ))
            .copied()
    }

    /// Return all C-ABI native methods registered via `RegisterNatives`.
    pub fn registered_natives(&self) -> Vec<RegisteredNative> {
        self.state
            .read()
            .registered_c_natives
            .iter()
            .map(|((class_name, method_name, signature), &fn_ptr)| RegisteredNative {
                class_name: class_name.clone(),
                method_name: method_name.clone(),
                signature: signature.clone(),
                fn_ptr,
            })
            .collect()
    }

    /// Unregister all C-ABI natives bound to `class`.
    pub fn unregister_natives(&self, class: JClass) -> ZydraResult<()> {
        let mut st = self.state.write();
        let class_name = st.classes.get(&class.0).cloned().ok_or_else(|| {
            ZydraError::NotFound(format!("invalid JClass handle {}", class.0))
        })?;
        st.registered_c_natives
            .retain(|(cls, _, _), _| cls != &class_name);
        Ok(())
    }

    /// Release a JNI local/object reference.
    pub fn delete_local_ref(&self, handle: usize) {
        if handle == 0 {
            return;
        }
        let mut st = self.state.write();
        st.objects.remove(&handle);
        st.c_strings.remove(&handle);
    }

    /// Check if an exception is currently pending on this JNI bridge.
    pub fn has_pending_exception(&self) -> bool {
        self.state.read().pending_exception.is_some()
    }

    /// Clear any pending JNI exception.
    pub fn clear_exception(&self) {
        self.state.write().pending_exception = None;
    }

    /// Record a pending exception message.
    pub fn set_exception(&self, message: impl Into<String>) {
        self.state.write().pending_exception = Some(message.into());
    }

    /// Construct a pinned C-ABI `JavaVM` + `JNIEnv` handle pair backed by this `Arc<JniBridge>`.
    pub fn create_raw_session(self: &Arc<Self>) -> JniRawSession {
        let env = Box::new(JniEnvRaw {
            functions: &*JNI_NATIVE_INTERFACE_VTABLE,
            bridge: Arc::as_ptr(self),
        });
        let env_ptr = Box::into_raw(env);
        let vm = Box::new(JavaVmRaw {
            functions: &*JNI_INVOKE_INTERFACE_VTABLE,
            env: env_ptr,
            bridge: Arc::as_ptr(self),
        });
        let vm_ptr = Box::into_raw(vm);

        JniRawSession {
            _bridge: Arc::clone(self),
            vm: vm_ptr,
            env: env_ptr,
        }
    }
}

/// C-ABI `JNIInvokeInterface` function table (standard `<jni.h>` slot layout).
#[repr(C)]
pub struct JniInvokeInterface {
    pub slots: [usize; JNI_INVOKE_TABLE_LEN],
}

/// C-ABI `JNINativeInterface` function table (standard `<jni.h>` 232-slot layout).
#[repr(C)]
pub struct JniNativeInterface {
    pub slots: [usize; JNI_NATIVE_TABLE_LEN],
}

/// C-ABI `JNIEnv` struct whose first word points to [`JniNativeInterface`].
#[repr(C)]
pub struct JniEnvRaw {
    pub functions: *const JniNativeInterface,
    bridge: *const JniBridge,
}

/// C-ABI `JavaVM` struct whose first word points to [`JniInvokeInterface`].
#[repr(C)]
pub struct JavaVmRaw {
    pub functions: *const JniInvokeInterface,
    env: *mut JniEnvRaw,
    bridge: *const JniBridge,
}

/// Owned RAII session holding live C-ABI `*mut JavaVmRaw` and `*mut JniEnvRaw` pointers.
pub struct JniRawSession {
    _bridge: Arc<JniBridge>,
    vm: *mut JavaVmRaw,
    env: *mut JniEnvRaw,
}

// SAFETY: `JniRawSession` uniquely owns its boxed raw structs and `JniBridge` is `Send + Sync`.
unsafe impl Send for JniRawSession {}
unsafe impl Sync for JniRawSession {}

impl JniRawSession {
    pub fn vm_ptr(&self) -> *mut JavaVmRaw {
        self.vm
    }

    pub fn env_ptr(&self) -> *mut JniEnvRaw {
        self.env
    }
}

impl Drop for JniRawSession {
    fn drop(&mut self) {
        // SAFETY: Both pointers were allocated with `Box::into_raw` in `create_raw_session`.
        unsafe {
            drop(Box::from_raw(self.vm));
            drop(Box::from_raw(self.env));
        }
    }
}

// --- C-ABI JNI trampoline functions ---

unsafe fn env_bridge<'a>(env: *mut JniEnvRaw) -> Option<&'a JniBridge> {
    if env.is_null() || (*env).bridge.is_null() {
        return None;
    }
    Some(&*(*env).bridge)
}

extern "C" fn jni_vm_destroy(_vm: *mut JavaVmRaw) -> c_int {
    JNI_OK
}

extern "C" fn jni_vm_attach_current_thread(
    vm: *mut JavaVmRaw,
    p_env: *mut *mut c_void,
    _args: *mut c_void,
) -> c_int {
    if vm.is_null() || p_env.is_null() {
        return JNI_ERR;
    }
    // SAFETY: Validated non-null pointers.
    unsafe {
        *p_env = (*vm).env.cast::<c_void>();
    }
    JNI_OK
}

extern "C" fn jni_vm_detach_current_thread(_vm: *mut JavaVmRaw) -> c_int {
    JNI_OK
}

extern "C" fn jni_vm_get_env(
    vm: *mut JavaVmRaw,
    p_env: *mut *mut c_void,
    version: c_int,
) -> c_int {
    if vm.is_null() || p_env.is_null() {
        return JNI_ERR;
    }
    if version > JNI_VERSION_1_6 {
        return JNI_EVERSION;
    }
    // SAFETY: Validated non-null pointers.
    unsafe {
        *p_env = (*vm).env.cast::<c_void>();
    }
    JNI_OK
}

extern "C" fn jni_get_version(env: *mut JniEnvRaw) -> c_int {
    // SAFETY: `env` checked for null inside `env_bridge`.
    unsafe {
        env_bridge(env)
            .map(JniBridge::get_version)
            .unwrap_or(JNI_VERSION_1_6)
    }
}

extern "C" fn jni_find_class(env: *mut JniEnvRaw, name: *const c_char) -> usize {
    if name.is_null() {
        return 0;
    }
    // SAFETY: `name` is checked non-null and assumed NUL-terminated by JNI contract.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return 0;
        };
        let Ok(name_str) = CStr::from_ptr(name).to_str() else {
            return 0;
        };
        bridge.find_class(name_str).map(|c| c.0).unwrap_or(0)
    }
}

extern "C" fn jni_new_global_ref(_env: *mut JniEnvRaw, obj: usize) -> usize {
    obj
}

extern "C" fn jni_delete_global_ref(_env: *mut JniEnvRaw, _obj: usize) {}

extern "C" fn jni_delete_local_ref(env: *mut JniEnvRaw, obj: usize) {
    // SAFETY: `env` checked inside `env_bridge`.
    unsafe {
        if let Some(bridge) = env_bridge(env) {
            bridge.delete_local_ref(obj);
        }
    }
}

extern "C" fn jni_get_method_id(
    env: *mut JniEnvRaw,
    class: usize,
    name: *const c_char,
    sig: *const c_char,
) -> usize {
    if name.is_null() || sig.is_null() {
        return 0;
    }
    // SAFETY: `name` and `sig` are validated non-null C strings.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return 0;
        };
        let (Ok(name_s), Ok(sig_s)) = (CStr::from_ptr(name).to_str(), CStr::from_ptr(sig).to_str())
        else {
            return 0;
        };
        bridge
            .get_method_id(JClass(class), name_s, sig_s)
            .map(|id| id.0)
            .unwrap_or(0)
    }
}

extern "C" fn jni_call_int_method(env: *mut JniEnvRaw, obj: usize, method_id: usize) -> c_int {
    // SAFETY: `env` checked inside `env_bridge`.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return 0;
        };
        match bridge.call_int_method(JObject(obj), JMethodId(method_id), &[]) {
            Ok(v) => v,
            Err(err) => {
                bridge.set_exception(err.to_string());
                0
            }
        }
    }
}

extern "C" fn jni_new_string_utf(env: *mut JniEnvRaw, utf: *const c_char) -> usize {
    if utf.is_null() {
        return 0;
    }
    // SAFETY: `utf` validated non-null.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return 0;
        };
        let Ok(text) = CStr::from_ptr(utf).to_str() else {
            return 0;
        };
        bridge.new_string_utf(text).map(|s| s.0).unwrap_or(0)
    }
}

extern "C" fn jni_get_string_utf_length(env: *mut JniEnvRaw, jstr: usize) -> c_int {
    // SAFETY: `env` checked inside `env_bridge`.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return 0;
        };
        bridge
            .get_string_utf(JString(jstr))
            .map(|s| s.len() as c_int)
            .unwrap_or(0)
    }
}

extern "C" fn jni_get_string_utf_chars(
    env: *mut JniEnvRaw,
    jstr: usize,
    is_copy: *mut u8,
) -> *const c_char {
    // SAFETY: `env` checked inside `env_bridge`; `is_copy` written only when non-null.
    unsafe {
        if !is_copy.is_null() {
            *is_copy = JNI_FALSE;
        }
        let Some(bridge) = env_bridge(env) else {
            return std::ptr::null();
        };
        bridge
            .get_string_utf_chars(JString(jstr))
            .unwrap_or(std::ptr::null())
    }
}

extern "C" fn jni_release_string_utf_chars(
    env: *mut JniEnvRaw,
    jstr: usize,
    chars: *const c_char,
) {
    // SAFETY: `env` checked inside `env_bridge`.
    unsafe {
        if let Some(bridge) = env_bridge(env) {
            bridge.release_string_utf_chars(JString(jstr), chars);
        }
    }
}

extern "C" fn jni_register_natives(
    env: *mut JniEnvRaw,
    class: usize,
    methods: *const RawJniNativeMethod,
    n_methods: c_int,
) -> c_int {
    if methods.is_null() || n_methods < 0 {
        return JNI_ERR;
    }
    // SAFETY: `methods` validated non-null and `n_methods >= 0`.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return JNI_ERR;
        };
        let slice = std::slice::from_raw_parts(methods, n_methods as usize);
        let mut specs = Vec::with_capacity(slice.len());
        for entry in slice {
            if entry.name.is_null() || entry.signature.is_null() || entry.fn_ptr.is_null() {
                return JNI_ERR;
            }
            let (Ok(name), Ok(signature)) = (
                CStr::from_ptr(entry.name).to_str(),
                CStr::from_ptr(entry.signature).to_str(),
            ) else {
                return JNI_ERR;
            };
            specs.push(JniNativeMethodSpec {
                name: name.to_string(),
                signature: signature.to_string(),
                fn_ptr: entry.fn_ptr as usize,
            });
        }
        match bridge.register_natives(JClass(class), &specs) {
            Ok(_) => JNI_OK,
            Err(_) => JNI_ERR,
        }
    }
}

extern "C" fn jni_unregister_natives(env: *mut JniEnvRaw, class: usize) -> c_int {
    // SAFETY: `env` checked inside `env_bridge`.
    unsafe {
        let Some(bridge) = env_bridge(env) else {
            return JNI_ERR;
        };
        match bridge.unregister_natives(JClass(class)) {
            Ok(()) => JNI_OK,
            Err(_) => JNI_ERR,
        }
    }
}

extern "C" fn jni_exception_check(env: *mut JniEnvRaw) -> u8 {
    // SAFETY: `env` checked inside `env_bridge`.
    unsafe {
        match env_bridge(env).map(JniBridge::has_pending_exception) {
            Some(true) => JNI_TRUE,
            _ => JNI_FALSE,
        }
    }
}

static JNI_INVOKE_INTERFACE_VTABLE: LazyLock<JniInvokeInterface> = LazyLock::new(|| {
    let mut slots = [0usize; JNI_INVOKE_TABLE_LEN];
    slots[JNI_INVOKE_SLOT_DESTROY_JAVA_VM] = jni_vm_destroy as usize;
    slots[JNI_INVOKE_SLOT_ATTACH_CURRENT_THREAD] = jni_vm_attach_current_thread as usize;
    slots[JNI_INVOKE_SLOT_DETACH_CURRENT_THREAD] = jni_vm_detach_current_thread as usize;
    slots[JNI_INVOKE_SLOT_GET_ENV] = jni_vm_get_env as usize;
    slots[JNI_INVOKE_SLOT_ATTACH_CURRENT_THREAD_AS_DAEMON] = jni_vm_attach_current_thread as usize;
    JniInvokeInterface { slots }
});

static JNI_NATIVE_INTERFACE_VTABLE: LazyLock<JniNativeInterface> = LazyLock::new(|| {
    let mut slots = [0usize; JNI_NATIVE_TABLE_LEN];
    slots[JNI_ENV_SLOT_GET_VERSION] = jni_get_version as usize;
    slots[JNI_ENV_SLOT_FIND_CLASS] = jni_find_class as usize;
    slots[JNI_ENV_SLOT_NEW_GLOBAL_REF] = jni_new_global_ref as usize;
    slots[JNI_ENV_SLOT_DELETE_GLOBAL_REF] = jni_delete_global_ref as usize;
    slots[JNI_ENV_SLOT_DELETE_LOCAL_REF] = jni_delete_local_ref as usize;
    slots[JNI_ENV_SLOT_GET_METHOD_ID] = jni_get_method_id as usize;
    slots[JNI_ENV_SLOT_CALL_INT_METHOD] = jni_call_int_method as usize;
    slots[JNI_ENV_SLOT_NEW_STRING_UTF] = jni_new_string_utf as usize;
    slots[JNI_ENV_SLOT_GET_STRING_UTF_LENGTH] = jni_get_string_utf_length as usize;
    slots[JNI_ENV_SLOT_GET_STRING_UTF_CHARS] = jni_get_string_utf_chars as usize;
    slots[JNI_ENV_SLOT_RELEASE_STRING_UTF_CHARS] = jni_release_string_utf_chars as usize;
    slots[JNI_ENV_SLOT_REGISTER_NATIVES] = jni_register_natives as usize;
    slots[JNI_ENV_SLOT_UNREGISTER_NATIVES] = jni_unregister_natives as usize;
    slots[JNI_ENV_SLOT_EXCEPTION_CHECK] = jni_exception_check as usize;
    JniNativeInterface { slots }
});
