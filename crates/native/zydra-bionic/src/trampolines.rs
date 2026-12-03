//! C-ABI Bionic libc & Android NDK system library trampolines.
//!
//! Covers `libc.so`, `libm.so`, `libdl.so`, `liblog.so`, `libz.so`, `libandroid.so`,
//! `libEGL.so`, and `libGLESv2.so`, routing logging, system properties, clocks, and jailed
//! filesystem calls into the active [`BionicRuntime`].

use crate::syscall::{
    LinuxAarch64Stat, LinuxTimespec, LINUX_AT_FDCWD, LINUX_EACCES, LINUX_EINVAL,
};
use crate::{with_active_runtime, BionicRuntime};
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{c_char, c_double, c_float, c_int, c_long, c_uint, c_void, CStr};
use std::time::{SystemTime, UNIX_EPOCH};
use zydra_types::{LogEntry, LogLevel, ANDROID_14_API_LEVEL};

/// Android `PROP_VALUE_MAX` from `<sys/system_properties.h>`.
pub const PROP_VALUE_MAX: usize = 92;

// --- Android `<android/log.h>` priority constants ---
pub const ANDROID_LOG_UNKNOWN: c_int = 0;
pub const ANDROID_LOG_DEFAULT: c_int = 1;
pub const ANDROID_LOG_VERBOSE: c_int = 2;
pub const ANDROID_LOG_DEBUG: c_int = 3;
pub const ANDROID_LOG_INFO: c_int = 4;
pub const ANDROID_LOG_WARN: c_int = 5;
pub const ANDROID_LOG_ERROR: c_int = 6;
pub const ANDROID_LOG_FATAL: c_int = 7;
pub const ANDROID_LOG_SILENT: c_int = 8;

// --- Android Bionic `<unistd.h>` `_SC_*` constants ---
pub const BIONIC_SC_CLK_TCK: c_int = 0x0006;
pub const BIONIC_SC_OPEN_MAX: c_int = 0x000b;
pub const BIONIC_SC_PAGESIZE: c_int = 0x0027;
pub const BIONIC_SC_PAGE_SIZE: c_int = 0x0028;
pub const BIONIC_SC_NPROCESSORS_CONF: c_int = 0x0060;
pub const BIONIC_SC_NPROCESSORS_ONLN: c_int = 0x0061;
pub const BIONIC_SC_PHYS_PAGES: c_int = 0x0062;

thread_local! {
    static BIONIC_ERRNO: Cell<c_int> = const { Cell::new(0) };
}

/// Set the current thread's Bionic `errno`.
#[inline]
pub fn set_bionic_errno(err: c_int) {
    BIONIC_ERRNO.with(|cell| cell.set(err));
}

/// Read the current thread's Bionic `errno`.
#[inline]
pub fn get_bionic_errno() -> c_int {
    BIONIC_ERRNO.with(Cell::get)
}

/// Convert an Android `<android/log.h>` priority integer to [`LogLevel`].
pub fn android_prio_to_log_level(prio: c_int) -> LogLevel {
    match prio {
        ANDROID_LOG_VERBOSE => LogLevel::Verbose,
        ANDROID_LOG_DEBUG => LogLevel::Debug,
        ANDROID_LOG_INFO | ANDROID_LOG_DEFAULT | ANDROID_LOG_UNKNOWN => LogLevel::Info,
        ANDROID_LOG_WARN => LogLevel::Warn,
        ANDROID_LOG_ERROR => LogLevel::Error,
        ANDROID_LOG_FATAL | ANDROID_LOG_SILENT => LogLevel::Assert,
        _ => LogLevel::Info,
    }
}

fn push_log_entry(prio: c_int, tag: &str, message: String) -> c_int {
    let level = android_prio_to_log_level(prio);
    let written = message.len() as c_int;
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    with_active_runtime(|rt| {
        let pid = rt.syscalls().pid();
        rt.logs().push(LogEntry {
            timestamp_ms: now_ms,
            level,
            tag: tag.to_string(),
            pid,
            tid: pid,
            message,
        });
    });

    written
}

/// Format a minimal printf-style format string against up to 5 AAPCS64 register arguments.
///
/// Only reads arguments corresponding to explicit format specifiers so trailing uninitialized
/// registers are never dereferenced.
unsafe fn format_printf_args(fmt: &str, args: [usize; 5]) -> String {
    let mut out = String::with_capacity(fmt.len() + 32);
    let bytes = fmt.as_bytes();
    let mut i = 0usize;
    let mut arg_idx = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'%' {
            let ch = fmt[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        i += 1;
        if i >= bytes.len() {
            out.push('%');
            break;
        }
        if bytes[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }

        // Skip optional flags, width, precision, and length modifiers (`l`, `ll`, `z`, `h`).
        while i < bytes.len()
            && matches!(
                bytes[i],
                b'-' | b'+' | b' ' | b'#' | b'0'..=b'9' | b'.' | b'l' | b'h' | b'z'
            )
        {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }

        let spec = bytes[i];
        i += 1;

        let mut next_arg = || -> usize {
            let v = args.get(arg_idx).copied().unwrap_or(0);
            arg_idx += 1;
            v
        };

        match spec {
            b's' => {
                let ptr = next_arg() as *const c_char;
                if ptr.is_null() {
                    out.push_str("(null)");
                } else {
                    out.push_str(&CStr::from_ptr(ptr).to_string_lossy());
                }
            }
            b'd' | b'i' => {
                let val = next_arg() as isize;
                out.push_str(&val.to_string());
            }
            b'u' => {
                let val = next_arg();
                out.push_str(&val.to_string());
            }
            b'x' => {
                let val = next_arg();
                out.push_str(&format!("{val:x}"));
            }
            b'X' => {
                let val = next_arg();
                out.push_str(&format!("{val:X}"));
            }
            b'p' => {
                let val = next_arg();
                out.push_str(&format!("0x{val:x}"));
            }
            b'c' => {
                let val = (next_arg() & 0xff) as u8 as char;
                out.push(val);
            }
            other => {
                out.push('%');
                out.push(other as char);
            }
        }
    }

    out
}

// ============================================================================
// liblog.so trampolines
// ============================================================================

/// Bionic `liblog.so`: `int __android_log_write(int prio, const char *tag, const char *text)`.
pub extern "C" fn bionic_android_log_write(
    prio: c_int,
    tag: *const c_char,
    text: *const c_char,
) -> c_int {
    // SAFETY: Null pointers are explicitly guarded before `CStr::from_ptr`.
    let tag_str = unsafe {
        if tag.is_null() {
            "native".to_string()
        } else {
            CStr::from_ptr(tag).to_string_lossy().into_owned()
        }
    };
    let text_str = unsafe {
        if text.is_null() {
            String::new()
        } else {
            CStr::from_ptr(text).to_string_lossy().into_owned()
        }
    };
    push_log_entry(prio, &tag_str, text_str)
}

/// Bionic `liblog.so`: AAPCS64 register-ABI trampoline for `__android_log_print`.
pub extern "C" fn bionic_android_log_print(
    prio: c_int,
    tag: *const c_char,
    fmt: *const c_char,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
) -> c_int {
    // SAFETY: Null pointers are guarded; `format_printf_args` reads register args only for matching format specs.
    unsafe {
        let tag_str = if tag.is_null() {
            "native".to_string()
        } else {
            CStr::from_ptr(tag).to_string_lossy().into_owned()
        };
        let fmt_str = if fmt.is_null() {
            String::new()
        } else {
            CStr::from_ptr(fmt).to_string_lossy().into_owned()
        };
        let msg = format_printf_args(&fmt_str, [a1, a2, a3, a4, a5]);
        push_log_entry(prio, &tag_str, msg)
    }
}

pub extern "C" fn bionic_android_log_assert(
    cond: *const c_char,
    tag: *const c_char,
    fmt: *const c_char,
) {
    // SAFETY: Null pointers are guarded.
    unsafe {
        let tag_str = if tag.is_null() {
            "assert".to_string()
        } else {
            CStr::from_ptr(tag).to_string_lossy().into_owned()
        };
        let cond_str = if cond.is_null() {
            "assertion failed"
        } else {
            CStr::from_ptr(cond).to_str().unwrap_or("assertion failed")
        };
        let msg_str = if fmt.is_null() {
            cond_str.to_string()
        } else {
            format!("{cond_str}: {}", CStr::from_ptr(fmt).to_string_lossy())
        };
        push_log_entry(ANDROID_LOG_FATAL, &tag_str, msg_str);
    }
}

pub extern "C" fn bionic_android_log_is_loggable(
    prio: c_int,
    _tag: *const c_char,
    default_prio: c_int,
) -> c_int {
    c_int::from(prio >= default_prio)
}

// ============================================================================
// libc.so core Bionic trampolines
// ============================================================================

/// Bionic `libc.so`: `int* __errno(void)`.
pub extern "C" fn bionic_errno() -> *mut c_int {
    BIONIC_ERRNO.with(Cell::as_ptr)
}

/// Bionic `libc.so`: `pid_t getpid(void)`.
pub extern "C" fn bionic_getpid() -> libc::pid_t {
    with_active_runtime(|rt| rt.syscalls().pid() as libc::pid_t)
        .unwrap_or_else(|| unsafe { libc::getpid() })
}

/// Bionic `libc.so`: `uid_t getuid(void)`.
pub extern "C" fn bionic_getuid() -> libc::uid_t {
    with_active_runtime(|rt| rt.syscalls().uid() as libc::uid_t).unwrap_or(10_000)
}

/// Bionic `libc.so`: `int clock_gettime(clockid_t clk_id, struct timespec *tp)`.
pub extern "C" fn bionic_clock_gettime(clk_id: c_int, tp: *mut LinuxTimespec) -> c_int {
    if tp.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    let res = with_active_runtime(|rt| rt.syscalls().sys_clock_gettime(clk_id))
        .unwrap_or_else(|| {
            let table = crate::syscall::SyscallTable::new(None, None, 1000, 10000);
            table.sys_clock_gettime(clk_id)
        });
    match res {
        Ok(ts) => {
            // SAFETY: `tp` checked non-null.
            unsafe {
                tp.write(ts);
            }
            0
        }
        Err(errno) => {
            set_bionic_errno(errno as c_int);
            -1
        }
    }
}

/// Bionic `libc.so`: `long sysconf(int name)` translating Android/Linux `_SC_*` constants.
pub extern "C" fn bionic_sysconf(name: c_int) -> c_long {
    match name {
        BIONIC_SC_PAGESIZE | BIONIC_SC_PAGE_SIZE => {
            // SAFETY: `sysconf(_SC_PAGESIZE)` has no preconditions.
            unsafe { libc::sysconf(libc::_SC_PAGESIZE) }
        }
        BIONIC_SC_CLK_TCK => 100,
        BIONIC_SC_OPEN_MAX => 1024,
        BIONIC_SC_NPROCESSORS_CONF | BIONIC_SC_NPROCESSORS_ONLN => {
            std::thread::available_parallelism()
                .map(|n| n.get() as c_long)
                .unwrap_or(4)
        }
        BIONIC_SC_PHYS_PAGES => {
            // Report 4 GiB virtual device RAM in host pages for guest heuristics.
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096);
            (4 * 1024 * 1024 * 1024_i64 / page as i64) as c_long
        }
        _ => {
            set_bionic_errno(LINUX_EINVAL as c_int);
            -1
        }
    }
}

/// Bionic `libc.so`: `int android_get_device_api_level(void)` (Android 14 -> `34`).
pub extern "C" fn bionic_android_get_device_api_level() -> c_int {
    with_active_runtime(|rt| rt.device_api_level() as c_int)
        .unwrap_or(ANDROID_14_API_LEVEL as c_int)
}

/// Bionic `libc.so`: `int __system_property_get(const char *name, char *value)`.
pub extern "C" fn bionic_system_property_get(name: *const c_char, value: *mut c_char) -> c_int {
    if name.is_null() || value.is_null() {
        return 0;
    }
    // SAFETY: Both pointers verified non-null; `value` has capacity `PROP_VALUE_MAX` per Bionic ABI.
    unsafe {
        let Ok(key) = CStr::from_ptr(name).to_str() else {
            *value = 0;
            return 0;
        };

        let prop_val = with_active_runtime(|rt| rt.get_system_property(key)).flatten();
        match prop_val {
            Some(val) => {
                let bytes = val.as_bytes();
                let copy_len = bytes.len().min(PROP_VALUE_MAX - 1);
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), value.cast::<u8>(), copy_len);
                *value.add(copy_len) = 0;
                copy_len as c_int
            }
            None => {
                *value = 0;
                0
            }
        }
    }
}

/// Helper converting negative Linux errno syscall result to C `-1` + thread-local `errno`.
fn syscall_rc_to_c(rc: i64) -> c_int {
    if rc < 0 {
        set_bionic_errno((-rc) as c_int);
        -1
    } else {
        rc as c_int
    }
}

/// Jailed Bionic `open(pathname, flags, mode)` routed through `VirtualFs`.
pub extern "C" fn bionic_open(pathname: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    bionic_openat(LINUX_AT_FDCWD, pathname, flags, mode)
}

/// Jailed Bionic `openat(dirfd, pathname, flags, mode)` routed through `VirtualFs`.
pub extern "C" fn bionic_openat(
    dirfd: c_int,
    pathname: *const c_char,
    flags: c_int,
    mode: c_uint,
) -> c_int {
    if pathname.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    // SAFETY: `pathname` verified non-null.
    let Ok(path) = (unsafe { CStr::from_ptr(pathname).to_str() }) else {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    };
    let rc = with_active_runtime(|rt| {
        rt.syscalls()
            .sys_openat(dirfd, path, flags as u32, mode)
    })
    .unwrap_or(-LINUX_EACCES);
    syscall_rc_to_c(rc)
}

/// Jailed Bionic `close(fd)`.
pub extern "C" fn bionic_close(fd: c_int) -> c_int {
    let rc = with_active_runtime(|rt| rt.syscalls().sys_close(fd)).unwrap_or(-LINUX_EACCES);
    syscall_rc_to_c(rc)
}

/// Jailed Bionic `read(fd, buf, count)`.
pub extern "C" fn bionic_read(fd: c_int, buf: *mut c_void, count: usize) -> isize {
    if count == 0 {
        return 0;
    }
    if buf.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    // SAFETY: `buf` verified non-null for `count` bytes by C caller contract.
    let slice = unsafe { std::slice::from_raw_parts_mut(buf.cast::<u8>(), count) };
    let rc = with_active_runtime(|rt| rt.syscalls().sys_read(fd, slice)).unwrap_or(-LINUX_EACCES);
    if rc < 0 {
        set_bionic_errno((-rc) as c_int);
        -1
    } else {
        rc as isize
    }
}

/// Jailed Bionic `write(fd, buf, count)`.
pub extern "C" fn bionic_write(fd: c_int, buf: *const c_void, count: usize) -> isize {
    if count == 0 {
        return 0;
    }
    if buf.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    // SAFETY: `buf` verified non-null for `count` bytes by C caller contract.
    let slice = unsafe { std::slice::from_raw_parts(buf.cast::<u8>(), count) };
    let rc = with_active_runtime(|rt| rt.syscalls().sys_write(fd, slice)).unwrap_or(-LINUX_EACCES);
    if rc < 0 {
        set_bionic_errno((-rc) as c_int);
        -1
    } else {
        rc as isize
    }
}

/// Jailed Bionic `stat(pathname, statbuf)`.
pub extern "C" fn bionic_stat(pathname: *const c_char, statbuf: *mut LinuxAarch64Stat) -> c_int {
    if pathname.is_null() || statbuf.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    // SAFETY: Non-null pointers checked above.
    let Ok(path) = (unsafe { CStr::from_ptr(pathname).to_str() }) else {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    };
    let res = with_active_runtime(|rt| rt.syscalls().sys_stat_path(path))
        .unwrap_or(Err(LINUX_EACCES));
    match res {
        Ok(st) => {
            // SAFETY: `statbuf` verified non-null.
            unsafe {
                statbuf.write(st);
            }
            0
        }
        Err(errno) => {
            set_bionic_errno(errno as c_int);
            -1
        }
    }
}

/// Jailed Bionic `fstat(fd, statbuf)`.
pub extern "C" fn bionic_fstat(fd: c_int, statbuf: *mut LinuxAarch64Stat) -> c_int {
    if statbuf.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    let res = with_active_runtime(|rt| rt.syscalls().sys_fstat(fd)).unwrap_or(Err(LINUX_EACCES));
    match res {
        Ok(st) => {
            // SAFETY: `statbuf` verified non-null.
            unsafe {
                statbuf.write(st);
            }
            0
        }
        Err(errno) => {
            set_bionic_errno(errno as c_int);
            -1
        }
    }
}

/// Jailed Bionic `unlink(pathname)`.
pub extern "C" fn bionic_unlink(pathname: *const c_char) -> c_int {
    if pathname.is_null() {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    }
    // SAFETY: `pathname` verified non-null.
    let Ok(path) = (unsafe { CStr::from_ptr(pathname).to_str() }) else {
        set_bionic_errno(LINUX_EINVAL as c_int);
        return -1;
    };
    let rc =
        with_active_runtime(|rt| rt.syscalls().sys_unlink_path(path)).unwrap_or(-LINUX_EACCES);
    syscall_rc_to_c(rc)
}

/// Bionic `syscall(number, a0..a5)` trampoline dispatching through `SyscallTable`.
pub extern "C" fn bionic_syscall(
    nr: c_long,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
) -> c_long {
    let rc = with_active_runtime(|rt| {
        // SAFETY: Caller passes valid Linux syscall register arguments.
        unsafe { rt.syscalls().dispatch(nr as u64, [a0, a1, a2, a3, a4, a5]) }
    })
    .unwrap_or(-LINUX_EACCES);
    if rc < 0 {
        set_bionic_errno((-rc) as c_int);
        -1
    } else {
        rc as c_long
    }
}

// ============================================================================
// libm.so trampolines
// ============================================================================

extern "C" fn m_sin(x: c_double) -> c_double { x.sin() }
extern "C" fn m_cos(x: c_double) -> c_double { x.cos() }
extern "C" fn m_tan(x: c_double) -> c_double { x.tan() }
extern "C" fn m_sqrt(x: c_double) -> c_double { x.sqrt() }
extern "C" fn m_pow(x: c_double, y: c_double) -> c_double { x.powf(y) }
extern "C" fn m_floor(x: c_double) -> c_double { x.floor() }
extern "C" fn m_ceil(x: c_double) -> c_double { x.ceil() }
extern "C" fn m_fabs(x: c_double) -> c_double { x.abs() }
extern "C" fn m_atan2(y: c_double, x: c_double) -> c_double { y.atan2(x) }
extern "C" fn m_exp(x: c_double) -> c_double { x.exp() }
extern "C" fn m_log(x: c_double) -> c_double { x.ln() }
extern "C" fn m_sinf(x: c_float) -> c_float { x.sin() }
extern "C" fn m_cosf(x: c_float) -> c_float { x.cos() }
extern "C" fn m_sqrtf(x: c_float) -> c_float { x.sqrt() }
extern "C" fn m_powf(x: c_float, y: c_float) -> c_float { x.powf(y) }
extern "C" fn m_floorf(x: c_float) -> c_float { x.floor() }
extern "C" fn m_ceilf(x: c_float) -> c_float { x.ceil() }
extern "C" fn m_fabsf(x: c_float) -> c_float { x.abs() }

// ============================================================================
// libdl.so trampolines
// ============================================================================

extern "C" fn dl_open(filename: *const c_char, _flags: c_int) -> *mut c_void {
    if filename.is_null() {
        return 1usize as *mut c_void;
    }
    // SAFETY: `filename` verified non-null.
    let Ok(name) = (unsafe { CStr::from_ptr(filename).to_str() }) else {
        return std::ptr::null_mut();
    };
    with_active_runtime(|rt| rt.library_handle_for_dlopen(name)).unwrap_or(std::ptr::null_mut())
}

extern "C" fn dl_sym(_handle: *mut c_void, symbol: *const c_char) -> *mut c_void {
    if symbol.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: `symbol` verified non-null.
    let Ok(sym) = (unsafe { CStr::from_ptr(symbol).to_str() }) else {
        return std::ptr::null_mut();
    };
    with_active_runtime(|rt| rt.resolve_symbol(None, sym))
        .flatten()
        .map(|addr| addr as *mut c_void)
        .unwrap_or(std::ptr::null_mut())
}

extern "C" fn dl_close(_handle: *mut c_void) -> c_int {
    0
}

extern "C" fn dl_error() -> *const c_char {
    std::ptr::null()
}

// ============================================================================
// libz.so / libandroid.so / libEGL.so / libGLESv2.so ABI shims
// ============================================================================

static ZLIB_VERSION_CSTR: &[u8] = b"1.3.1-zydra\0";
static GL_VENDOR_CSTR: &[u8] = b"Zydra\0";
static GL_RENDERER_CSTR: &[u8] = b"Zydra Pure-Rust GLESv2 (wgpu/Metal)\0";
static GL_VERSION_CSTR: &[u8] = b"OpenGL ES 3.0 Zydra\0";

extern "C" fn z_zlib_version() -> *const c_char {
    ZLIB_VERSION_CSTR.as_ptr().cast::<c_char>()
}

extern "C" fn z_compress_bound(source_len: libc::c_ulong) -> libc::c_ulong {
    source_len + (source_len >> 12) + (source_len >> 14) + (source_len >> 25) + 13
}

extern "C" fn z_adler32(adler: libc::c_ulong, buf: *const u8, len: c_uint) -> libc::c_ulong {
    if buf.is_null() {
        return 1;
    }
    const MOD_ADLER: u32 = 65521;
    let mut s1 = (adler & 0xffff) as u32;
    let mut s2 = ((adler >> 16) & 0xffff) as u32;
    // SAFETY: `buf` non-null and valid for `len` bytes per zlib ABI.
    let slice = unsafe { std::slice::from_raw_parts(buf, len as usize) };
    for &b in slice {
        s1 = (s1 + u32::from(b)) % MOD_ADLER;
        s2 = (s2 + s1) % MOD_ADLER;
    }
    u64::from((s2 << 16) | s1) as libc::c_ulong
}

extern "C" fn android_asset_manager_from_java(_env: *mut c_void, _mgr: *mut c_void) -> *mut c_void {
    0x1000usize as *mut c_void
}

extern "C" fn android_native_window_from_surface(
    _env: *mut c_void,
    _surface: *mut c_void,
) -> *mut c_void {
    0x2000usize as *mut c_void
}

extern "C" fn android_native_window_get_width(_win: *mut c_void) -> i32 {
    with_active_runtime(|rt| rt.identity().screen_width as i32).unwrap_or(1080)
}

extern "C" fn android_native_window_get_height(_win: *mut c_void) -> i32 {
    with_active_runtime(|rt| rt.identity().screen_height as i32).unwrap_or(2400)
}

extern "C" fn android_native_window_release(_win: *mut c_void) {}

extern "C" fn egl_get_display(_display_id: *mut c_void) -> *mut c_void {
    0x3000usize as *mut c_void
}

extern "C" fn egl_initialize(_dpy: *mut c_void, major: *mut i32, minor: *mut i32) -> c_uint {
    // SAFETY: Output pointers guarded for null.
    unsafe {
        if !major.is_null() {
            *major = 1;
        }
        if !minor.is_null() {
            *minor = 5;
        }
    }
    1 // EGL_TRUE
}

extern "C" fn egl_choose_config(
    _dpy: *mut c_void,
    _attrib: *const i32,
    configs: *mut *mut c_void,
    config_size: i32,
    num_config: *mut i32,
) -> c_uint {
    // SAFETY: Output pointers guarded for null.
    unsafe {
        if !configs.is_null() && config_size > 0 {
            *configs = 0x3001usize as *mut c_void;
        }
        if !num_config.is_null() {
            *num_config = 1;
        }
    }
    1
}

extern "C" fn egl_create_context(
    _dpy: *mut c_void,
    _cfg: *mut c_void,
    _share: *mut c_void,
    _attrib: *const i32,
) -> *mut c_void {
    0x3002usize as *mut c_void
}

extern "C" fn egl_create_window_surface(
    _dpy: *mut c_void,
    _cfg: *mut c_void,
    _win: *mut c_void,
    _attrib: *const i32,
) -> *mut c_void {
    0x3003usize as *mut c_void
}

extern "C" fn egl_make_current(
    _dpy: *mut c_void,
    _draw: *mut c_void,
    _read: *mut c_void,
    _ctx: *mut c_void,
) -> c_uint {
    1
}

extern "C" fn egl_swap_buffers(_dpy: *mut c_void, _surface: *mut c_void) -> c_uint {
    1
}

extern "C" fn egl_get_error() -> i32 {
    0x3000 // EGL_SUCCESS
}

extern "C" fn egl_terminate(_dpy: *mut c_void) -> c_uint {
    1
}

extern "C" fn gles_get_string(name: c_uint) -> *const u8 {
    match name {
        0x1F00 => GL_VENDOR_CSTR.as_ptr(),   // GL_VENDOR
        0x1F01 => GL_RENDERER_CSTR.as_ptr(), // GL_RENDERER
        0x1F02 => GL_VERSION_CSTR.as_ptr(),  // GL_VERSION
        _ => b"\0".as_ptr(),
    }
}

extern "C" fn gles_get_error() -> c_uint {
    0 // GL_NO_ERROR
}

extern "C" fn gles_viewport(_x: i32, _y: i32, _w: i32, _h: i32) {}
extern "C" fn gles_clear_color(_r: f32, _g: f32, _b: f32, _a: f32) {}
extern "C" fn gles_clear(_mask: c_uint) {}
extern "C" fn gles_flush() {}
extern "C" fn gles_finish() {}
extern "C" fn gles_create_shader(_shader_type: c_uint) -> c_uint { 1 }
extern "C" fn gles_create_program() -> c_uint { 1 }
extern "C" fn gles_use_program(_program: c_uint) {}
extern "C" fn gles_draw_arrays(_mode: c_uint, _first: i32, _count: i32) {}

/// Populate the complete default Bionic & Android NDK system library symbol table.
pub(crate) fn build_default_symbol_tables(
) -> (HashMap<String, HashMap<String, usize>>, HashMap<String, usize>) {
    let mut libs: HashMap<String, HashMap<String, usize>> = HashMap::new();
    let mut global: HashMap<String, usize> = HashMap::new();

    let mut reg = |soname: &str, entries: &[(&str, usize)]| {
        let lib_map = libs.entry(soname.to_string()).or_default();
        for &(name, addr) in entries {
            lib_map.insert(name.to_string(), addr);
            global.entry(name.to_string()).or_insert(addr);
        }
    };

    reg(
        "libc.so",
        &[
            ("__errno", bionic_errno as usize),
            ("getpid", bionic_getpid as usize),
            ("getuid", bionic_getuid as usize),
            ("geteuid", bionic_getuid as usize),
            ("gettid", bionic_getpid as usize),
            ("clock_gettime", bionic_clock_gettime as usize),
            ("sysconf", bionic_sysconf as usize),
            (
                "android_get_device_api_level",
                bionic_android_get_device_api_level as usize,
            ),
            ("__system_property_get", bionic_system_property_get as usize),
            ("open", bionic_open as usize),
            ("openat", bionic_openat as usize),
            ("close", bionic_close as usize),
            ("read", bionic_read as usize),
            ("write", bionic_write as usize),
            ("stat", bionic_stat as usize),
            ("fstat", bionic_fstat as usize),
            ("unlink", bionic_unlink as usize),
            ("syscall", bionic_syscall as usize),
            ("malloc", libc::malloc as usize),
            ("calloc", libc::calloc as usize),
            ("realloc", libc::realloc as usize),
            ("free", libc::free as usize),
            ("memcpy", libc::memcpy as usize),
            ("memmove", libc::memmove as usize),
            ("memset", libc::memset as usize),
            ("memcmp", libc::memcmp as usize),
            ("strlen", libc::strlen as usize),
            ("strcmp", libc::strcmp as usize),
            ("strncmp", libc::strncmp as usize),
            ("strncpy", libc::strncpy as usize),
        ],
    );

    reg(
        "libm.so",
        &[
            ("sin", m_sin as usize),
            ("cos", m_cos as usize),
            ("tan", m_tan as usize),
            ("sqrt", m_sqrt as usize),
            ("pow", m_pow as usize),
            ("floor", m_floor as usize),
            ("ceil", m_ceil as usize),
            ("fabs", m_fabs as usize),
            ("atan2", m_atan2 as usize),
            ("exp", m_exp as usize),
            ("log", m_log as usize),
            ("sinf", m_sinf as usize),
            ("cosf", m_cosf as usize),
            ("sqrtf", m_sqrtf as usize),
            ("powf", m_powf as usize),
            ("floorf", m_floorf as usize),
            ("ceilf", m_ceilf as usize),
            ("fabsf", m_fabsf as usize),
        ],
    );

    reg(
        "libdl.so",
        &[
            ("dlopen", dl_open as usize),
            ("dlsym", dl_sym as usize),
            ("dlclose", dl_close as usize),
            ("dlerror", dl_error as usize),
        ],
    );

    reg(
        "liblog.so",
        &[
            ("__android_log_write", bionic_android_log_write as usize),
            ("__android_log_print", bionic_android_log_print as usize),
            ("__android_log_assert", bionic_android_log_assert as usize),
            (
                "__android_log_is_loggable",
                bionic_android_log_is_loggable as usize,
            ),
        ],
    );

    reg(
        "libz.so",
        &[
            ("zlibVersion", z_zlib_version as usize),
            ("compressBound", z_compress_bound as usize),
            ("adler32", z_adler32 as usize),
        ],
    );

    reg(
        "libandroid.so",
        &[
            (
                "AAssetManager_fromJava",
                android_asset_manager_from_java as usize,
            ),
            (
                "ANativeWindow_fromSurface",
                android_native_window_from_surface as usize,
            ),
            (
                "ANativeWindow_getWidth",
                android_native_window_get_width as usize,
            ),
            (
                "ANativeWindow_getHeight",
                android_native_window_get_height as usize,
            ),
            (
                "ANativeWindow_release",
                android_native_window_release as usize,
            ),
        ],
    );

    reg(
        "libEGL.so",
        &[
            ("eglGetDisplay", egl_get_display as usize),
            ("eglInitialize", egl_initialize as usize),
            ("eglChooseConfig", egl_choose_config as usize),
            ("eglCreateContext", egl_create_context as usize),
            ("eglCreateWindowSurface", egl_create_window_surface as usize),
            ("eglMakeCurrent", egl_make_current as usize),
            ("eglSwapBuffers", egl_swap_buffers as usize),
            ("eglGetError", egl_get_error as usize),
            ("eglTerminate", egl_terminate as usize),
        ],
    );

    reg(
        "libGLESv2.so",
        &[
            ("glGetString", gles_get_string as usize),
            ("glGetError", gles_get_error as usize),
            ("glViewport", gles_viewport as usize),
            ("glClearColor", gles_clear_color as usize),
            ("glClear", gles_clear as usize),
            ("glFlush", gles_flush as usize),
            ("glFinish", gles_finish as usize),
            ("glCreateShader", gles_create_shader as usize),
            ("glCreateProgram", gles_create_program as usize),
            ("glUseProgram", gles_use_program as usize),
            ("glDrawArrays", gles_draw_arrays as usize),
        ],
    );

    (libs, global)
}

impl BionicRuntime {
    pub(crate) fn library_handle_for_dlopen(&self, soname: &str) -> *mut c_void {
        if let Some(idx) = self.registered_libraries().iter().position(|lib| lib == soname) {
            (idx + 2) as *mut c_void
        } else {
            std::ptr::null_mut()
        }
    }
}
