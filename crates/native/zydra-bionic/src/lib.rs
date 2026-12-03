//! Clean-room Android Bionic libc ABI shim, Linux ARM64 syscall translator,
//! VirtualFS-jailed file operations, and `JNIEnv`/`JavaVM` bridge.

pub mod jni;
pub mod syscall;
pub mod trampolines;

pub use jni::{
    JClass, JMethodId, JObject, JString, JavaVmRaw, JniBridge, JniEnvRaw, JniInvokeInterface,
    JniNativeInterface, JniNativeMethodSpec, JniRawSession, MethodDispatchCallback,
    RawJniNativeMethod, RegisterNativeCallback, RegisteredNative, JNI_EDETACHED, JNI_ERR,
    JNI_EVERSION, JNI_FALSE, JNI_OK, JNI_TRUE, JNI_VERSION_1_2, JNI_VERSION_1_4, JNI_VERSION_1_6,
};
pub use syscall::{
    resolve_jailed_path, translate_linux_clock_id, LinuxAarch64Stat, LinuxTimespec, LinuxUtsname,
    SyscallTable, LINUX_AT_FDCWD, LINUX_CLOCK_BOOTTIME, LINUX_CLOCK_MONOTONIC,
    LINUX_CLOCK_MONOTONIC_RAW, LINUX_CLOCK_PROCESS_CPUTIME_ID, LINUX_CLOCK_REALTIME,
    LINUX_CLOCK_THREAD_CPUTIME_ID, LINUX_EACCES, LINUX_EBADF, LINUX_EEXIST, LINUX_EFAULT,
    LINUX_EINVAL, LINUX_ENOENT, LINUX_ENOSYS, LINUX_O_APPEND, LINUX_O_CREAT, LINUX_O_EXCL,
    LINUX_O_RDONLY, LINUX_O_RDWR, LINUX_O_TRUNC, LINUX_O_WRONLY, SYS_CLOCK_GETTIME, SYS_CLOSE,
    SYS_FSTAT, SYS_GETEUID, SYS_GETPID, SYS_GETTID, SYS_GETUID, SYS_NEWFSTATAT, SYS_OPENAT,
    SYS_READ, SYS_UNAME, SYS_UNLINKAT, SYS_WRITE,
};
pub use trampolines::{
    android_prio_to_log_level, bionic_android_get_device_api_level, bionic_android_log_print,
    bionic_android_log_write, bionic_clock_gettime, bionic_close, bionic_errno, bionic_fstat,
    bionic_getpid, bionic_getuid, bionic_open, bionic_openat, bionic_read, bionic_stat,
    bionic_syscall, bionic_sysconf, bionic_system_property_get, bionic_unlink, bionic_write,
    get_bionic_errno, set_bionic_errno, ANDROID_LOG_DEBUG, ANDROID_LOG_DEFAULT, ANDROID_LOG_ERROR,
    ANDROID_LOG_FATAL, ANDROID_LOG_INFO, ANDROID_LOG_VERBOSE, ANDROID_LOG_WARN, BIONIC_SC_CLK_TCK,
    BIONIC_SC_NPROCESSORS_CONF, BIONIC_SC_NPROCESSORS_ONLN, BIONIC_SC_OPEN_MAX, BIONIC_SC_PAGESIZE,
    PROP_VALUE_MAX,
};

use parking_lot::{Mutex, RwLock};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use zydra_abi::VirtualFs;
use zydra_types::{DeviceIdentity, LogEntry, ANDROID_14_API_LEVEL};

/// Default capacity of the shared Bionic/logcat `LogEntry` ring buffer.
pub const DEFAULT_LOG_RING_CAPACITY: usize = 4_096;

/// Bounded thread-safe ring buffer capturing `__android_log_write`, `__android_log_print`,
/// and native stdout/stderr log entries.
#[derive(Debug)]
pub struct LogRingBuffer {
    capacity: usize,
    entries: Mutex<VecDeque<LogEntry>>,
}

impl Default for LogRingBuffer {
    fn default() -> Self {
        Self::new(DEFAULT_LOG_RING_CAPACITY)
    }
}

impl LogRingBuffer {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            capacity: cap,
            entries: Mutex::new(VecDeque::with_capacity(cap.min(256))),
        }
    }

    pub fn push(&self, entry: LogEntry) {
        let mut guard = self.entries.lock();
        if guard.len() >= self.capacity {
            guard.pop_front();
        }
        guard.push_back(entry);
    }

    pub fn recent(&self, limit: usize) -> Vec<LogEntry> {
        let guard = self.entries.lock();
        let len = guard.len();
        let skip = len.saturating_sub(limit);
        guard.iter().skip(skip).cloned().collect()
    }

    pub fn all(&self) -> Vec<LogEntry> {
        self.entries.lock().iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.entries.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.lock().is_empty()
    }

    pub fn clear(&self) {
        self.entries.lock().clear();
    }
}

thread_local! {
    static ACTIVE_RUNTIME: RefCell<Option<Arc<BionicRuntime>>> = const { RefCell::new(None) };
}

static DEFAULT_RUNTIME: RwLock<Option<Arc<BionicRuntime>>> = RwLock::new(None);

/// Install a process-wide fallback runtime used when no thread-local context guard is active.
pub fn set_default_runtime(runtime: Option<Arc<BionicRuntime>>) {
    *DEFAULT_RUNTIME.write() = runtime;
}

/// Run `f` against the active thread-local [`BionicRuntime`] (or process-wide default if set).
pub fn with_active_runtime<R>(f: impl FnOnce(&BionicRuntime) -> R) -> Option<R> {
    let local = ACTIVE_RUNTIME.with(|slot| slot.borrow().clone());
    if let Some(rt) = local {
        return Some(f(&rt));
    }
    let fallback = DEFAULT_RUNTIME.read().clone();
    fallback.map(|rt| f(&rt))
}

/// RAII guard binding a [`BionicRuntime`] to the current thread for C-ABI trampoline dispatch.
pub struct BionicContextGuard {
    previous: Option<Arc<BionicRuntime>>,
}

impl Drop for BionicContextGuard {
    fn drop(&mut self) {
        ACTIVE_RUNTIME.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

/// Central Android Bionic libc & system library runtime for a Zydra virtual device instance.
pub struct BionicRuntime {
    identity: RwLock<DeviceIdentity>,
    extra_props: RwLock<BTreeMap<String, String>>,
    logs: Arc<LogRingBuffer>,
    syscalls: Arc<SyscallTable>,
    jni: Arc<JniBridge>,
    library_symbols: HashMap<String, HashMap<String, usize>>,
    global_symbols: HashMap<String, usize>,
    registered_libs: Vec<String>,
}

impl BionicRuntime {
    /// Create a new Bionic runtime bound to an instance `DeviceIdentity`, optional `VirtualFs`,
    /// and shared [`LogRingBuffer`].
    pub fn new(
        identity: DeviceIdentity,
        vfs: Option<Arc<dyn VirtualFs>>,
        logs: Arc<LogRingBuffer>,
    ) -> Arc<Self> {
        Self::with_process_ids(identity, vfs, logs, 1000, 10_000)
    }

    /// Create a new Bionic runtime with explicit virtualized Android PID and UID.
    pub fn with_process_ids(
        identity: DeviceIdentity,
        vfs: Option<Arc<dyn VirtualFs>>,
        logs: Arc<LogRingBuffer>,
        virtual_pid: u32,
        virtual_uid: u32,
    ) -> Arc<Self> {
        let log_sink_buf = Arc::clone(&logs);
        let log_sink = Arc::new(move |entry: LogEntry| {
            log_sink_buf.push(entry);
        });
        let syscalls = Arc::new(SyscallTable::new(
            vfs,
            Some(log_sink),
            virtual_pid,
            virtual_uid,
        ));
        let jni = JniBridge::new();
        let (library_symbols, global_symbols) = trampolines::build_default_symbol_tables();
        let mut registered_libs: Vec<String> = library_symbols.keys().cloned().collect();
        registered_libs.sort();

        Arc::new(Self {
            identity: RwLock::new(identity),
            extra_props: RwLock::new(BTreeMap::new()),
            logs,
            syscalls,
            jni,
            library_symbols,
            global_symbols,
            registered_libs,
        })
    }

    /// Bind this runtime to the current thread so C-ABI trampolines route into this instance.
    pub fn enter_context(self: &Arc<Self>) -> BionicContextGuard {
        let previous = ACTIVE_RUNTIME.with(|slot| slot.borrow_mut().replace(Arc::clone(self)));
        BionicContextGuard { previous }
    }

    /// Snapshot of the current spoofed [`DeviceIdentity`].
    pub fn identity(&self) -> DeviceIdentity {
        self.identity.read().clone()
    }

    /// Update the live instance [`DeviceIdentity`] returned by `__system_property_get`.
    pub fn set_identity(&self, identity: DeviceIdentity) {
        *self.identity.write() = identity;
    }

    /// Set a custom Android system property override (e.g. `debug.zydra.mode`).
    pub fn set_system_property(&self, key: impl Into<String>, value: impl Into<String>) {
        self.extra_props.write().insert(key.into(), value.into());
    }

    /// Resolve an Android system property from overrides or the instance's [`DeviceIdentity`].
    pub fn get_system_property(&self, key: &str) -> Option<String> {
        if let Some(custom) = self.extra_props.read().get(key) {
            return Some(custom.clone());
        }
        let id = self.identity.read();
        let value = match key {
            "ro.product.model" | "ro.product.system.model" => id.model.clone(),
            "ro.product.manufacturer" | "ro.product.system.manufacturer" => id.manufacturer.clone(),
            "ro.product.brand" | "ro.product.system.brand" => id.brand.clone(),
            "ro.product.device" | "ro.product.system.device" => id.device.clone(),
            "ro.product.name" | "ro.product.system.name" => id.product.clone(),
            "ro.build.fingerprint" | "ro.system.build.fingerprint" => id.fingerprint.clone(),
            "ro.serialno" | "ro.boot.serialno" => id.serial.clone(),
            "ro.build.id" | "ro.system.build.id" => id.build_id.clone(),
            "ro.build.version.sdk" | "ro.system.build.version.sdk" => id.sdk_int.to_string(),
            "ro.build.version.release" | "ro.system.build.version.release" => id.release.clone(),
            "ro.product.cpu.abi"
            | "ro.product.cpu.abilist"
            | "ro.product.cpu.abilist64" => id.abi.clone(),
            "persist.sys.locale" | "ro.product.locale" => id.locale.clone(),
            "persist.sys.timezone" => id.timezone.clone(),
            "ro.sf.lcd_density" => id.density_dpi.to_string(),
            "ro.hardware" => "zydra".to_string(),
            "ro.kernel.qemu" => "0".to_string(),
            _ => return None,
        };
        Some(value)
    }

    /// Return the configured Android API level (defaults to Android 14 / API 34).
    pub fn device_api_level(&self) -> u32 {
        let sdk = self.identity.read().sdk_int;
        if sdk == 0 {
            ANDROID_14_API_LEVEL
        } else {
            sdk
        }
    }

    /// Shared log ring buffer fed by `__android_log_write` / `__android_log_print`.
    pub fn logs(&self) -> &Arc<LogRingBuffer> {
        &self.logs
    }

    /// Linux ARM64 syscall translator bound to this instance's jailed `VirtualFs`.
    pub fn syscalls(&self) -> &Arc<SyscallTable> {
        &self.syscalls
    }

    /// `JNIEnv` / `JavaVM` bridge for this instance.
    pub fn jni(&self) -> &Arc<JniBridge> {
        &self.jni
    }

    /// List all Android NDK system libraries exported by this shim runtime.
    pub fn registered_libraries(&self) -> &[String] {
        &self.registered_libs
    }

    /// Resolve an exported Bionic/NDK symbol address by optional library soname and symbol name.
    pub fn resolve_symbol(&self, soname: Option<&str>, symbol: &str) -> Option<usize> {
        if let Some(lib) = soname {
            if let Some(addr) = self
                .library_symbols
                .get(lib)
                .and_then(|table| table.get(symbol))
            {
                return Some(*addr);
            }
        }
        self.global_symbols.get(symbol).copied()
    }

    /// List exported symbol names for a specific shimmed Android system library.
    pub fn library_exports(&self, soname: &str) -> Vec<String> {
        let mut names: Vec<String> = self
            .library_symbols
            .get(soname)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        names.sort();
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::path::{Path, PathBuf};
    use zydra_abi::DexValue;
    use zydra_types::{LogLevel, SnapshotInfo, ZydraError, ZydraResult};

    /// Minimal jailed test `VirtualFs` backed by a temporary directory under `/tmp`.
    struct TempVirtualFs {
        root: PathBuf,
    }

    impl TempVirtualFs {
        fn new(label: &str) -> Self {
            let unique = format!(
                "zydra_bionic_test_{}_{}_{}",
                label,
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            let root = std::env::temp_dir().join(unique);
            std::fs::create_dir_all(root.join("data/data/com.example.app/files")).unwrap();
            Self { root }
        }
    }

    impl Drop for TempVirtualFs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl VirtualFs for TempVirtualFs {
        fn resolve_android_path(&self, android_path: &str) -> ZydraResult<PathBuf> {
            let stripped = android_path.trim_start_matches('/');
            Ok(self.root.join(stripped))
        }

        fn read_file(&self, android_path: &str) -> ZydraResult<Vec<u8>> {
            Ok(std::fs::read(self.resolve_android_path(android_path)?)?)
        }

        fn write_file(&self, android_path: &str, data: &[u8]) -> ZydraResult<()> {
            let p = self.resolve_android_path(android_path)?;
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(p, data)?;
            Ok(())
        }

        fn list_dir(&self, android_path: &str) -> ZydraResult<Vec<String>> {
            let p = self.resolve_android_path(android_path)?;
            let mut out = Vec::new();
            for entry in std::fs::read_dir(p)? {
                out.push(entry?.file_name().to_string_lossy().into_owned());
            }
            Ok(out)
        }

        fn mkdir_all(&self, android_path: &str) -> ZydraResult<()> {
            std::fs::create_dir_all(self.resolve_android_path(android_path)?)?;
            Ok(())
        }

        fn remove(&self, android_path: &str) -> ZydraResult<()> {
            std::fs::remove_file(self.resolve_android_path(android_path)?)?;
            Ok(())
        }

        fn root_host_dir(&self) -> &Path {
            &self.root
        }

        fn snapshot_cow(&self, _snapshot_name: &str) -> ZydraResult<SnapshotInfo> {
            Err(ZydraError::Runtime("unused in test".into()))
        }

        fn restore_cow(&self, _snapshot_id: &str) -> ZydraResult<()> {
            Err(ZydraError::Runtime("unused in test".into()))
        }

        fn clone_rootfs_to(&self, _dest_dir: &Path) -> ZydraResult<bool> {
            Err(ZydraError::Runtime("unused in test".into()))
        }
    }

    #[test]
    fn exports_all_eight_android_system_libraries() {
        let logs = Arc::new(LogRingBuffer::default());
        let rt = BionicRuntime::new(DeviceIdentity::default(), None, logs);

        for lib in [
            "libc.so",
            "libm.so",
            "libdl.so",
            "liblog.so",
            "libz.so",
            "libandroid.so",
            "libEGL.so",
            "libGLESv2.so",
        ] {
            assert!(
                rt.registered_libraries().iter().any(|name| name == lib),
                "missing shimmed library {lib}"
            );
            assert!(
                !rt.library_exports(lib).is_empty(),
                "{lib} should export at least one symbol"
            );
        }

        assert!(rt.resolve_symbol(Some("liblog.so"), "__android_log_write").is_some());
        assert!(rt.resolve_symbol(Some("libc.so"), "__system_property_get").is_some());
        assert!(rt.resolve_symbol(Some("libc.so"), "android_get_device_api_level").is_some());
        assert!(rt.resolve_symbol(Some("libEGL.so"), "eglInitialize").is_some());
        assert!(rt.resolve_symbol(Some("libGLESv2.so"), "glGetString").is_some());
    }

    #[test]
    fn android_log_write_and_print_capture_into_ring_buffer() {
        let logs = Arc::new(LogRingBuffer::new(32));
        let rt = BionicRuntime::with_process_ids(
            DeviceIdentity::default(),
            None,
            Arc::clone(&logs),
            4242,
            10_123,
        );
        let _guard = rt.enter_context();

        let tag = CString::new("ZydraNative").unwrap();
        let text = CString::new("hello from bionic log_write").unwrap();
        let written = bionic_android_log_write(ANDROID_LOG_WARN, tag.as_ptr(), text.as_ptr());
        assert_eq!(written, text.as_bytes().len() as c_int);

        let fmt = CString::new("count=%d tag=%s hex=%x").unwrap();
        let arg_s = CString::new("ok").unwrap();
        bionic_android_log_print(
            ANDROID_LOG_INFO,
            tag.as_ptr(),
            fmt.as_ptr(),
            7,
            arg_s.as_ptr() as usize,
            0x2a,
            0,
            0,
        );

        let captured = logs.all();
        assert_eq!(captured.len(), 2);
        assert_eq!(captured[0].level, LogLevel::Warn);
        assert_eq!(captured[0].tag, "ZydraNative");
        assert_eq!(captured[0].pid, 4242);
        assert_eq!(captured[0].message, "hello from bionic log_write");

        assert_eq!(captured[1].level, LogLevel::Info);
        assert_eq!(captured[1].message, "count=7 tag=ok hex=2a");
    }

    #[test]
    fn system_property_get_spoofs_device_identity_and_api_level() {
        let mut identity = DeviceIdentity::default();
        identity.model = "Pixel 9 Pro".to_string();
        identity.manufacturer = "Google".to_string();
        identity.brand = "google".to_string();
        identity.serial = "ZYDRA999888".to_string();
        identity.sdk_int = 34;

        let logs = Arc::new(LogRingBuffer::default());
        let rt = BionicRuntime::new(identity, None, logs);
        rt.set_system_property("debug.zydra.custom", "enabled");
        let _guard = rt.enter_context();

        assert_eq!(bionic_android_get_device_api_level(), 34);

        let query = |key: &str| -> String {
            let c_key = CString::new(key).unwrap();
            let mut out = [0 as c_char; PROP_VALUE_MAX];
            let len = bionic_system_property_get(c_key.as_ptr(), out.as_mut_ptr());
            assert!(len >= 0);
            // SAFETY: `bionic_system_property_get` guarantees NUL termination.
            unsafe { CStr::from_ptr(out.as_ptr()).to_string_lossy().into_owned() }
        };

        assert_eq!(query("ro.product.model"), "Pixel 9 Pro");
        assert_eq!(query("ro.product.manufacturer"), "Google");
        assert_eq!(query("ro.serialno"), "ZYDRA999888");
        assert_eq!(query("ro.build.version.sdk"), "34");
        assert_eq!(query("ro.product.cpu.abi"), "arm64-v8a");
        assert_eq!(query("debug.zydra.custom"), "enabled");
        assert_eq!(query("ro.nonexistent.prop"), "");

        // Verify __errno & clock_gettime & sysconf trampolines as well.
        unsafe {
            *bionic_errno() = 42;
            assert_eq!(*bionic_errno(), 42);
        }
        let mut ts = LinuxTimespec::default();
        assert_eq!(bionic_clock_gettime(LINUX_CLOCK_MONOTONIC, &mut ts), 0);
        assert!(ts.tv_sec > 0 || ts.tv_nsec > 0);
        assert!(bionic_sysconf(BIONIC_SC_PAGESIZE) >= 4096);
    }

    #[test]
    fn jailed_openat_blocks_etc_passwd_traversal_and_allows_rootfs_io() {
        let vfs = Arc::new(TempVirtualFs::new("openat_jail"));
        let logs = Arc::new(LogRingBuffer::default());
        let rt = BionicRuntime::with_process_ids(
            DeviceIdentity::default(),
            Some(vfs),
            logs,
            5555,
            10_042,
        );
        let _guard = rt.enter_context();
        let sc = rt.syscalls();

        // Direct `/etc/passwd` access must be blocked with -EACCES.
        assert_eq!(
            sc.sys_openat(LINUX_AT_FDCWD, "/etc/passwd", LINUX_O_RDONLY, 0),
            -LINUX_EACCES
        );

        // Path traversal escape attempt must be blocked with -EACCES.
        assert_eq!(
            sc.sys_openat(
                LINUX_AT_FDCWD,
                "/data/data/com.example.app/files/../../../../../../etc/passwd",
                LINUX_O_RDONLY,
                0
            ),
            -LINUX_EACCES
        );

        // Also test via raw register-ABI dispatch (`SYS_OPENAT = 56`).
        let evil = CString::new("/data/../../etc/passwd").unwrap();
        let rc = unsafe {
            sc.dispatch(
                SYS_OPENAT,
                [
                    LINUX_AT_FDCWD as u64,
                    evil.as_ptr() as u64,
                    LINUX_O_RDONLY as u64,
                    0,
                    0,
                    0,
                ],
            )
        };
        assert_eq!(rc, -LINUX_EACCES);

        // Also verify C-ABI `bionic_open` sets thread-local errno = EACCES and returns -1.
        let etc_passwd = CString::new("/etc/passwd").unwrap();
        assert_eq!(bionic_open(etc_passwd.as_ptr(), LINUX_O_RDONLY as c_int, 0), -1);
        assert_eq!(get_bionic_errno(), LINUX_EACCES as c_int);

        // Legitimate file inside Virtual RootFS works end-to-end: openat -> write -> fstat -> close -> reopen -> read -> unlink.
        let app_file = "/data/data/com.example.app/files/state.txt";
        let fd = sc.sys_openat(
            LINUX_AT_FDCWD,
            app_file,
            LINUX_O_RDWR | LINUX_O_CREAT | LINUX_O_TRUNC,
            0o644,
        );
        assert!(fd >= 100, "expected virtual FD >= 100, got {fd}");
        assert_eq!(sc.sys_write(fd as i32, b"zydra-jailed-payload"), 20);
        let st = sc.sys_fstat(fd as i32).expect("fstat succeeds");
        assert_eq!(st.st_size, 20);
        assert_eq!(sc.sys_close(fd as i32), 0);

        let fd2 = sc.sys_openat(LINUX_AT_FDCWD, app_file, LINUX_O_RDONLY, 0);
        assert!(fd2 >= 100);
        let mut read_buf = [0u8; 32];
        let n = sc.sys_read(fd2 as i32, &mut read_buf);
        assert_eq!(n, 20);
        assert_eq!(&read_buf[..20], b"zydra-jailed-payload");
        assert_eq!(sc.sys_close(fd2 as i32), 0);

        // Verify metadata & identity syscalls both directly and via raw register-ABI dispatch.
        assert_eq!(sc.sys_getpid(), 5555);
        assert_eq!(sc.sys_getuid(), 10_042);
        let mut uts = LinuxUtsname::default();
        let mut ts = LinuxTimespec::default();
        unsafe {
            assert_eq!(sc.dispatch(SYS_GETPID, [0; 6]), 5555);
            assert_eq!(sc.dispatch(SYS_GETUID, [0; 6]), 10_042);
            assert_eq!(
                sc.dispatch(
                    SYS_CLOCK_GETTIME,
                    [LINUX_CLOCK_MONOTONIC as u64, (&mut ts as *mut LinuxTimespec) as u64, 0, 0, 0, 0]
                ),
                0
            );
            assert!(ts.tv_sec > 0 || ts.tv_nsec > 0);
            assert_eq!(
                sc.dispatch(
                    SYS_UNAME,
                    [(&mut uts as *mut LinuxUtsname) as u64, 0, 0, 0, 0, 0]
                ),
                0
            );
        }
        assert_eq!(uts.sysname_str(), "Linux");
        assert_eq!(uts.machine_str(), "aarch64");

        // Symlink inside Virtual RootFS pointing to host `/etc/passwd` must also be blocked.
        let vfs_root = rt.syscalls().sys_stat_path("/data/data/com.example.app/files");
        assert!(vfs_root.is_ok());

        assert_eq!(sc.sys_unlink_path(app_file), 0);
        assert_eq!(
            sc.sys_openat(LINUX_AT_FDCWD, app_file, LINUX_O_RDONLY, 0),
            -LINUX_ENOENT
        );
    }

    #[test]
    fn jailed_openat_blocks_symlink_escape_to_host_etc_passwd() {
        let vfs = Arc::new(TempVirtualFs::new("symlink_escape"));
        let link_path = vfs
            .root_host_dir()
            .join("data/data/com.example.app/files/evil_link");
        std::os::unix::fs::symlink("/etc/passwd", &link_path).unwrap();

        let logs = Arc::new(LogRingBuffer::default());
        let rt = BionicRuntime::new(DeviceIdentity::default(), Some(vfs), logs);
        let rc = rt.syscalls().sys_openat(
            LINUX_AT_FDCWD,
            "/data/data/com.example.app/files/evil_link",
            LINUX_O_RDONLY,
            0,
        );
        assert_eq!(rc, -LINUX_EACCES);
    }

    #[test]
    fn jni_bridge_string_method_and_register_natives_roundtrip() {
        let jni = JniBridge::new();

        // Install a mock DEX dispatch callback handling `CallIntMethod`.
        jni.set_method_callback(Arc::new(|cls, method, sig, _recv, args| {
            assert_eq!(cls, "com/example/Crypto");
            assert_eq!(method, "computeChecksum");
            assert_eq!(sig, "()I");
            let bonus = args.first().and_then(DexValue::as_i32).unwrap_or(0);
            Ok(DexValue::Int(1337 + bonus))
        }));

        // 1. Safe Rust API roundtrip.
        assert_eq!(jni.get_version(), JNI_VERSION_1_6);
        let cls = jni.find_class("com/example/Crypto").unwrap();
        let mid = jni.get_method_id(cls, "computeChecksum", "()I").unwrap();
        let obj = jni.new_object(DexValue::ObjectRef(1));
        assert_eq!(jni.call_int_method(obj, mid, &[DexValue::Int(63)]).unwrap(), 1400);

        let jstr = jni.new_string_utf("hello-jni-zydra").unwrap();
        assert_eq!(jni.get_string_utf(jstr).unwrap(), "hello-jni-zydra");

        // 2. Real C-ABI vtable roundtrip through `JavaVmRaw` and `JniEnvRaw`.
        let session = jni.create_raw_session();
        unsafe {
            let vm = session.vm_ptr();
            let get_env_fn: extern "C" fn(*mut JavaVmRaw, *mut *mut c_void, c_int) -> c_int =
                std::mem::transmute((*(*vm).functions).slots[jni::JNI_INVOKE_SLOT_GET_ENV]);
            let mut raw_env: *mut c_void = std::ptr::null_mut();
            assert_eq!(get_env_fn(vm, &mut raw_env, JNI_VERSION_1_6), JNI_OK);
            assert_eq!(raw_env.cast::<JniEnvRaw>(), session.env_ptr());

            let env = raw_env.cast::<JniEnvRaw>();
            let vtable = &(*(*env).functions).slots;

            // GetVersion -> JNI_VERSION_1_6
            let get_ver: extern "C" fn(*mut JniEnvRaw) -> c_int =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_GET_VERSION]);
            assert_eq!(get_ver(env), JNI_VERSION_1_6);

            // NewStringUTF + GetStringUTFChars + ReleaseStringUTFChars
            let new_str: extern "C" fn(*mut JniEnvRaw, *const c_char) -> usize =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_NEW_STRING_UTF]);
            let get_chars: extern "C" fn(*mut JniEnvRaw, usize, *mut u8) -> *const c_char =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_GET_STRING_UTF_CHARS]);
            let rel_chars: extern "C" fn(*mut JniEnvRaw, usize, *const c_char) =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_RELEASE_STRING_UTF_CHARS]);

            let input = CString::new("c-abi-jni-roundtrip").unwrap();
            let s_handle = new_str(env, input.as_ptr());
            assert_ne!(s_handle, 0);
            let mut is_copy: u8 = 99;
            let chars_ptr = get_chars(env, s_handle, &mut is_copy);
            assert!(!chars_ptr.is_null());
            assert_eq!(is_copy, JNI_FALSE);
            assert_eq!(CStr::from_ptr(chars_ptr).to_str().unwrap(), "c-abi-jni-roundtrip");
            rel_chars(env, s_handle, chars_ptr);

            // FindClass + GetMethodID + CallIntMethod
            let find_class: extern "C" fn(*mut JniEnvRaw, *const c_char) -> usize =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_FIND_CLASS]);
            let get_mid: extern "C" fn(*mut JniEnvRaw, usize, *const c_char, *const c_char) -> usize =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_GET_METHOD_ID]);
            let call_int: extern "C" fn(*mut JniEnvRaw, usize, usize) -> c_int =
                std::mem::transmute(vtable[jni::JNI_ENV_SLOT_CALL_INT_METHOD]);

            let c_cls_name = CString::new("com/example/Crypto").unwrap();
            let c_method = CString::new("computeChecksum").unwrap();
            let c_sig = CString::new("()I").unwrap();
            let raw_cls = find_class(env, c_cls_name.as_ptr());
            let raw_mid = get_mid(env, raw_cls, c_method.as_ptr(), c_sig.as_ptr());
            assert_eq!(call_int(env, obj.0, raw_mid), 1337);

            // RegisterNatives via C-ABI vtable
            extern "C" fn dummy_native_fn() {}
            let native_name = CString::new("nativeDecrypt").unwrap();
            let native_sig = CString::new("([B)[B").unwrap();
            let method_desc = RawJniNativeMethod {
                name: native_name.as_ptr(),
                signature: native_sig.as_ptr(),
                fn_ptr: dummy_native_fn as *const c_void,
            };
            let reg_natives: extern "C" fn(
                *mut JniEnvRaw,
                usize,
                *const RawJniNativeMethod,
                c_int,
            ) -> c_int = std::mem::transmute(vtable[jni::JNI_ENV_SLOT_REGISTER_NATIVES]);
            assert_eq!(reg_natives(env, raw_cls, &method_desc, 1), JNI_OK);

            let looked_up = jni.lookup_native("com/example/Crypto", "nativeDecrypt", "([B)[B");
            assert_eq!(looked_up, Some(dummy_native_fn as usize));
        }
    }
}
