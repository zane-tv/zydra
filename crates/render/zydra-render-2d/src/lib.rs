//! Pure-Rust 2D Android Canvas renderer (`zydra-render-2d`) for Zydra.
//!
//! Implements [`zydra_abi::RenderBackend`] via [`PureRustRenderer`] with dual-path execution:
//! 1. **GPU Metal path** (`wgpu` + `vello`) — probed and initialized lazily *only* when
//!    non-headless and GPU acceleration is enabled (zero GPU allocations in headless mode).
//! 2. **Ultra-low-RAM software / on-demand path** (`tiny-skia` + `cosmic-text` with a crisp
//!    built-in 5x7 bitmap fallback font) — automatically used in headless mode, tests, and
//!    lazy `capture_png()` so 10–20 background instances consume near-zero VRAM.
//! 3. **Zero-copy macOS `IOSurface` publisher** ([`IoSurfacePublisher`]) + shared-memory
//!    fallback ([`ShmSurfacePublisher`]) so GPUI can display live Android frames without copies.

pub mod gpu;
pub mod iosurface;
pub mod software;

pub use gpu::VelloGpuContext;
pub use iosurface::{
    align_stride_bytes, IoSurfacePublisher, ShmSurfacePublisher, SHM_FRAME_MAGIC,
    SURFACE_STRIDE_ALIGNMENT,
};
pub use software::{encode_rgba_to_png, pixmap_to_straight_rgba, SoftwareRasterizer};

use parking_lot::Mutex;
use std::path::PathBuf;
use zydra_abi::{DrawCommand, RenderBackend};
use zydra_proto::SurfaceDescriptor;
use zydra_types::{InstanceId, ZydraError, ZydraResult};

/// Active rasterization backend used by [`PureRustRenderer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderPath {
    /// CPU software rasterizer (`tiny-skia` + `cosmic-text`).
    Software,
    /// Hardware GPU compute rasterizer (`wgpu` Metal + `vello`).
    GpuVello,
}

/// Configuration for constructing a [`PureRustRenderer`].
#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub instance_id: InstanceId,
    pub width: u32,
    pub height: u32,
    /// When true, defers all rasterization until `capture_png()` and allocates zero GPU/IOSurface memory.
    pub headless: bool,
    /// When true and non-headless, attempts lazy Metal + Vello GPU initialization (falling back to software).
    pub prefer_gpu: bool,
    /// Optional shared-memory fallback file path for frame publishing.
    pub shm_fallback_path: Option<PathBuf>,
}

impl RenderConfig {
    pub fn new(instance_id: InstanceId, width: u32, height: u32) -> Self {
        Self {
            instance_id,
            width,
            height,
            headless: false,
            prefer_gpu: true,
            shm_fallback_path: None,
        }
    }

    pub fn headless(instance_id: InstanceId, width: u32, height: u32) -> Self {
        Self {
            instance_id,
            width,
            height,
            headless: true,
            prefer_gpu: false,
            shm_fallback_path: None,
        }
    }
}

struct RendererInner {
    software: SoftwareRasterizer,
    gpu: Option<VelloGpuContext>,
    gpu_probe_attempted: bool,
    iosurface: Option<IoSurfacePublisher>,
    shm: Option<ShmSurfacePublisher>,
}

/// Pure-Rust 2D Android Canvas renderer implementing [`zydra_abi::RenderBackend`].
pub struct PureRustRenderer {
    instance_id: InstanceId,
    width: u32,
    height: u32,
    headless: bool,
    prefer_gpu: bool,
    generation: u64,
    dirty: bool,
    rasterize_count: u64,
    last_render_path: RenderPath,
    pending_commands: Vec<DrawCommand>,
    cached_rgba: Option<Vec<u8>>,
    cached_png: Option<Vec<u8>>,
    shm_fallback_path: Option<PathBuf>,
    inner: Mutex<RendererInner>,
}

impl std::fmt::Debug for PureRustRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PureRustRenderer")
            .field("instance_id", &self.instance_id)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("headless", &self.headless)
            .field("prefer_gpu", &self.prefer_gpu)
            .field("generation", &self.generation)
            .field("dirty", &self.dirty)
            .field("rasterize_count", &self.rasterize_count)
            .field("last_render_path", &self.last_render_path)
            .finish()
    }
}

impl PureRustRenderer {
    /// Construct a new renderer from [`RenderConfig`].
    ///
    /// GPU and `IOSurface` resources are **not** allocated during construction; they are
    /// initialized lazily only when rendering in non-headless mode.
    pub fn new(config: RenderConfig) -> ZydraResult<Self> {
        if config.width == 0 || config.height == 0 {
            return Err(ZydraError::Usage(format!(
                "renderer dimensions must be non-zero, got {}x{}",
                config.width, config.height
            )));
        }

        let shm = match &config.shm_fallback_path {
            Some(path) => Some(ShmSurfacePublisher::new(path, config.width, config.height)?),
            None => None,
        };

        Ok(Self {
            instance_id: config.instance_id,
            width: config.width,
            height: config.height,
            headless: config.headless,
            prefer_gpu: config.prefer_gpu,
            generation: 0,
            dirty: false,
            rasterize_count: 0,
            last_render_path: RenderPath::Software,
            pending_commands: Vec::new(),
            cached_rgba: None,
            cached_png: None,
            shm_fallback_path: config.shm_fallback_path,
            inner: Mutex::new(RendererInner {
                software: SoftwareRasterizer::new(),
                gpu: None,
                gpu_probe_attempted: false,
                iosurface: None,
                shm,
            }),
        })
    }

    /// Convenience constructor for a headless lazy-rendering instance (zero VRAM).
    pub fn new_headless(instance_id: InstanceId, width: u32, height: u32) -> ZydraResult<Self> {
        Self::new(RenderConfig::headless(instance_id, width, height))
    }

    /// Convenience constructor for a visible interactive instance with optional GPU preference.
    pub fn new_visible(
        instance_id: InstanceId,
        width: u32,
        height: u32,
        prefer_gpu: bool,
    ) -> ZydraResult<Self> {
        Self::new(RenderConfig {
            instance_id,
            width,
            height,
            headless: false,
            prefer_gpu,
            shm_fallback_path: None,
        })
    }

    /// Enable or disable GPU Metal (`wgpu` + `vello`) preference when non-headless.
    pub fn set_prefer_gpu(&mut self, prefer_gpu: bool) {
        self.prefer_gpu = prefer_gpu;
        if !prefer_gpu {
            let mut inner = self.inner.lock();
            inner.gpu = None;
            inner.gpu_probe_attempted = false;
        }
    }

    /// Explicitly attempt to attach a lazy Metal/Vello GPU context (no-op in headless mode).
    pub fn try_attach_gpu(&mut self) -> ZydraResult<bool> {
        if self.headless {
            return Ok(false);
        }
        self.prefer_gpu = true;
        let mut inner = self.inner.lock();
        if inner.gpu.is_some() {
            return Ok(true);
        }
        inner.gpu_probe_attempted = true;
        match VelloGpuContext::try_init() {
            Ok(ctx) => {
                inner.gpu = Some(ctx);
                Ok(true)
            }
            Err(err) => {
                tracing::warn!(%err, "GPU attach failed; continuing on software rasterizer");
                Ok(false)
            }
        }
    }

    /// Toggle whether `cosmic-text` queries host system fonts or uses the built-in 5x7 fallback.
    pub fn set_use_system_fonts(&mut self, enabled: bool) {
        self.inner.lock().software.set_use_system_fonts(enabled);
    }

    /// Returns true if a Metal/Vello GPU context is currently allocated.
    pub fn has_gpu_context(&self) -> bool {
        self.inner.lock().gpu.is_some()
    }

    /// Returns true if a software `tiny-skia` pixmap is currently allocated.
    pub fn has_software_pixmap(&self) -> bool {
        self.inner.lock().software.has_allocated_pixmap()
    }

    /// Returns the number of frames actually rasterized (useful for verifying headless lazy mode).
    pub fn rasterize_count(&self) -> u64 {
        self.rasterize_count
    }

    /// Returns the active [`RenderPath`] used for the most recent rasterization.
    pub fn last_render_path(&self) -> RenderPath {
        self.last_render_path
    }

    /// Returns whether there are un-rasterized dirty draw commands waiting.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Return the latest straight RGBA8 framebuffer bytes, lazily rasterizing if dirty.
    pub fn capture_rgba(&mut self) -> ZydraResult<Vec<u8>> {
        self.ensure_rasterized()?;
        Ok(self.cached_rgba.clone().unwrap_or_else(|| {
            vec![0u8; (self.width as usize) * (self.height as usize) * 4]
        }))
    }

    fn ensure_rasterized(&mut self) -> ZydraResult<()> {
        if !self.dirty && self.cached_rgba.is_some() {
            return Ok(());
        }

        let (rgba, path) = {
            let mut inner = self.inner.lock();

            // Never initialize or use GPU while headless.
            if !self.headless && self.prefer_gpu && inner.gpu.is_none() && !inner.gpu_probe_attempted
            {
                inner.gpu_probe_attempted = true;
                match VelloGpuContext::try_init() {
                    Ok(ctx) => inner.gpu = Some(ctx),
                    Err(err) => {
                        tracing::debug!(
                            %err,
                            "lazy Vello GPU probe unavailable; using tiny-skia software path"
                        );
                    }
                }
            }

            if !self.headless {
                if let Some(gpu) = inner.gpu.as_mut() {
                    match gpu.render_commands(self.width, self.height, &self.pending_commands) {
                        Ok(pixels) => (pixels, RenderPath::GpuVello),
                        Err(err) => {
                            tracing::warn!(%err, "Vello GPU render failed; falling back to software");
                            let pixels = inner.software.rasterize(
                                self.width,
                                self.height,
                                &self.pending_commands,
                            )?;
                            (pixels, RenderPath::Software)
                        }
                    }
                } else {
                    let pixels = inner.software.rasterize(
                        self.width,
                        self.height,
                        &self.pending_commands,
                    )?;
                    (pixels, RenderPath::Software)
                }
            } else {
                let pixels = inner.software.rasterize(
                    self.width,
                    self.height,
                    &self.pending_commands,
                )?;
                (pixels, RenderPath::Software)
            }
        };

        self.rasterize_count += 1;
        self.last_render_path = path;
        self.dirty = false;

        if !self.headless {
            self.publish_surface_frame(&rgba)?;
        }

        self.cached_rgba = Some(rgba);
        self.cached_png = None;
        Ok(())
    }

    fn publish_surface_frame(&self, rgba: &[u8]) -> ZydraResult<()> {
        let mut inner = self.inner.lock();

        #[cfg(target_os = "macos")]
        {
            let needs_surface = match &inner.iosurface {
                Some(s) => s.width() != self.width || s.height() != self.height,
                None => true,
            };
            if needs_surface {
                match IoSurfacePublisher::new(self.width, self.height) {
                    Ok(surf) => inner.iosurface = Some(surf),
                    Err(err) => {
                        tracing::warn!(%err, "IOSurface allocation failed; continuing with fallback");
                    }
                }
            }
            if let Some(surf) = inner.iosurface.as_mut() {
                surf.write_rgba(rgba)?;
            }
        }

        if let Some(shm) = inner.shm.as_ref() {
            shm.write_frame(self.generation, rgba)?;
        }

        Ok(())
    }
}

impl RenderBackend for PureRustRenderer {
    fn resize(&mut self, width: u32, height: u32) -> ZydraResult<()> {
        if width == 0 || height == 0 {
            return Err(ZydraError::Usage(format!(
                "resize dimensions must be non-zero, got {width}x{height}"
            )));
        }
        if self.width == width && self.height == height {
            return Ok(());
        }
        self.width = width;
        self.height = height;
        self.cached_rgba = None;
        self.cached_png = None;
        self.dirty = true;

        let mut inner = self.inner.lock();
        inner.iosurface = None;
        if let Some(shm) = inner.shm.as_mut() {
            shm.resize(width, height);
        }
        Ok(())
    }

    fn set_headless(&mut self, headless: bool) {
        if self.headless == headless {
            return;
        }
        self.headless = headless;
        if headless {
            // Reclaim GPU, IOSurface, and software pixmap memory when going headless.
            let mut inner = self.inner.lock();
            inner.gpu = None;
            inner.gpu_probe_attempted = false;
            inner.iosurface = None;
            inner.software.release_buffers();
            self.last_render_path = RenderPath::Software;
        } else if !self.pending_commands.is_empty() {
            self.dirty = true;
        }
    }

    fn is_headless(&self) -> bool {
        self.headless
    }

    fn submit_commands(&mut self, commands: &[DrawCommand]) -> ZydraResult<SurfaceDescriptor> {
        self.pending_commands.clear();
        self.pending_commands.extend_from_slice(commands);
        self.generation = self.generation.wrapping_add(1);
        self.cached_png = None;
        self.dirty = true;

        if !self.headless {
            self.ensure_rasterized()?;
        }

        Ok(self.surface_descriptor())
    }

    fn capture_png(&mut self) -> ZydraResult<Vec<u8>> {
        self.ensure_rasterized()?;
        if let Some(png) = &self.cached_png {
            return Ok(png.clone());
        }
        let rgba = self.cached_rgba.as_deref().ok_or_else(|| {
            ZydraError::Internal("framebuffer cache empty after rasterization".into())
        })?;
        let png = encode_rgba_to_png(self.width, self.height, rgba)?;
        self.cached_png = Some(png.clone());
        Ok(png)
    }

    fn surface_descriptor(&self) -> SurfaceDescriptor {
        let inner = self.inner.lock();
        let (io_surface_id, stride_bytes) = match &inner.iosurface {
            Some(surf) => (Some(surf.io_surface_id()), surf.bytes_per_row()),
            None => (None, align_stride_bytes(self.width)),
        };

        SurfaceDescriptor {
            instance_id: self.instance_id.clone(),
            io_surface_id,
            shm_path: self.shm_fallback_path.clone(),
            width: self.width,
            height: self.height,
            stride_bytes,
            generation: self.generation,
            headless: self.headless,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zydra_types::{ColorRgba, Point, Rect};

    fn assert_send_sync<T: Send + Sync>() {}

    fn decode_png_rgba(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        assert!(png_bytes.len() > 8);
        assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");

        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
        let mut reader = decoder.read_info().expect("valid PNG header");
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("valid PNG frame");
        assert_eq!(info.color_type, png::ColorType::Rgba);
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * width + x) * 4) as usize;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    }

    #[test]
    fn renderer_is_send_and_sync() {
        assert_send_sync::<PureRustRenderer>();
    }

    #[test]
    fn headless_mode_defers_rasterization_until_capture_png() {
        let mut renderer =
            PureRustRenderer::new_headless(InstanceId::from("zyd-headless-1"), 128, 128)
                .expect("create headless renderer");

        assert!(renderer.is_headless());
        assert!(!renderer.has_gpu_context());
        assert!(!renderer.has_software_pixmap());
        assert_eq!(renderer.rasterize_count(), 0);

        let desc = renderer
            .submit_commands(&[
                DrawCommand::Clear {
                    color: ColorRgba::rgba(16, 24, 32, 255),
                },
                DrawCommand::FillRect {
                    rect: Rect::new(10, 10, 60, 60),
                    color: ColorRgba::rgba(220, 40, 50, 255),
                },
            ])
            .expect("submit commands");

        assert!(desc.headless);
        assert_eq!(desc.generation, 1);
        assert_eq!(desc.io_surface_id, None);
        // Zero GPU and zero eager software rasterization in headless mode!
        assert!(!renderer.has_gpu_context());
        assert!(!renderer.has_software_pixmap());
        assert_eq!(renderer.rasterize_count(), 0);
        assert!(renderer.is_dirty());

        // First capture triggers on-demand software rasterization.
        let png_bytes = renderer.capture_png().expect("capture png");
        assert_eq!(renderer.rasterize_count(), 1);
        assert!(!renderer.is_dirty());
        assert!(!renderer.has_gpu_context());

        // Second capture reuses cached framebuffer without re-rasterizing.
        let png_bytes_2 = renderer.capture_png().expect("cached capture png");
        assert_eq!(renderer.rasterize_count(), 1);
        assert_eq!(png_bytes, png_bytes_2);

        let (w, h, rgba) = decode_png_rgba(&png_bytes);
        assert_eq!((w, h), (128, 128));
        assert_eq!(pixel_at(&rgba, w, 2, 2), [16, 24, 32, 255]);
        assert_eq!(pixel_at(&rgba, w, 30, 30), [220, 40, 50, 255]);
    }

    #[test]
    fn renders_all_draw_command_variants_accurately() {
        let mut renderer =
            PureRustRenderer::new_headless(InstanceId::from("zyd-all-cmds"), 200, 200)
                .expect("create renderer");

        let commands = vec![
            // 1. Clear background to dark navy
            DrawCommand::Clear {
                color: ColorRgba::rgba(10, 15, 25, 255),
            },
            // 2. FillRect (red square at 10..40, 10..40)
            DrawCommand::FillRect {
                rect: Rect::new(10, 10, 40, 40),
                color: ColorRgba::rgba(255, 0, 0, 255),
            },
            // 3. StrokeRect (green border around 50..90, 10..40)
            DrawCommand::StrokeRect {
                rect: Rect::new(50, 10, 90, 40),
                color: ColorRgba::rgba(0, 255, 0, 255),
                stroke_width: 4.0,
            },
            // 4. RoundRect (blue filled + white stroked)
            DrawCommand::RoundRect {
                rect: Rect::new(100, 10, 180, 50),
                radius: 10.0,
                fill: Some(ColorRgba::rgba(0, 100, 255, 255)),
                stroke: Some((ColorRgba::rgba(255, 255, 255, 255), 2.0)),
            },
            // 5. Circle (yellow at center 30, 90, radius 20)
            DrawCommand::Circle {
                center: Point { x: 30.0, y: 90.0 },
                radius: 20.0,
                color: ColorRgba::rgba(255, 220, 0, 255),
            },
            // 6. Line (magenta horizontal line y=90, x=60..140)
            DrawCommand::Line {
                from: Point { x: 60.0, y: 90.0 },
                to: Point { x: 140.0, y: 90.0 },
                color: ColorRgba::rgba(255, 0, 255, 255),
                stroke_width: 4.0,
            },
            // 7-11. Save + Translate + Scale + ClipRect + FillRect + Restore
            DrawCommand::Save,
            DrawCommand::Translate { dx: 10.0, dy: 120.0 },
            DrawCommand::Scale { sx: 2.0, sy: 2.0 },
            DrawCommand::ClipRect {
                rect: Rect::new(0, 0, 20, 15),
            },
            // Oversized cyan rect that MUST be clipped to (10..50, 120..150) in device coords
            DrawCommand::FillRect {
                rect: Rect::new(0, 0, 60, 40),
                color: ColorRgba::rgba(0, 255, 255, 255),
            },
            DrawCommand::Restore,
            // 12. Text rendered in bottom-right area (unclipped after Restore)
            DrawCommand::Text {
                text: "ZYDRA".to_string(),
                x: 80.0,
                y: 130.0,
                font_size: 20.0,
                color: ColorRgba::rgba(255, 255, 255, 255),
                bold: true,
            },
        ];

        renderer.submit_commands(&commands).expect("submit all commands");
        let png_bytes = renderer.capture_png().expect("capture png");
        let (w, h, rgba) = decode_png_rgba(&png_bytes);
        assert_eq!((w, h), (200, 200));

        // Background
        assert_eq!(pixel_at(&rgba, w, 2, 2), [10, 15, 25, 255]);
        // FillRect
        assert_eq!(pixel_at(&rgba, w, 25, 25), [255, 0, 0, 255]);
        // StrokeRect top border & hollow interior
        assert_eq!(pixel_at(&rgba, w, 70, 10), [0, 255, 0, 255]);
        assert_eq!(pixel_at(&rgba, w, 70, 25), [10, 15, 25, 255]);
        // RoundRect interior
        assert_eq!(pixel_at(&rgba, w, 140, 30), [0, 100, 255, 255]);
        // Circle center
        assert_eq!(pixel_at(&rgba, w, 30, 90), [255, 220, 0, 255]);
        // Line midpoint
        assert_eq!(pixel_at(&rgba, w, 100, 90), [255, 0, 255, 255]);
        // Transformed + clipped FillRect inside clip (device 20, 130)
        assert_eq!(pixel_at(&rgba, w, 20, 130), [0, 255, 255, 255]);
        // Outside clip (device 60, 130) must remain background
        assert_eq!(pixel_at(&rgba, w, 60, 130), [10, 15, 25, 255]);

        // Text region (80..190, 125..170) must contain lit bright text pixels
        let mut bright_text_pixels = 0usize;
        for y in 125..170 {
            for x in 80..190 {
                let px = pixel_at(&rgba, w, x, y);
                if px[0] > 100 && px[1] > 100 && px[2] > 100 {
                    bright_text_pixels += 1;
                }
            }
        }
        assert!(
            bright_text_pixels > 20,
            "expected visible rasterized text pixels, got {bright_text_pixels}"
        );
    }

    #[test]
    fn fallback_bitmap_font_renders_visible_glyphs() {
        let mut renderer =
            PureRustRenderer::new_headless(InstanceId::from("zyd-bmp-font"), 160, 60)
                .expect("create renderer");
        renderer.set_use_system_fonts(false);

        renderer
            .submit_commands(&[
                DrawCommand::Clear {
                    color: ColorRgba::rgba(0, 0, 0, 255),
                },
                DrawCommand::Text {
                    text: "HELLO 14".to_string(),
                    x: 8.0,
                    y: 12.0,
                    font_size: 14.0,
                    color: ColorRgba::rgba(255, 255, 255, 255),
                    bold: false,
                },
            ])
            .expect("submit");

        let png = renderer.capture_png().expect("capture");
        let (w, h, rgba) = decode_png_rgba(&png);
        let white_count = rgba
            .chunks_exact(4)
            .filter(|px| px[0] == 255 && px[1] == 255 && px[2] == 255)
            .count();
        assert_eq!((w, h), (160, 60));
        assert!(white_count > 50, "expected crisp fallback text pixels, got {white_count}");
    }

    #[test]
    fn shm_fallback_writes_valid_frame_file() {
        let tmp_path = std::env::temp_dir().join(format!(
            "zydra_shm_test_{}.fb",
            std::process::id()
        ));
        let mut renderer = PureRustRenderer::new(RenderConfig {
            instance_id: InstanceId::from("zyd-shm"),
            width: 32,
            height: 32,
            headless: false,
            prefer_gpu: false,
            shm_fallback_path: Some(tmp_path.clone()),
        })
        .expect("create renderer");

        let desc = renderer
            .submit_commands(&[DrawCommand::Clear {
                color: ColorRgba::rgba(40, 80, 120, 255),
            }])
            .expect("submit");

        assert_eq!(desc.shm_path.as_deref(), Some(tmp_path.as_path()));
        let bytes = std::fs::read(&tmp_path).expect("read shm file");
        assert_eq!(&bytes[0..8], SHM_FRAME_MAGIC);
        assert_eq!(bytes.len(), 28 + 32 * 32 * 4);
        assert_eq!(&bytes[28..32], &[40, 80, 120, 255]);
        let _ = std::fs::remove_file(&tmp_path);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_iosurface_creation_nonzero_id_and_pixel_roundtrip() {
        let mut surface = IoSurfacePublisher::new(64, 48).expect("create IOSurface");
        assert!(
            surface.io_surface_id() > 0,
            "IOSurfaceGetID must return a non-zero kernel ID"
        );
        assert_eq!(surface.width(), 64);
        assert_eq!(surface.height(), 48);
        assert!(surface.bytes_per_row() >= 64 * 4);

        let mut rgba = vec![0u8; 64 * 48 * 4];
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            px[0] = (i % 251) as u8;
            px[1] = ((i * 3) % 251) as u8;
            px[2] = ((i * 7) % 251) as u8;
            px[3] = 255;
        }
        surface.write_rgba(&rgba).expect("write rgba to IOSurface");
        let readback = surface.read_rgba().expect("read back rgba from IOSurface");
        assert_eq!(readback, rgba);

        // Also verify PureRustRenderer publishes a non-zero IOSurfaceID when visible!
        let mut renderer =
            PureRustRenderer::new_visible(InstanceId::from("zyd-mac-vis"), 64, 64, false)
                .expect("create visible renderer");
        let desc = renderer
            .submit_commands(&[DrawCommand::Clear {
                color: ColorRgba::rgba(12, 34, 56, 255),
            }])
            .expect("submit");
        assert!(
            desc.io_surface_id.unwrap_or(0) > 0,
            "visible macOS renderer must publish non-zero IOSurfaceID"
        );

        // Switching to headless releases the IOSurface immediately.
        renderer.set_headless(true);
        assert_eq!(renderer.surface_descriptor().io_surface_id, None);
    }

    #[test]
    fn visible_gpu_preferred_path_renders_valid_pixels_and_releases_when_headless() {
        let mut renderer =
            PureRustRenderer::new_visible(InstanceId::from("zyd-gpu-dual"), 128, 128, true)
                .expect("create gpu-preferred renderer");

        let desc = renderer
            .submit_commands(&[
                DrawCommand::Clear {
                    color: ColorRgba::rgba(20, 30, 40, 255),
                },
                DrawCommand::FillRect {
                    rect: Rect::new(16, 16, 80, 80),
                    color: ColorRgba::rgba(240, 60, 20, 255),
                },
                DrawCommand::Circle {
                    center: Point { x: 96.0, y: 96.0 },
                    radius: 16.0,
                    color: ColorRgba::rgba(30, 200, 90, 255),
                },
                DrawCommand::Text {
                    text: "GPU".to_string(),
                    x: 16.0,
                    y: 96.0,
                    font_size: 14.0,
                    color: ColorRgba::rgba(255, 255, 255, 255),
                    bold: true,
                },
            ])
            .expect("submit commands on visible renderer");

        assert_eq!(desc.generation, 1);
        assert!(!desc.headless);
        assert_eq!(renderer.rasterize_count(), 1);

        let png = renderer.capture_png().expect("capture png");
        let (w, h, rgba) = decode_png_rgba(&png);
        assert_eq!((w, h), (128, 128));
        // Background corner
        assert_eq!(pixel_at(&rgba, w, 2, 2), [20, 30, 40, 255]);
        // Filled red-orange rectangle center
        assert_eq!(pixel_at(&rgba, w, 48, 48), [240, 60, 20, 255]);
        // Circle center
        assert_eq!(pixel_at(&rgba, w, 96, 96), [30, 200, 90, 255]);

        // Resize marks dirty and updates descriptor dimensions.
        renderer.resize(64, 96).expect("resize");
        assert!(renderer.is_dirty());
        assert_eq!(renderer.surface_descriptor().width, 64);
        assert_eq!(renderer.surface_descriptor().height, 96);

        // Switching to headless must release any allocated GPU context & IOSurface.
        renderer.set_headless(true);
        assert!(!renderer.has_gpu_context());
        assert!(!renderer.has_software_pixmap());
        assert_eq!(renderer.surface_descriptor().io_surface_id, None);
    }

    #[test]
    fn renders_rgba_image_command_with_rounded_corners_and_alpha() {
        let mut renderer =
            PureRustRenderer::new_headless(InstanceId::from("zyd-img"), 100, 100)
                .expect("create renderer");

        // 2x2 RGBA checkerboard: red, green, blue, yellow
        let img_rgba = vec![
            255, 0, 0, 255,   0, 255, 0, 255,
            0, 0, 255, 255,   255, 255, 0, 255,
        ];

        renderer
            .submit_commands(&[
                DrawCommand::Clear {
                    color: ColorRgba::rgba(10, 10, 10, 255),
                },
                DrawCommand::Image {
                    rect: Rect::new(10, 10, 90, 90),
                    width: 2,
                    height: 2,
                    rgba: img_rgba,
                    corner_radius: 12.0,
                },
            ])
            .expect("submit image command");

        let png = renderer.capture_png().expect("capture png");
        let png2 = renderer.capture_png().expect("cached capture png");
        assert_eq!(png, png2);
        assert_eq!(renderer.rasterize_count(), 1);

        let (w, h, rgba) = decode_png_rgba(&png);
        assert_eq!((w, h), (100, 100));
        // Outside rounded image -> dark background
        assert_eq!(pixel_at(&rgba, w, 2, 2), [10, 10, 10, 255]);
        // Top-left quadrant of image (inside corner) -> predominantly red
        let tl = pixel_at(&rgba, w, 24, 24);
        assert!(tl[0] > 180 && tl[1] < 80 && tl[2] < 80, "unexpected tl pixel: {tl:?}");
        // Bottom-right quadrant -> predominantly yellow
        let br = pixel_at(&rgba, w, 76, 76);
        assert!(br[0] > 180 && br[1] > 180 && br[2] < 80, "unexpected br pixel: {br:?}");
    }
}
