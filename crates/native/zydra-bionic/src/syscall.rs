//! Linux ARM64 (`aarch64`) syscall translator routed through Zydra's jailed `VirtualFs`.
//!
//! Translates Android/Linux AArch64 syscall numbers, flags (`AT_FDCWD`, `O_*`, `CLOCK_*`),
//! and `struct stat` / `struct new_utsname` layouts onto jailed macOS operations so native `.so`
//! libraries cannot escape their instance's Virtual RootFS.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use zydra_abi::VirtualFs;
use zydra_types::{LogEntry, LogLevel, ZydraError, ZydraResult};

// --- Linux ARM64 (<asm-generic/unistd.h>) syscall numbers ---
pub const SYS_UNLINKAT: u64 = 35;
pub const SYS_OPENAT: u64 = 56;
pub const SYS_CLOSE: u64 = 57;
pub const SYS_READ: u64 = 63;
pub const SYS_WRITE: u64 = 64;
pub const SYS_NEWFSTATAT: u64 = 79;
pub const SYS_FSTAT: u64 = 80;
pub const SYS_CLOCK_GETTIME: u64 = 113;
pub const SYS_UNAME: u64 = 160;
pub const SYS_GETPID: u64 = 172;
pub const SYS_GETUID: u64 = 174;
pub const SYS_GETEUID: u64 = 175;
pub const SYS_GETTID: u64 = 178;

// --- Linux AArch64 errno constants ---
pub const LINUX_EPERM: i64 = 1;
pub const LINUX_ENOENT: i64 = 2;
pub const LINUX_EIO: i64 = 5;
pub const LINUX_EBADF: i64 = 9;
pub const LINUX_EACCES: i64 = 13;
pub const LINUX_EFAULT: i64 = 14;
pub const LINUX_EEXIST: i64 = 17;
pub const LINUX_ENOTDIR: i64 = 20;
pub const LINUX_EISDIR: i64 = 21;
pub const LINUX_EINVAL: i64 = 22;
pub const LINUX_EMFILE: i64 = 24;
pub const LINUX_ENOSYS: i64 = 38;

// --- Linux AArch64 openat / fcntl constants ---
pub const LINUX_AT_FDCWD: i32 = -100;
pub const LINUX_O_ACCMODE: u32 = 0o3;
pub const LINUX_O_RDONLY: u32 = 0o0;
pub const LINUX_O_WRONLY: u32 = 0o1;
pub const LINUX_O_RDWR: u32 = 0o2;
pub const LINUX_O_CREAT: u32 = 0o100;
pub const LINUX_O_EXCL: u32 = 0o200;
pub const LINUX_O_TRUNC: u32 = 0o1000;
pub const LINUX_O_APPEND: u32 = 0o2000;

// --- Linux CLOCK_* constants ---
pub const LINUX_CLOCK_REALTIME: i32 = 0;
pub const LINUX_CLOCK_MONOTONIC: i32 = 1;
pub const LINUX_CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
pub const LINUX_CLOCK_THREAD_CPUTIME_ID: i32 = 3;
pub const LINUX_CLOCK_MONOTONIC_RAW: i32 = 4;
pub const LINUX_CLOCK_BOOTTIME: i32 = 7;

/// Linux AArch64 `struct stat` (asm-generic 64-bit ABI, 128 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinuxAarch64Stat {
    pub st_dev: u64,
    pub st_ino: u64,
    pub st_mode: u32,
    pub st_nlink: u32,
    pub st_uid: u32,
    pub st_gid: u32,
    pub st_rdev: u64,
    pub __pad1: u64,
    pub st_size: i64,
    pub st_blksize: i32,
    pub __pad2: i32,
    pub st_blocks: i64,
    pub st_atime: i64,
    pub st_atime_nsec: i64,
    pub st_mtime: i64,
    pub st_mtime_nsec: i64,
    pub st_ctime: i64,
    pub st_ctime_nsec: i64,
    pub __unused: [u32; 2],
}

/// Linux 64-bit `struct timespec`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinuxTimespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

/// Linux `struct new_utsname` (6 x 65-byte NUL-terminated strings).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinuxUtsname {
    pub sysname: [u8; 65],
    pub nodename: [u8; 65],
    pub release: [u8; 65],
    pub version: [u8; 65],
    pub machine: [u8; 65],
    pub domainname: [u8; 65],
}

impl Default for LinuxUtsname {
    fn default() -> Self {
        let mut uts = Self {
            sysname: [0; 65],
            nodename: [0; 65],
            release: [0; 65],
            version: [0; 65],
            machine: [0; 65],
            domainname: [0; 65],
        };
        write_c_field(&mut uts.sysname, "Linux");
        write_c_field(&mut uts.nodename, "localhost");
        write_c_field(&mut uts.release, "6.1.75-android14-11-zydra");
        write_c_field(&mut uts.version, "#1 SMP PREEMPT Zydra");
        write_c_field(&mut uts.machine, "aarch64");
        write_c_field(&mut uts.domainname, "(none)");
        uts
    }
}

impl LinuxUtsname {
    pub fn sysname_str(&self) -> &str {
        read_c_field(&self.sysname)
    }

    pub fn machine_str(&self) -> &str {
        read_c_field(&self.machine)
    }

    pub fn release_str(&self) -> &str {
        read_c_field(&self.release)
    }
}

fn write_c_field(dst: &mut [u8; 65], text: &str) {
    let bytes = text.as_bytes();
    let len = bytes.len().min(64);
    dst[..len].copy_from_slice(&bytes[..len]);
    dst[len] = 0;
}

fn read_c_field(src: &[u8; 65]) -> &str {
    let len = src.iter().position(|&b| b == 0).unwrap_or(src.len());
    std::str::from_utf8(&src[..len]).unwrap_or("")
}

/// Host-sensitive paths explicitly blocked from native `.so` access even before VFS lookup.
const BLOCKED_HOST_PATHS: &[&str] = &[
    "/etc/passwd",
    "/etc/shadow",
    "/etc/master.passwd",
    "/etc/sudoers",
    "/private/",
    "/Users/",
    "/Volumes/",
    "/Library/",
    "/Applications/",
    "/System/Library/",
];

/// Validate and resolve an Android path strictly inside `vfs.root_host_dir()`.
///
/// Blocks `..` path traversal, NUL bytes, host-sensitive macOS/Unix system paths, and symlinks
/// escaping the Virtual RootFS boundary.
pub fn resolve_jailed_path(vfs: &dyn VirtualFs, android_path: &str) -> ZydraResult<PathBuf> {
    if android_path.is_empty() || android_path.contains('\0') {
        return Err(ZydraError::Sandbox("invalid empty or NUL path".into()));
    }

    // Explicitly block any `..` traversal component before normalization or VFS lookup.
    for comp in Path::new(android_path).components() {
        if matches!(comp, Component::ParentDir) {
            return Err(ZydraError::Sandbox(format!(
                "path traversal blocked for `{android_path}`"
            )));
        }
    }

    // Normalize leading slashes cleanly for policy inspection.
    let normalized = if android_path.starts_with('/') {
        android_path.to_string()
    } else {
        format!("/{android_path}")
    };

    for blocked in BLOCKED_HOST_PATHS {
        if normalized == *blocked
            || (blocked.ends_with('/') && normalized.starts_with(blocked))
            || normalized.starts_with(&format!("{blocked}/"))
        {
            return Err(ZydraError::Sandbox(format!(
                "access to host path `{android_path}` denied by instance jail"
            )));
        }
    }

    let resolved = vfs.resolve_android_path(&normalized)?;
    let root = vfs.root_host_dir();

    // First verify lexical containment inside `root_host_dir()`.
    if !resolved.starts_with(root) {
        return Err(ZydraError::Sandbox(format!(
            "resolved path `{}` escapes instance rootfs `{}`",
            resolved.display(),
            root.display()
        )));
    }

    // Also verify canonical containment of the deepest existing ancestor to defeat symlink escapes.
    if let Ok(canon_root) = std::fs::canonicalize(root) {
        let mut cursor = resolved.as_path();
        loop {
            if cursor.exists() {
                let canon_target = std::fs::canonicalize(cursor).map_err(|e| {
                    ZydraError::Sandbox(format!(
                        "failed to canonicalize jailed path `{}`: {e}",
                        cursor.display()
                    ))
                })?;
                if !canon_target.starts_with(&canon_root) {
                    return Err(ZydraError::Sandbox(format!(
                        "symlink escape blocked for `{android_path}` -> `{}`",
                        canon_target.display()
                    )));
                }
                break;
            }
            match cursor.parent() {
                Some(parent) if parent != cursor => cursor = parent,
                _ => break,
            }
        }
    }

    Ok(resolved)
}

/// Translate a Linux `CLOCK_*` identifier to the corresponding macOS/Unix `libc::clockid_t`.
pub fn translate_linux_clock_id(linux_clk_id: i32) -> Option<libc::clockid_t> {
    match linux_clk_id {
        LINUX_CLOCK_REALTIME => Some(libc::CLOCK_REALTIME),
        LINUX_CLOCK_MONOTONIC => Some(libc::CLOCK_MONOTONIC),
        LINUX_CLOCK_PROCESS_CPUTIME_ID => Some(libc::CLOCK_PROCESS_CPUTIME_ID),
        LINUX_CLOCK_THREAD_CPUTIME_ID => Some(libc::CLOCK_THREAD_CPUTIME_ID),
        LINUX_CLOCK_MONOTONIC_RAW => Some(libc::CLOCK_MONOTONIC_RAW),
        #[cfg(target_os = "macos")]
        LINUX_CLOCK_BOOTTIME => Some(libc::CLOCK_UPTIME_RAW),
        #[cfg(not(target_os = "macos"))]
        LINUX_CLOCK_BOOTTIME => Some(libc::CLOCK_MONOTONIC),
        _ => None,
    }
}

fn io_error_to_linux_errno(err: &std::io::Error) -> i64 {
    match err.kind() {
        std::io::ErrorKind::NotFound => LINUX_ENOENT,
        std::io::ErrorKind::PermissionDenied => LINUX_EACCES,
        std::io::ErrorKind::AlreadyExists => LINUX_EEXIST,
        std::io::ErrorKind::InvalidInput => LINUX_EINVAL,
        _ => match err.raw_os_error() {
            Some(libc::ENOENT) => LINUX_ENOENT,
            Some(libc::EACCES) => LINUX_EACCES,
            Some(libc::EPERM) => LINUX_EPERM,
            Some(libc::EEXIST) => LINUX_EEXIST,
            Some(libc::EISDIR) => LINUX_EISDIR,
            Some(libc::ENOTDIR) => LINUX_ENOTDIR,
            Some(libc::EBADF) => LINUX_EBADF,
            Some(libc::EINVAL) => LINUX_EINVAL,
            _ => LINUX_EIO,
        },
    }
}

fn metadata_to_linux_stat(meta: &std::fs::Metadata) -> LinuxAarch64Stat {
    LinuxAarch64Stat {
        st_dev: meta.dev(),
        st_ino: meta.ino(),
        st_mode: meta.mode(),
        st_nlink: meta.nlink() as u32,
        st_uid: meta.uid(),
        st_gid: meta.gid(),
        st_rdev: meta.rdev(),
        __pad1: 0,
        st_size: meta.size() as i64,
        st_blksize: meta.blksize() as i32,
        __pad2: 0,
        st_blocks: meta.blocks() as i64,
        st_atime: meta.atime(),
        st_atime_nsec: meta.atime_nsec(),
        st_mtime: meta.mtime(),
        st_mtime_nsec: meta.mtime_nsec(),
        st_ctime: meta.ctime(),
        st_ctime_nsec: meta.ctime_nsec(),
        __unused: [0, 0],
    }
}

struct OpenVirtualFile {
    file: File,
    android_path: String,
}

struct FdTable {
    next_fd: i32,
    max_open_fds: usize,
    entries: HashMap<i32, OpenVirtualFile>,
}

impl FdTable {
    fn new(max_open_fds: usize) -> Self {
        Self {
            next_fd: 100,
            max_open_fds,
            entries: HashMap::new(),
        }
    }

    fn insert(&mut self, file: File, android_path: String) -> Result<i32, i64> {
        if self.entries.len() >= self.max_open_fds {
            return Err(LINUX_EMFILE);
        }
        let fd = self.next_fd;
        self.next_fd = self.next_fd.checked_add(1).unwrap_or(100);
        self.entries
            .insert(fd, OpenVirtualFile { file, android_path });
        Ok(fd)
    }
}

/// Callback used by `SyscallTable` to forward stdout/stderr writes into the shared log ring buffer.
pub type LogSinkFn = Arc<dyn Fn(LogEntry) + Send + Sync>;

/// Linux ARM64 syscall translator enforcing `VirtualFs` path jailing.
pub struct SyscallTable {
    vfs: Option<Arc<dyn VirtualFs>>,
    log_sink: Option<LogSinkFn>,
    fds: Mutex<FdTable>,
    pid: u32,
    uid: u32,
}

impl SyscallTable {
    pub fn new(
        vfs: Option<Arc<dyn VirtualFs>>,
        log_sink: Option<LogSinkFn>,
        pid: u32,
        uid: u32,
    ) -> Self {
        Self {
            vfs,
            log_sink,
            fds: Mutex::new(FdTable::new(1024)),
            pid,
            uid,
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }

    pub fn open_fd_count(&self) -> usize {
        self.fds.lock().entries.len()
    }

    fn resolve_relative_to_dirfd(&self, dirfd: i32, path: &str) -> Result<String, i64> {
        if path.starts_with('/') || dirfd == LINUX_AT_FDCWD || dirfd == libc::AT_FDCWD {
            return Ok(path.to_string());
        }
        let table = self.fds.lock();
        let base = table.entries.get(&dirfd).ok_or(LINUX_EBADF)?;
        let joined = format!("{}/{}", base.android_path.trim_end_matches('/'), path);
        Ok(joined)
    }

    /// Jailed `openat` syscall (`SYS_OPENAT = 56`). Returns virtual FD (`>= 0`) or negative Linux errno.
    pub fn sys_openat(&self, dirfd: i32, path: &str, flags: u32, _mode: u32) -> i64 {
        let Some(vfs) = &self.vfs else {
            return -LINUX_EACCES;
        };

        let full_android_path = match self.resolve_relative_to_dirfd(dirfd, path) {
            Ok(p) => p,
            Err(errno) => return -errno,
        };

        let host_path = match resolve_jailed_path(vfs.as_ref(), &full_android_path) {
            Ok(p) => p,
            Err(ZydraError::Sandbox(msg)) => {
                tracing::warn!(path, reason = %msg, "blocked jailed openat syscall");
                return -LINUX_EACCES;
            }
            Err(_) => return -LINUX_ENOENT,
        };

        let acc = flags & LINUX_O_ACCMODE;
        let read = acc == LINUX_O_RDONLY || acc == LINUX_O_RDWR;
        let write = acc == LINUX_O_WRONLY || acc == LINUX_O_RDWR;
        let create = (flags & LINUX_O_CREAT) != 0;
        let create_new = create && (flags & LINUX_O_EXCL) != 0;
        let truncate = (flags & LINUX_O_TRUNC) != 0;
        let append = (flags & LINUX_O_APPEND) != 0;

        let mut opts = OpenOptions::new();
        opts.read(read)
            .write(write)
            .truncate(truncate)
            .append(append);
        if create_new {
            opts.create_new(true);
        } else {
            opts.create(create);
        }

        let file = match opts.open(&host_path) {
            Ok(f) => f,
            Err(err) => return -io_error_to_linux_errno(&err),
        };

        let mut table = self.fds.lock();
        match table.insert(file, full_android_path) {
            Ok(fd) => fd as i64,
            Err(errno) => -errno,
        }
    }

    /// Close a virtual FD (`SYS_CLOSE = 57`).
    pub fn sys_close(&self, fd: i32) -> i64 {
        if fd <= 2 {
            return 0;
        }
        let mut table = self.fds.lock();
        if table.entries.remove(&fd).is_some() {
            0
        } else {
            -LINUX_EBADF
        }
    }

    /// Read from a virtual FD (`SYS_READ = 63`).
    pub fn sys_read(&self, fd: i32, dst: &mut [u8]) -> i64 {
        let mut table = self.fds.lock();
        let Some(entry) = table.entries.get_mut(&fd) else {
            return -LINUX_EBADF;
        };
        match entry.file.read(dst) {
            Ok(n) => n as i64,
            Err(err) => -io_error_to_linux_errno(&err),
        }
    }

    /// Write to a virtual FD (`SYS_WRITE = 64`), routing stdout/stderr into the log sink.
    pub fn sys_write(&self, fd: i32, data: &[u8]) -> i64 {
        if fd == 1 || fd == 2 {
            if let Some(sink) = &self.log_sink {
                let message = String::from_utf8_lossy(data).trim_end().to_string();
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                sink(LogEntry {
                    timestamp_ms: now_ms,
                    level: if fd == 2 {
                        LogLevel::Warn
                    } else {
                        LogLevel::Info
                    },
                    tag: if fd == 2 {
                        "stderr".into()
                    } else {
                        "stdout".into()
                    },
                    pid: self.pid,
                    tid: self.pid,
                    message,
                });
            }
            return data.len() as i64;
        }

        let mut table = self.fds.lock();
        let Some(entry) = table.entries.get_mut(&fd) else {
            return -LINUX_EBADF;
        };
        match entry.file.write(data) {
            Ok(n) => n as i64,
            Err(err) => -io_error_to_linux_errno(&err),
        }
    }

    /// Query file metadata for an open virtual FD (`SYS_FSTAT = 80`).
    pub fn sys_fstat(&self, fd: i32) -> Result<LinuxAarch64Stat, i64> {
        let table = self.fds.lock();
        let entry = table.entries.get(&fd).ok_or(LINUX_EBADF)?;
        let meta = entry
            .file
            .metadata()
            .map_err(|e| io_error_to_linux_errno(&e))?;
        Ok(metadata_to_linux_stat(&meta))
    }

    /// Jailed path `stat` helper (`SYS_NEWFSTATAT = 79` / `stat`).
    pub fn sys_stat_path(&self, android_path: &str) -> Result<LinuxAarch64Stat, i64> {
        let Some(vfs) = &self.vfs else {
            return Err(LINUX_EACCES);
        };
        let host_path = resolve_jailed_path(vfs.as_ref(), android_path).map_err(|e| match e {
            ZydraError::Sandbox(_) => LINUX_EACCES,
            _ => LINUX_ENOENT,
        })?;
        let meta = std::fs::metadata(&host_path).map_err(|e| io_error_to_linux_errno(&e))?;
        Ok(metadata_to_linux_stat(&meta))
    }

    /// Jailed path `unlink` helper (`SYS_UNLINKAT = 35` / `unlink`).
    pub fn sys_unlink_path(&self, android_path: &str) -> i64 {
        let Some(vfs) = &self.vfs else {
            return -LINUX_EACCES;
        };
        let host_path = match resolve_jailed_path(vfs.as_ref(), android_path) {
            Ok(p) => p,
            Err(ZydraError::Sandbox(_)) => return -LINUX_EACCES,
            Err(_) => return -LINUX_ENOENT,
        };
        match std::fs::remove_file(&host_path) {
            Ok(()) => 0,
            Err(err) => -io_error_to_linux_errno(&err),
        }
    }

    /// `SYS_GETPID = 172`.
    pub fn sys_getpid(&self) -> i64 {
        self.pid as i64
    }

    /// `SYS_GETUID = 174`.
    pub fn sys_getuid(&self) -> i64 {
        self.uid as i64
    }

    /// `SYS_CLOCK_GETTIME = 113`.
    pub fn sys_clock_gettime(&self, linux_clk_id: i32) -> Result<LinuxTimespec, i64> {
        let host_clk = translate_linux_clock_id(linux_clk_id).ok_or(LINUX_EINVAL)?;
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `ts` is a valid stack-allocated `libc::timespec`.
        let rc = unsafe { libc::clock_gettime(host_clk, &mut ts) };
        if rc != 0 {
            return Err(LINUX_EINVAL);
        }
        Ok(LinuxTimespec {
            tv_sec: ts.tv_sec as i64,
            tv_nsec: ts.tv_nsec as i64,
        })
    }

    /// `SYS_UNAME = 160`.
    pub fn sys_uname(&self) -> LinuxUtsname {
        LinuxUtsname::default()
    }

    /// Raw Linux ARM64 register-ABI syscall dispatcher (`x8 = syscall_nr`, `x0..x5 = args`).
    ///
    /// # Safety
    /// Any pointer arguments embedded in `args` (such as pathname, read/write buffers, `statbuf`,
    /// `timespec`, or `utsname`) must be valid for the duration of the syscall.
    pub unsafe fn dispatch(&self, syscall_nr: u64, args: [u64; 6]) -> i64 {
        match syscall_nr {
            SYS_OPENAT => {
                let dirfd = args[0] as i32;
                let path_ptr = args[1] as *const libc::c_char;
                if path_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                let Ok(path) = CStr::from_ptr(path_ptr).to_str() else {
                    return -LINUX_EINVAL;
                };
                self.sys_openat(dirfd, path, args[2] as u32, args[3] as u32)
            }
            SYS_CLOSE => self.sys_close(args[0] as i32),
            SYS_READ => {
                let fd = args[0] as i32;
                let buf_ptr = args[1] as *mut u8;
                let count = args[2] as usize;
                if count == 0 {
                    return 0;
                }
                if buf_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                let slice = std::slice::from_raw_parts_mut(buf_ptr, count);
                self.sys_read(fd, slice)
            }
            SYS_WRITE => {
                let fd = args[0] as i32;
                let buf_ptr = args[1] as *const u8;
                let count = args[2] as usize;
                if count == 0 {
                    return 0;
                }
                if buf_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                let slice = std::slice::from_raw_parts(buf_ptr, count);
                self.sys_write(fd, slice)
            }
            SYS_FSTAT => {
                let fd = args[0] as i32;
                let stat_ptr = args[1] as *mut LinuxAarch64Stat;
                if stat_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                match self.sys_fstat(fd) {
                    Ok(st) => {
                        stat_ptr.write(st);
                        0
                    }
                    Err(errno) => -errno,
                }
            }
            SYS_NEWFSTATAT => {
                let dirfd = args[0] as i32;
                let path_ptr = args[1] as *const libc::c_char;
                let stat_ptr = args[2] as *mut LinuxAarch64Stat;
                if path_ptr.is_null() || stat_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                let Ok(path) = CStr::from_ptr(path_ptr).to_str() else {
                    return -LINUX_EINVAL;
                };
                let full_path = match self.resolve_relative_to_dirfd(dirfd, path) {
                    Ok(p) => p,
                    Err(errno) => return -errno,
                };
                match self.sys_stat_path(&full_path) {
                    Ok(st) => {
                        stat_ptr.write(st);
                        0
                    }
                    Err(errno) => -errno,
                }
            }
            SYS_UNLINKAT => {
                let dirfd = args[0] as i32;
                let path_ptr = args[1] as *const libc::c_char;
                if path_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                let Ok(path) = CStr::from_ptr(path_ptr).to_str() else {
                    return -LINUX_EINVAL;
                };
                let full_path = match self.resolve_relative_to_dirfd(dirfd, path) {
                    Ok(p) => p,
                    Err(errno) => return -errno,
                };
                self.sys_unlink_path(&full_path)
            }
            SYS_GETPID | SYS_GETTID => self.sys_getpid(),
            SYS_GETUID | SYS_GETEUID => self.sys_getuid(),
            SYS_CLOCK_GETTIME => {
                let clk_id = args[0] as i32;
                let tp_ptr = args[1] as *mut LinuxTimespec;
                if tp_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                match self.sys_clock_gettime(clk_id) {
                    Ok(ts) => {
                        tp_ptr.write(ts);
                        0
                    }
                    Err(errno) => -errno,
                }
            }
            SYS_UNAME => {
                let uts_ptr = args[0] as *mut LinuxUtsname;
                if uts_ptr.is_null() {
                    return -LINUX_EFAULT;
                }
                uts_ptr.write(self.sys_uname());
                0
            }
            _ => -LINUX_ENOSYS,
        }
    }
}
