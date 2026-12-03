//! Zero-copy macOS `IOSurface` frame publisher and shared-memory fallback surface.
//!
//! On macOS, [`IoSurfacePublisher`] allocates a hardware-backed `IOSurface` via
//! `IOSurface.framework` and `CoreFoundation.framework` (BGRA8 pixel format, 16-byte
//! aligned stride) and exposes its kernel-wide `IOSurfaceID` so GPUI / Metal consumers
//! can bind the framebuffer texture with zero copies.
//!
//! When running on non-macOS platforms or when a file-backed shared-memory descriptor
//! is desired, [`ShmSurfacePublisher`] writes frames into a structured shared-memory
//! buffer file.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use zydra_types::{ZydraError, ZydraResult};

/// Standard 16-byte row alignment required by Metal & IOSurface textures.
pub const SURFACE_STRIDE_ALIGNMENT: u32 = 16;

/// Compute a 16-byte aligned row stride for 4-byte-per-pixel (`BGRA8` / `RGBA8`) surfaces.
#[inline]
pub const fn align_stride_bytes(width: u32) -> u32 {
    let raw = width.saturating_mul(4);
    let rem = raw % SURFACE_STRIDE_ALIGNMENT;
    if rem == 0 {
        raw
    } else {
        raw.saturating_add(SURFACE_STRIDE_ALIGNMENT - rem)
    }
}

#[cfg(target_os = "macos")]
mod macos_ffi {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;

    pub type CFAllocatorRef = *const c_void;
    pub type CFDictionaryRef = *const c_void;
    pub type CFNumberRef = *const c_void;
    pub type CFStringRef = *const c_void;
    pub type CFTypeRef = *const c_void;
    pub type CFIndex = isize;
    pub type CFNumberType = isize;
    pub type IOSurfaceRef = *mut c_void;
    pub type IOSurfaceID = u32;
    pub type IOSurfaceLockOptions = u32;
    pub type KernReturn = i32;

    /// `kCFNumberSInt32Type` from CoreFoundation (`CFNumber.h`).
    const K_CF_NUMBER_SINT32_TYPE: CFNumberType = 3;
    /// `'BGRA'` FourCC (`kCVPixelFormatType_32BGRA`), native Metal / GPUI format.
    const PIXEL_FORMAT_BGRA: i32 = 0x4247_5241;
    /// `kIOSurfaceLockReadOnly` from `IOSurfaceBase.h`.
    const K_IOSURFACE_LOCK_READ_ONLY: IOSurfaceLockOptions = 0x0000_0001;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFAllocatorDefault: CFAllocatorRef;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;

        fn CFNumberCreate(
            allocator: CFAllocatorRef,
            the_type: CFNumberType,
            value_ptr: *const c_void,
        ) -> CFNumberRef;

        fn CFDictionaryCreate(
            allocator: CFAllocatorRef,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;

        fn CFRelease(cf: CFTypeRef);
    }

    #[link(name = "IOSurface", kind = "framework")]
    extern "C" {
        static kIOSurfaceWidth: CFStringRef;
        static kIOSurfaceHeight: CFStringRef;
        static kIOSurfaceBytesPerElement: CFStringRef;
        static kIOSurfaceBytesPerRow: CFStringRef;
        static kIOSurfaceAllocSize: CFStringRef;
        static kIOSurfacePixelFormat: CFStringRef;

        fn IOSurfaceCreate(properties: CFDictionaryRef) -> IOSurfaceRef;
        fn IOSurfaceGetID(buffer: IOSurfaceRef) -> IOSurfaceID;
        fn IOSurfaceGetWidth(buffer: IOSurfaceRef) -> usize;
        fn IOSurfaceGetHeight(buffer: IOSurfaceRef) -> usize;
        fn IOSurfaceGetBytesPerRow(buffer: IOSurfaceRef) -> usize;
        fn IOSurfaceLock(
            buffer: IOSurfaceRef,
            options: IOSurfaceLockOptions,
            seed: *mut u32,
        ) -> KernReturn;
        fn IOSurfaceUnlock(
            buffer: IOSurfaceRef,
            options: IOSurfaceLockOptions,
            seed: *mut u32,
        ) -> KernReturn;
        fn IOSurfaceGetBaseAddress(buffer: IOSurfaceRef) -> *mut u8;
    }

    /// Safe RAII wrapper around a macOS `IOSurfaceRef`.
    ///
    /// Automatically calls `CFRelease` on drop.
    pub struct IoSurfacePublisher {
        surface: IOSurfaceRef,
        id: IOSurfaceID,
        width: u32,
        height: u32,
        bytes_per_row: u32,
    }

    // SAFETY: `IOSurfaceRef` is a CoreFoundation reference-counted kernel object handle.
    // All pixel memory access is synchronized via `&mut self` (writes) or read-only
    // `IOSurfaceLock`/`IOSurfaceUnlock` pairs.
    unsafe impl Send for IoSurfacePublisher {}
    unsafe impl Sync for IoSurfacePublisher {}

    impl Drop for IoSurfacePublisher {
        fn drop(&mut self) {
            if !self.surface.is_null() {
                // SAFETY: `self.surface` was created via `IOSurfaceCreate` with +1 retain count.
                unsafe { CFRelease(self.surface as CFTypeRef) };
                self.surface = ptr::null_mut();
            }
        }
    }

    impl std::fmt::Debug for IoSurfacePublisher {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("IoSurfacePublisher")
                .field("id", &self.id)
                .field("width", &self.width)
                .field("height", &self.height)
                .field("bytes_per_row", &self.bytes_per_row)
                .finish()
        }
    }

    fn make_cf_i32(value: i32) -> ZydraResult<CFNumberRef> {
        // SAFETY: Passing a valid pointer to stack `value` matching `K_CF_NUMBER_SINT32_TYPE`.
        let num = unsafe {
            CFNumberCreate(
                kCFAllocatorDefault,
                K_CF_NUMBER_SINT32_TYPE,
                (&value as *const i32).cast::<c_void>(),
            )
        };
        if num.is_null() {
            return Err(ZydraError::Internal(
                "CoreFoundation CFNumberCreate returned null".into(),
            ));
        }
        Ok(num)
    }

    impl IoSurfacePublisher {
        /// Allocate a new macOS `IOSurface` with `BGRA8` pixel format and 16-byte aligned rows.
        pub fn new(width: u32, height: u32) -> ZydraResult<Self> {
            if width == 0 || height == 0 {
                return Err(ZydraError::Usage(format!(
                    "IOSurface dimensions must be non-zero, got {width}x{height}"
                )));
            }
            let bytes_per_row = align_stride_bytes(width);
            let alloc_size = bytes_per_row
                .checked_mul(height)
                .ok_or_else(|| ZydraError::ResourceExhausted("IOSurface size overflow".into()))?;

            let w_i32 = i32::try_from(width)
                .map_err(|_| ZydraError::Usage("IOSurface width exceeds i32".into()))?;
            let h_i32 = i32::try_from(height)
                .map_err(|_| ZydraError::Usage("IOSurface height exceeds i32".into()))?;
            let bpr_i32 = i32::try_from(bytes_per_row)
                .map_err(|_| ZydraError::Usage("IOSurface stride exceeds i32".into()))?;
            let size_i32 = i32::try_from(alloc_size)
                .map_err(|_| ZydraError::Usage("IOSurface alloc size exceeds i32".into()))?;

            let cf_width = make_cf_i32(w_i32)?;
            let cf_height = make_cf_i32(h_i32)?;
            let cf_bpe = make_cf_i32(4)?;
            let cf_bpr = make_cf_i32(bpr_i32)?;
            let cf_size = make_cf_i32(size_i32)?;
            let cf_fmt = make_cf_i32(PIXEL_FORMAT_BGRA)?;

            let values = [cf_width, cf_height, cf_bpe, cf_bpr, cf_size, cf_fmt];

            // SAFETY: All key symbols are valid CoreFoundation constant pointers from
            // `IOSurface.framework`, and all values are valid `CFNumberRef`s released below.
            let surface = unsafe {
                let keys = [
                    kIOSurfaceWidth,
                    kIOSurfaceHeight,
                    kIOSurfaceBytesPerElement,
                    kIOSurfaceBytesPerRow,
                    kIOSurfaceAllocSize,
                    kIOSurfacePixelFormat,
                ];
                let dict = CFDictionaryCreate(
                    kCFAllocatorDefault,
                    keys.as_ptr(),
                    values.as_ptr(),
                    keys.len() as CFIndex,
                    &kCFTypeDictionaryKeyCallBacks as *const c_void,
                    &kCFTypeDictionaryValueCallBacks as *const c_void,
                );
                let surf = if dict.is_null() {
                    ptr::null_mut()
                } else {
                    let s = IOSurfaceCreate(dict);
                    CFRelease(dict);
                    s
                };
                for v in values {
                    CFRelease(v);
                }
                surf
            };

            if surface.is_null() {
                return Err(ZydraError::Internal(format!(
                    "IOSurfaceCreate failed for {width}x{height}"
                )));
            }

            // SAFETY: `surface` is a valid non-null `IOSurfaceRef`.
            let (id, actual_w, actual_h, actual_bpr) = unsafe {
                (
                    IOSurfaceGetID(surface),
                    IOSurfaceGetWidth(surface) as u32,
                    IOSurfaceGetHeight(surface) as u32,
                    IOSurfaceGetBytesPerRow(surface) as u32,
                )
            };

            Ok(Self {
                surface,
                id,
                width: actual_w,
                height: actual_h,
                bytes_per_row: actual_bpr,
            })
        }

        /// Kernel-wide `IOSurfaceID` that GPUI / Metal clients can look up via `IOSurfaceLookup`.
        pub fn io_surface_id(&self) -> u32 {
            self.id
        }

        pub fn width(&self) -> u32 {
            self.width
        }

        pub fn height(&self) -> u32 {
            self.height
        }

        pub fn bytes_per_row(&self) -> u32 {
            self.bytes_per_row
        }

        /// Copy straight RGBA8 pixel rows into the locked `IOSurface`, swizzling to `BGRA8`.
        pub fn write_rgba(&mut self, rgba: &[u8]) -> ZydraResult<()> {
            let expected = (self.width as usize)
                .checked_mul(self.height as usize)
                .and_then(|n| n.checked_mul(4))
                .ok_or_else(|| ZydraError::Internal("RGBA size overflow".into()))?;
            if rgba.len() != expected {
                return Err(ZydraError::Usage(format!(
                    "RGBA buffer length mismatch: expected {expected} bytes for {}x{}, got {}",
                    self.width,
                    self.height,
                    rgba.len()
                )));
            }

            // SAFETY: Locking `self.surface` grants exclusive CPU write access to the backing
            // buffer until `IOSurfaceUnlock` is called before returning.
            unsafe {
                let lock_rc = IOSurfaceLock(self.surface, 0, ptr::null_mut());
                if lock_rc != 0 {
                    return Err(ZydraError::Internal(format!(
                        "IOSurfaceLock failed with kern_return_t={lock_rc}"
                    )));
                }
                let base = IOSurfaceGetBaseAddress(self.surface);
                if base.is_null() {
                    IOSurfaceUnlock(self.surface, 0, ptr::null_mut());
                    return Err(ZydraError::Internal(
                        "IOSurfaceGetBaseAddress returned null".into(),
                    ));
                }

                let dst_stride = self.bytes_per_row as usize;
                let src_stride = (self.width as usize) * 4;
                let total_dst = dst_stride * (self.height as usize);
                let dst_slice = std::slice::from_raw_parts_mut(base, total_dst);

                for y in 0..self.height as usize {
                    let src_row = &rgba[y * src_stride..(y + 1) * src_stride];
                    let dst_row = &mut dst_slice[y * dst_stride..y * dst_stride + src_stride];
                    for (src_px, dst_px) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4))
                    {
                        dst_px[0] = src_px[2]; // B
                        dst_px[1] = src_px[1]; // G
                        dst_px[2] = src_px[0]; // R
                        dst_px[3] = src_px[3]; // A
                    }
                }

                let unlock_rc = IOSurfaceUnlock(self.surface, 0, ptr::null_mut());
                if unlock_rc != 0 {
                    return Err(ZydraError::Internal(format!(
                        "IOSurfaceUnlock failed with kern_return_t={unlock_rc}"
                    )));
                }
            }

            Ok(())
        }

        /// Read back the current `IOSurface` pixels as straight RGBA8 (swizzling from `BGRA8`).
        pub fn read_rgba(&self) -> ZydraResult<Vec<u8>> {
            let mut out = vec![0u8; (self.width as usize) * (self.height as usize) * 4];

            // SAFETY: Locking read-only grants safe read access until `IOSurfaceUnlock`.
            unsafe {
                let lock_rc =
                    IOSurfaceLock(self.surface, K_IOSURFACE_LOCK_READ_ONLY, ptr::null_mut());
                if lock_rc != 0 {
                    return Err(ZydraError::Internal(format!(
                        "IOSurfaceLock(read-only) failed with kern_return_t={lock_rc}"
                    )));
                }
                let base = IOSurfaceGetBaseAddress(self.surface);
                if base.is_null() {
                    IOSurfaceUnlock(self.surface, K_IOSURFACE_LOCK_READ_ONLY, ptr::null_mut());
                    return Err(ZydraError::Internal(
                        "IOSurfaceGetBaseAddress returned null".into(),
                    ));
                }

                let src_stride = self.bytes_per_row as usize;
                let dst_stride = (self.width as usize) * 4;
                let total_src = src_stride * (self.height as usize);
                let src_slice = std::slice::from_raw_parts(base, total_src);

                for y in 0..self.height as usize {
                    let src_row = &src_slice[y * src_stride..y * src_stride + dst_stride];
                    let dst_row = &mut out[y * dst_stride..(y + 1) * dst_stride];
                    for (src_px, dst_px) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4))
                    {
                        dst_px[0] = src_px[2]; // R
                        dst_px[1] = src_px[1]; // G
                        dst_px[2] = src_px[0]; // B
                        dst_px[3] = src_px[3]; // A
                    }
                }

                IOSurfaceUnlock(self.surface, K_IOSURFACE_LOCK_READ_ONLY, ptr::null_mut());
            }

            Ok(out)
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod fallback_iosurface {
    use super::*;

    /// Non-macOS placeholder when `IOSurface.framework` is unavailable.
    #[derive(Debug)]
    pub struct IoSurfacePublisher {
        width: u32,
        height: u32,
        bytes_per_row: u32,
    }

    impl IoSurfacePublisher {
        pub fn new(_width: u32, _height: u32) -> ZydraResult<Self> {
            Err(ZydraError::Runtime(
                "IOSurface is only available on macOS".into(),
            ))
        }

        pub fn io_surface_id(&self) -> u32 {
            0
        }

        pub fn width(&self) -> u32 {
            self.width
        }

        pub fn height(&self) -> u32 {
            self.height
        }

        pub fn bytes_per_row(&self) -> u32 {
            self.bytes_per_row
        }

        pub fn write_rgba(&mut self, _rgba: &[u8]) -> ZydraResult<()> {
            Err(ZydraError::Runtime(
                "IOSurface is only available on macOS".into(),
            ))
        }

        pub fn read_rgba(&self) -> ZydraResult<Vec<u8>> {
            Err(ZydraError::Runtime(
                "IOSurface is only available on macOS".into(),
            ))
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos_ffi::IoSurfacePublisher;

#[cfg(not(target_os = "macos"))]
pub use fallback_iosurface::IoSurfacePublisher;

/// Magic header for Zydra shared-memory framebuffer fallback files.
pub const SHM_FRAME_MAGIC: &[u8; 8] = b"ZYDRAFB1";

/// File-backed shared-memory framebuffer fallback for cross-process frame sharing when
/// `IOSurface` is unavailable or explicitly disabled.
///
/// Binary layout:
/// - `[0..8]`   Magic `"ZYDRAFB1"`
/// - `[8..12]`  Width (`u32` LE)
/// - `[12..16]` Height (`u32` LE)
/// - `[16..20]` Stride in bytes (`u32` LE)
/// - `[20..28]` Frame generation (`u64` LE)
/// - `[28..]`   Raw straight `RGBA8` pixels (`width * height * 4` bytes)
#[derive(Debug, Clone)]
pub struct ShmSurfacePublisher {
    path: PathBuf,
    width: u32,
    height: u32,
    stride_bytes: u32,
}

impl ShmSurfacePublisher {
    pub fn new(path: impl Into<PathBuf>, width: u32, height: u32) -> ZydraResult<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(Self {
            path,
            width,
            height,
            stride_bytes: width.saturating_mul(4),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        self.stride_bytes = width.saturating_mul(4);
    }

    /// Publish an RGBA8 frame to the shared-memory file.
    pub fn write_frame(&self, generation: u64, rgba: &[u8]) -> ZydraResult<()> {
        let expected = (self.width as usize) * (self.height as usize) * 4;
        if rgba.len() != expected {
            return Err(ZydraError::Usage(format!(
                "SHM frame length mismatch: expected {expected}, got {}",
                rgba.len()
            )));
        }

        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)?;

        let mut header = [0u8; 28];
        header[0..8].copy_from_slice(SHM_FRAME_MAGIC);
        header[8..12].copy_from_slice(&self.width.to_le_bytes());
        header[12..16].copy_from_slice(&self.height.to_le_bytes());
        header[16..20].copy_from_slice(&self.stride_bytes.to_le_bytes());
        header[20..28].copy_from_slice(&generation.to_le_bytes());

        file.write_all(&header)?;
        file.write_all(rgba)?;
        file.flush()?;
        Ok(())
    }
}
