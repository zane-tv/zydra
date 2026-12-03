//! macOS APFS Copy-on-Write (`clonefile(2)`) primitives with cross-volume copy fallback.

use std::fs;
use std::path::Path;
use zydra_types::{ZydraError, ZydraResult};

#[cfg(target_os = "macos")]
mod darwin {
    use libc::{c_char, c_int};
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    extern "C" {
        /// macOS APFS CoW `clonefile(2)` syscall.
        ///
        /// Clones regular files or entire directory trees atomically with zero data-block copy
        /// when `src` and `dst` reside on the same APFS volume.
        pub fn clonefile(src: *const c_char, dst: *const c_char, flags: u32) -> c_int;
    }

    pub enum CloneAttempt {
        ClonedCow,
        FallbackNeeded,
        Error(std::io::Error),
    }

    pub fn try_clonefile(src: &Path, dst: &Path) -> CloneAttempt {
        let Ok(c_src) = CString::new(src.as_os_str().as_bytes()) else {
            return CloneAttempt::Error(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "source path contains interior NUL byte",
            ));
        };
        let Ok(c_dst) = CString::new(dst.as_os_str().as_bytes()) else {
            return CloneAttempt::Error(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "destination path contains interior NUL byte",
            ));
        };

        // SAFETY: Both CString pointers are valid, NUL-terminated, and live for the duration
        // of the syscall. `flags = 0` requests default clonefile(2) semantics.
        let rc = unsafe { clonefile(c_src.as_ptr(), c_dst.as_ptr(), 0) };
        if rc == 0 {
            return CloneAttempt::ClonedCow;
        }

        let err = std::io::Error::last_os_error();
        match err.raw_os_error() {
            // Cross-device or non-APFS volume: fall back cleanly to recursive copy.
            Some(libc::EXDEV) | Some(libc::ENOTSUP) | Some(libc::EOPNOTSUPP) => {
                CloneAttempt::FallbackNeeded
            }
            _ => CloneAttempt::Error(err),
        }
    }
}

/// Clone a file or directory tree from `src` to `dst`, using APFS Copy-on-Write `clonefile(2)`
/// on macOS when available and falling back to a recursive copy on cross-volume / non-APFS targets.
///
/// Returns `Ok(true)` when APFS CoW was used, or `Ok(false)` when recursive copy fallback ran.
///
/// If `dst` already exists as an empty directory, it is removed first so `clonefile(2)` can
/// atomically materialize the cloned tree at `dst`. If `dst` is a non-empty directory or file,
/// returns an error to avoid accidental data loss.
pub fn clone_tree_cow(src: &Path, dst: &Path) -> ZydraResult<bool> {
    if !src.exists() {
        return Err(ZydraError::NotFound(format!(
            "source path does not exist: {}",
            src.display()
        )));
    }

    // Prevent cloning a directory into a descendant of itself.
    if let (Ok(canon_src), Some(dst_parent)) = (fs::canonicalize(src), dst.parent()) {
        if let Ok(canon_parent) = fs::canonicalize(dst_parent) {
            if canon_parent.starts_with(&canon_src) {
                return Err(ZydraError::Usage(format!(
                    "cannot clone {} into descendant {}",
                    src.display(),
                    dst.display()
                )));
            }
        }
    }

    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    if dst.exists() {
        if dst.is_dir() {
            // Only remove `dst` if it is completely empty.
            let mut entries = fs::read_dir(dst)?;
            if entries.next().is_some() {
                return Err(ZydraError::Usage(format!(
                    "destination directory is not empty: {}",
                    dst.display()
                )));
            }
            fs::remove_dir(dst)?;
        } else {
            return Err(ZydraError::Usage(format!(
                "destination already exists: {}",
                dst.display()
            )));
        }
    }

    #[cfg(target_os = "macos")]
    {
        match darwin::try_clonefile(src, dst) {
            darwin::CloneAttempt::ClonedCow => return Ok(true),
            darwin::CloneAttempt::FallbackNeeded => {
                tracing::debug!(
                    src = %src.display(),
                    dst = %dst.display(),
                    "APFS clonefile unavailable (cross-volume/non-APFS), using recursive copy fallback"
                );
            }
            darwin::CloneAttempt::Error(err) => return Err(ZydraError::Io(err)),
        }
    }

    copy_tree_recursive(src, dst)?;
    Ok(false)
}

/// Recursively copy a file, symlink, or directory tree from `src` to `dst`.
pub fn copy_tree_recursive(src: &Path, dst: &Path) -> ZydraResult<()> {
    let meta = fs::symlink_metadata(src)?;
    let ft = meta.file_type();

    if ft.is_symlink() {
        let target = fs::read_link(src)?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, dst)?;
        return Ok(());
    }

    if ft.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            copy_tree_recursive(&child_src, &child_dst)?;
        }
        return Ok(());
    }

    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)?;
    Ok(())
}

/// Sum logical file byte sizes across a directory tree (does not follow symlinks).
pub fn dir_logical_size_bytes(path: &Path) -> ZydraResult<u64> {
    let meta = fs::symlink_metadata(path)?;
    let ft = meta.file_type();
    if ft.is_symlink() {
        return Ok(meta.len());
    }
    if ft.is_file() {
        return Ok(meta.len());
    }
    let mut total: u64 = 0;
    if ft.is_dir() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            total = total.saturating_add(dir_logical_size_bytes(&entry.path())?);
        }
    }
    Ok(total)
}
