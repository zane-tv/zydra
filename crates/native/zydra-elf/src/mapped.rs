//! RAII page-aligned memory mapping for loaded ARM64 ELF images.

use std::ptr::NonNull;
use zydra_types::{ZydraError, ZydraResult};

/// ELF `PT_LOAD` protection bits (`PF_X`, `PF_W`, `PF_R`).
pub const PF_X: u32 = 0x1;
pub const PF_W: u32 = 0x2;
pub const PF_R: u32 = 0x4;

/// Protection descriptor for a single `PT_LOAD` segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentProtection {
    pub vaddr: u64,
    pub memsz: u64,
    pub flags: u32,
}

/// Query the host virtual memory page size (16 KiB on Apple Silicon macOS, 4 KiB on Linux).
pub fn host_page_size() -> usize {
    // SAFETY: `sysconf(_SC_PAGESIZE)` is thread-safe and has no preconditions.
    let raw = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if raw > 0 {
        raw as usize
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        16_384
    } else {
        4_096
    }
}

/// Align `value` down to a power-of-two `align`.
#[inline]
pub const fn align_down(value: u64, align: u64) -> u64 {
    value & !(align - 1)
}

/// Align `value` up to a power-of-two `align`, returning `None` on overflow.
#[inline]
pub const fn align_up(value: u64, align: u64) -> Option<u64> {
    match value.checked_add(align - 1) {
        Some(sum) => Some(sum & !(align - 1)),
        None => None,
    }
}

/// Owned contiguous `mmap`ped region for an ELF shared library.
///
/// Automatically calls `munmap` on `Drop` so unloaded libraries never leak virtual memory.
#[derive(Debug)]
pub struct MappedRegion {
    base: NonNull<u8>,
    size: usize,
    min_vaddr: u64,
    page_size: usize,
    exec_protected: bool,
}

// SAFETY: `MappedRegion` uniquely owns its anonymous `mmap` allocation and exposes mutable
// access only through `&mut self`.
unsafe impl Send for MappedRegion {}
// SAFETY: Shared references only allow read-only inspection of mapped bytes and metadata.
unsafe impl Sync for MappedRegion {}

impl MappedRegion {
    /// Allocate a zero-initialized read-write anonymous `mmap` covering `[min_vaddr, min_vaddr + size)`.
    pub fn allocate(min_vaddr: u64, size: usize, page_size: usize) -> ZydraResult<Self> {
        if size == 0 {
            return Err(ZydraError::Format("ELF mapped image size is zero".into()));
        }
        if !page_size.is_power_of_two() {
            return Err(ZydraError::Internal(format!(
                "invalid host page size: {page_size}"
            )));
        }

        // SAFETY: Anonymous private mapping with `null` address hint lets the kernel choose a
        // valid page-aligned address; result is checked against `MAP_FAILED` and non-null.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };

        if ptr == libc::MAP_FAILED || ptr.is_null() {
            let err = std::io::Error::last_os_error();
            return Err(ZydraError::Runtime(format!(
                "mmap failed for {size} bytes: {err}"
            )));
        }

        let base = NonNull::new(ptr.cast::<u8>()).ok_or_else(|| {
            ZydraError::Runtime("mmap returned null pointer".into())
        })?;

        Ok(Self {
            base,
            size,
            min_vaddr,
            page_size,
            exec_protected: false,
        })
    }

    /// Host base address of the mapped image.
    #[inline]
    pub fn base_addr(&self) -> usize {
        self.base.as_ptr() as usize
    }

    /// Mapped size in bytes (always a multiple of host page size).
    #[inline]
    pub fn size(&self) -> usize {
        self.size
    }

    /// Minimum page-aligned ELF virtual address mapped at `base_addr()`.
    #[inline]
    pub fn min_vaddr(&self) -> u64 {
        self.min_vaddr
    }

    /// Relocation load bias `B` such that `host_addr = load_bias.wrapping_add(vaddr)`.
    #[inline]
    pub fn load_bias(&self) -> u64 {
        (self.base.as_ptr() as u64).wrapping_sub(self.min_vaddr)
    }

    /// Whether executable pages were successfully transitioned to `PROT_EXEC`.
    #[inline]
    pub fn exec_protected(&self) -> bool {
        self.exec_protected
    }

    /// Convert an ELF virtual address and byte length into a validated offset inside this region.
    pub fn vaddr_to_offset(&self, vaddr: u64, len: usize) -> ZydraResult<usize> {
        let rel = vaddr.checked_sub(self.min_vaddr).ok_or_else(|| {
            ZydraError::Format(format!(
                "ELF virtual address 0x{vaddr:x} precedes mapping base 0x{:x}",
                self.min_vaddr
            ))
        })?;
        let offset = usize::try_from(rel).map_err(|_| {
            ZydraError::Format(format!("ELF offset 0x{rel:x} exceeds host pointer width"))
        })?;
        let end = offset.checked_add(len).ok_or_else(|| {
            ZydraError::Format(format!(
                "ELF range overflow at vaddr 0x{vaddr:x} len {len}"
            ))
        })?;
        if end > self.size {
            return Err(ZydraError::Format(format!(
                "ELF range [0x{vaddr:x}..0x{:x}] exceeds mapped size 0x{:x}",
                vaddr.saturating_add(len as u64),
                self.size
            )));
        }
        Ok(offset)
    }

    /// Copy bytes into the mapped region at the specified ELF virtual address.
    pub fn write_bytes(&mut self, vaddr: u64, data: &[u8]) -> ZydraResult<()> {
        if data.is_empty() {
            return Ok(());
        }
        let offset = self.vaddr_to_offset(vaddr, data.len())?;
        // SAFETY: `vaddr_to_offset` verified `[offset..offset + data.len()]` is strictly inside
        // the uniquely owned `mmap` region and writable prior to `apply_protections`.
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.base.as_ptr().add(offset),
                data.len(),
            );
        }
        Ok(())
    }

    /// Write a little-endian `u64` (used for AArch64 64-bit relocations).
    pub fn write_u64_le(&mut self, vaddr: u64, value: u64) -> ZydraResult<()> {
        self.write_bytes(vaddr, &value.to_le_bytes())
    }

    /// Read a slice of bytes from the mapped region at the specified ELF virtual address.
    pub fn read_bytes(&self, vaddr: u64, len: usize) -> ZydraResult<&[u8]> {
        let offset = self.vaddr_to_offset(vaddr, len)?;
        // SAFETY: `vaddr_to_offset` verified `[offset..offset + len]` is strictly within the
        // live `mmap` region; lifetime is tied to `&self`.
        Ok(unsafe { std::slice::from_raw_parts(self.base.as_ptr().add(offset), len) })
    }

    /// Read a little-endian `u64` from the mapped region.
    pub fn read_u64_le(&self, vaddr: u64) -> ZydraResult<u64> {
        let bytes = self.read_bytes(vaddr, 8)?;
        let arr: [u8; 8] = bytes
            .try_into()
            .map_err(|_| ZydraError::Internal("expected 8 bytes".into()))?;
        Ok(u64::from_le_bytes(arr))
    }

    /// Apply per-page `mprotect` permissions derived from all `PT_LOAD` segments.
    ///
    /// On hosts with 16 KiB pages (Apple Silicon), two 4 KiB-aligned ELF segments can share a
    /// single host page. Merging flags per host page prevents clobbering adjacent segment
    /// permissions, while respecting W^X policy if the kernel forbids simultaneous `PROT_WRITE | PROT_EXEC`.
    pub fn apply_protections(&mut self, segments: &[SegmentProtection]) -> ZydraResult<bool> {
        let page_size = self.page_size;
        let num_pages = self.size / page_size;
        let mut page_flags = vec![0u32; num_pages];

        for seg in segments {
            if seg.memsz == 0 {
                continue;
            }
            let seg_start = align_down(seg.vaddr, page_size as u64);
            let seg_end = align_up(seg.vaddr.saturating_add(seg.memsz), page_size as u64)
                .ok_or_else(|| ZydraError::Format("segment end alignment overflow".into()))?;
            let first_page = ((seg_start.saturating_sub(self.min_vaddr)) as usize) / page_size;
            let last_page = (((seg_end.saturating_sub(self.min_vaddr)) as usize) / page_size)
                .min(num_pages);
            for slot in &mut page_flags[first_page..last_page] {
                *slot |= seg.flags & (PF_R | PF_W | PF_X);
            }
        }

        let mut any_exec_requested = false;
        let mut all_exec_succeeded = true;

        let mut page_idx = 0usize;
        while page_idx < num_pages {
            let flags = page_flags[page_idx];
            let mut run_end = page_idx + 1;
            while run_end < num_pages && page_flags[run_end] == flags {
                run_end += 1;
            }

            let run_offset = page_idx * page_size;
            let run_len = (run_end - page_idx) * page_size;
            let wants_exec = (flags & PF_X) != 0;
            let wants_write = (flags & PF_W) != 0;

            let mut prot = libc::PROT_NONE;
            if (flags & PF_R) != 0 {
                prot |= libc::PROT_READ;
            }
            if wants_write {
                prot |= libc::PROT_WRITE;
            }
            if wants_exec {
                any_exec_requested = true;
                // Enforce W^X when 4 KiB RX + RW segments overlap inside one 16 KiB host page:
                // keep readable+writable rather than requesting forbidden RWX, and note exec was deferred.
                if !wants_write {
                    prot |= libc::PROT_EXEC;
                } else {
                    all_exec_succeeded = false;
                }
            }

            // SAFETY: `run_offset` and `run_len` are page-aligned and within `[0..self.size]`.
            let rc = unsafe {
                libc::mprotect(
                    self.base.as_ptr().add(run_offset).cast::<libc::c_void>(),
                    run_len,
                    prot,
                )
            };

            if rc != 0 {
                let err = std::io::Error::last_os_error();
                if (prot & libc::PROT_EXEC) != 0 {
                    // Under strict Hardened Runtime policies without JIT entitlements, `PROT_EXEC`
                    // on anonymous pages can return EACCES; fall back to non-exec protection.
                    tracing::warn!(
                        offset = run_offset,
                        len = run_len,
                        error = %err,
                        "mprotect(PROT_EXEC) rejected by host policy; falling back to non-exec"
                    );
                    all_exec_succeeded = false;
                    let fallback_prot = prot & !libc::PROT_EXEC;
                    // SAFETY: Same validated page-aligned subrange.
                    let rc2 = unsafe {
                        libc::mprotect(
                            self.base.as_ptr().add(run_offset).cast::<libc::c_void>(),
                            run_len,
                            fallback_prot,
                        )
                    };
                    if rc2 != 0 {
                        return Err(ZydraError::Runtime(format!(
                            "mprotect fallback failed at offset 0x{run_offset:x}: {}",
                            std::io::Error::last_os_error()
                        )));
                    }
                } else {
                    return Err(ZydraError::Runtime(format!(
                        "mprotect failed at offset 0x{run_offset:x}: {err}"
                    )));
                }
            }

            page_idx = run_end;
        }

        self.exec_protected = any_exec_requested && all_exec_succeeded;
        Ok(self.exec_protected)
    }
}

impl Drop for MappedRegion {
    fn drop(&mut self) {
        // SAFETY: `self.base` and `self.size` originated from `libc::mmap` and have not been unmapped.
        let rc = unsafe { libc::munmap(self.base.as_ptr().cast::<libc::c_void>(), self.size) };
        if rc != 0 {
            tracing::error!(
                base = self.base.as_ptr() as usize,
                size = self.size,
                error = %std::io::Error::last_os_error(),
                "munmap failed during MappedRegion::drop"
            );
        }
    }
}
