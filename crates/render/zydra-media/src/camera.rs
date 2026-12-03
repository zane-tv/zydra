//! Virtual Camera source (`VirtualCameraFeed`) with synthetic test patterns and
//! a macOS host webcam forwarding hook interface.

use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use zydra_types::{ColorRgba, ZydraError, ZydraResult};

/// Synthetic frame generator patterns for headless / CI / QA Android camera emulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestPattern {
    /// Classic 7-bar SMPTE color bars with animated frame-indicator scanline.
    SmpteColorBars,
    /// Smoothly shifting RGB gradient keyed by frame index.
    AnimatedGradient,
    /// High-contrast checkerboard for geometry / orientation testing.
    Checkerboard { tile_size: u32 },
    /// Uniform solid RGBA color.
    Solid(ColorRgba),
}

/// Captured RGBA8 frame produced by [`VirtualCameraFeed`] or a host webcam hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub frame_index: u64,
    pub timestamp_ms: u64,
    pub rgba: Vec<u8>,
}

/// Metadata describing an available host camera device (e.g. macOS FaceTime HD / Continuity Camera).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCameraDevice {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Pluggable host webcam capture hook (e.g. AVFoundation bridge on macOS).
pub trait HostWebcamHook: Send + Sync {
    fn list_devices(&self) -> Vec<HostCameraDevice>;
    fn capture_frame(
        &self,
        device_id: &str,
        width: u32,
        height: u32,
    ) -> ZydraResult<Option<CameraFrame>>;
}

/// Default macOS host webcam hook stub that reports platform readiness without
/// triggering macOS TCC camera permission dialogs during automated tests.
#[derive(Debug, Default)]
pub struct MacOsWebcamHook {
    attached_devices: Mutex<Vec<HostCameraDevice>>,
}

impl MacOsWebcamHook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a discovered host camera descriptor (populated by host AVFoundation bridge).
    pub fn register_device(&self, device: HostCameraDevice) {
        self.attached_devices.lock().push(device);
    }
}

impl HostWebcamHook for MacOsWebcamHook {
    fn list_devices(&self) -> Vec<HostCameraDevice> {
        self.attached_devices.lock().clone()
    }

    fn capture_frame(
        &self,
        _device_id: &str,
        _width: u32,
        _height: u32,
    ) -> ZydraResult<Option<CameraFrame>> {
        // Real AVFoundation CMSampleBuffer frames arrive via push or a custom HostWebcamHook impl;
        // returning None lets VirtualCameraFeed seamlessly fall back to its synthetic pattern.
        Ok(None)
    }
}

struct FeedState {
    width: u32,
    height: u32,
    pattern: TestPattern,
    frame_index: u64,
    host_device_id: Option<String>,
    host_hook: Option<Arc<dyn HostWebcamHook>>,
    injected_frame: Option<Vec<u8>>,
}

/// Thread-safe virtual Android camera feed supporting synthetic test patterns,
/// injected test frames, and macOS host webcam forwarding via [`HostWebcamHook`].
pub struct VirtualCameraFeed {
    state: Mutex<FeedState>,
}

impl std::fmt::Debug for VirtualCameraFeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.state.lock();
        f.debug_struct("VirtualCameraFeed")
            .field("width", &s.width)
            .field("height", &s.height)
            .field("pattern", &s.pattern)
            .field("frame_index", &s.frame_index)
            .field("host_device_id", &s.host_device_id)
            .finish()
    }
}

impl VirtualCameraFeed {
    pub fn new(width: u32, height: u32, pattern: TestPattern) -> ZydraResult<Self> {
        if width == 0 || height == 0 {
            return Err(ZydraError::Usage(format!(
                "camera dimensions must be non-zero, got {width}x{height}"
            )));
        }
        Ok(Self {
            state: Mutex::new(FeedState {
                width,
                height,
                pattern,
                frame_index: 0,
                host_device_id: None,
                host_hook: None,
                injected_frame: None,
            }),
        })
    }

    pub fn set_pattern(&self, pattern: TestPattern) {
        self.state.lock().pattern = pattern;
    }

    pub fn set_resolution(&self, width: u32, height: u32) -> ZydraResult<()> {
        if width == 0 || height == 0 {
            return Err(ZydraError::Usage(format!(
                "camera dimensions must be non-zero, got {width}x{height}"
            )));
        }
        let mut s = self.state.lock();
        s.width = width;
        s.height = height;
        s.injected_frame = None;
        Ok(())
    }

    /// Attach a host webcam hook (e.g. macOS AVFoundation) and select a host device ID.
    pub fn attach_host_webcam(
        &self,
        hook: Arc<dyn HostWebcamHook>,
        device_id: Option<String>,
    ) {
        let mut s = self.state.lock();
        s.host_hook = Some(hook);
        s.host_device_id = device_id;
    }

    /// List available host webcam devices if a [`HostWebcamHook`] is attached.
    pub fn list_host_cameras(&self) -> Vec<HostCameraDevice> {
        let hook = self.state.lock().host_hook.clone();
        hook.map(|h| h.list_devices()).unwrap_or_default()
    }

    /// Inject a custom RGBA8 frame (e.g. QR code or fixture image) that overrides the
    /// synthetic test pattern until cleared.
    pub fn push_external_frame(&self, rgba: Vec<u8>) -> ZydraResult<()> {
        let mut s = self.state.lock();
        let expected = (s.width as usize) * (s.height as usize) * 4;
        if rgba.len() != expected {
            return Err(ZydraError::Usage(format!(
                "external camera frame size mismatch: expected {expected} bytes, got {}",
                rgba.len()
            )));
        }
        s.injected_frame = Some(rgba);
        Ok(())
    }

    pub fn clear_external_frame(&self) {
        self.state.lock().injected_frame = None;
    }

    /// Acquire the next RGBA8 frame from (in priority order):
    /// 1. Injected external fixture frame (if present).
    /// 2. Attached host webcam hook (if configured and returning a frame).
    /// 3. Built-in synthetic [`TestPattern`].
    pub fn next_frame(&self) -> ZydraResult<CameraFrame> {
        let (width, height, pattern, frame_index, host_hook, host_device_id, injected) = {
            let mut s = self.state.lock();
            let idx = s.frame_index;
            s.frame_index = s.frame_index.wrapping_add(1);
            (
                s.width,
                s.height,
                s.pattern,
                idx,
                s.host_hook.clone(),
                s.host_device_id.clone(),
                s.injected_frame.clone(),
            )
        };

        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(frame_index * 33);

        if let Some(rgba) = injected {
            return Ok(CameraFrame {
                width,
                height,
                frame_index,
                timestamp_ms,
                rgba,
            });
        }

        if let (Some(hook), Some(dev_id)) = (host_hook, host_device_id) {
            if let Some(mut frame) = hook.capture_frame(&dev_id, width, height)? {
                frame.frame_index = frame_index;
                return Ok(frame);
            }
        }

        let rgba = generate_pattern_rgba(width, height, pattern, frame_index);
        Ok(CameraFrame {
            width,
            height,
            frame_index,
            timestamp_ms,
            rgba,
        })
    }
}

/// Generate a synthetic RGBA8 test-pattern frame.
pub fn generate_pattern_rgba(
    width: u32,
    height: u32,
    pattern: TestPattern,
    frame_index: u64,
) -> Vec<u8> {
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    match pattern {
        TestPattern::Solid(c) => {
            for px in rgba.chunks_exact_mut(4) {
                px[0] = c.r;
                px[1] = c.g;
                px[2] = c.b;
                px[3] = c.a;
            }
        }
        TestPattern::SmpteColorBars => {
            const BARS: [[u8; 3]; 7] = [
                [191, 191, 191], // White/Grey
                [191, 191, 0],   // Yellow
                [0, 191, 191],   // Cyan
                [0, 191, 0],     // Green
                [191, 0, 191],   // Magenta
                [191, 0, 0],     // Red
                [0, 0, 191],     // Blue
            ];
            let scan_y = (frame_index as u32 * 4) % height.max(1);
            for y in 0..height {
                for x in 0..width {
                    let idx = ((y * width + x) * 4) as usize;
                    if y == scan_y {
                        rgba[idx..idx + 4].copy_from_slice(&[255, 255, 255, 255]);
                    } else {
                        let bar = ((x as usize) * BARS.len() / (width as usize).max(1))
                            .min(BARS.len() - 1);
                        let c = BARS[bar];
                        rgba[idx] = c[0];
                        rgba[idx + 1] = c[1];
                        rgba[idx + 2] = c[2];
                        rgba[idx + 3] = 255;
                    }
                }
            }
        }
        TestPattern::AnimatedGradient => {
            let phase = (frame_index * 7) as u32;
            for y in 0..height {
                for x in 0..width {
                    let idx = ((y * width + x) * 4) as usize;
                    rgba[idx] = ((x * 255 / width.max(1) + phase) % 256) as u8;
                    rgba[idx + 1] = ((y * 255 / height.max(1)) % 256) as u8;
                    rgba[idx + 2] = (((x + y + phase) * 127 / (width + height).max(1)) % 256) as u8;
                    rgba[idx + 3] = 255;
                }
            }
        }
        TestPattern::Checkerboard { tile_size } => {
            let ts = tile_size.max(1);
            let offset = (frame_index as u32) & 1;
            for y in 0..height {
                for x in 0..width {
                    let idx = ((y * width + x) * 4) as usize;
                    let dark = (((x / ts) + (y / ts) + offset) & 1) == 0;
                    let v = if dark { 28 } else { 232 };
                    rgba[idx] = v;
                    rgba[idx + 1] = v;
                    rgba[idx + 2] = v;
                    rgba[idx + 3] = 255;
                }
            }
        }
    }
    rgba
}
