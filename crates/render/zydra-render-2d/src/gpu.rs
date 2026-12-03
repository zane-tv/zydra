//! Lazy Metal / `wgpu` + `vello` GPU rendering path for `zydra-render-2d`.
//!
//! This module is NEVER instantiated while a renderer is in headless mode, ensuring
//! zero GPU memory / VRAM overhead across 10–20 background headless Android instances.

use crate::software::glyph_bitmap_5x7;
use std::future::Future;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::mpsc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use vello::kurbo::{Affine, Circle, Line, Point as KPoint, Rect as KRect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions, Scene};
use zydra_abi::DrawCommand;
use zydra_types::{ColorRgba, ZydraError, ZydraResult};

/// Pure-std single-threaded executor for blocking on short `wgpu` adapter/device futures
/// without pulling extra async runtime dependencies into `zydra-render-2d`.
struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut pinned = Box::pin(future);
    loop {
        match Pin::as_mut(&mut pinned).poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => thread::park(),
        }
    }
}

struct GpuTarget {
    width: u32,
    height: u32,
    padded_bytes_per_row: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback_buffer: wgpu::Buffer,
}

impl GpuTarget {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let unpadded = width * 4;
        let padded_bytes_per_row = unpadded.div_ceil(align) * align;

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("zydra-vello-render-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("zydra-vello-readback"),
            size: u64::from(padded_bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Self {
            width,
            height,
            padded_bytes_per_row,
            texture,
            view,
            readback_buffer,
        }
    }
}

/// Lazily initialized Metal / `wgpu` + `vello` GPU context.
pub struct VelloGpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    scene: Scene,
    target: Option<GpuTarget>,
    adapter_name: String,
    backend: wgpu::Backend,
}

impl std::fmt::Debug for VelloGpuContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VelloGpuContext")
            .field("adapter_name", &self.adapter_name)
            .field("backend", &self.backend)
            .field(
                "target_size",
                &self.target.as_ref().map(|t| (t.width, t.height)),
            )
            .finish()
    }
}

impl VelloGpuContext {
    /// Probe the host GPU (Metal on macOS) and initialize a `vello` compute renderer.
    pub fn try_init() -> ZydraResult<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        #[cfg(target_os = "macos")]
        {
            desc.backends = wgpu::Backends::METAL;
        }
        let instance = wgpu::Instance::new(desc);

        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| ZydraError::Runtime(format!("no compatible wgpu adapter: {e}")))?;

        let info = adapter.get_info();
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("zydra-vello-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| ZydraError::Runtime(format!("wgpu request_device failed: {e}")))?;

        let renderer = Renderer::new(
            &device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: NonZeroUsize::new(1),
                pipeline_cache: None,
            },
        )
        .map_err(|e| ZydraError::Runtime(format!("vello Renderer::new failed: {e}")))?;

        tracing::info!(
            adapter = %info.name,
            backend = ?info.backend,
            "initialized lazy Vello GPU renderer"
        );

        Ok(Self {
            device,
            queue,
            renderer,
            scene: Scene::new(),
            target: None,
            adapter_name: info.name,
            backend: info.backend,
        })
    }

    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    pub fn backend(&self) -> wgpu::Backend {
        self.backend
    }

    /// Encode `commands` into a `vello::Scene`, execute on GPU, and return straight RGBA8 pixels.
    pub fn render_commands(
        &mut self,
        width: u32,
        height: u32,
        commands: &[DrawCommand],
    ) -> ZydraResult<Vec<u8>> {
        if width == 0 || height == 0 {
            return Err(ZydraError::Usage(format!(
                "GPU render target dimensions must be non-zero, got {width}x{height}"
            )));
        }

        let needs_target = match &self.target {
            Some(t) => t.width != width || t.height != height,
            None => true,
        };
        if needs_target {
            self.target = Some(GpuTarget::new(&self.device, width, height));
        }

        self.scene.reset();
        let base_color = encode_commands_to_scene(&mut self.scene, width, height, commands);

        let target = self
            .target
            .as_ref()
            .ok_or_else(|| ZydraError::Internal("missing GPU target".into()))?;

        self.renderer
            .render_to_texture(
                &self.device,
                &self.queue,
                &self.scene,
                &target.view,
                &RenderParams {
                    base_color,
                    width,
                    height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|e| ZydraError::Runtime(format!("vello render_to_texture failed: {e}")))?;

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("zydra-vello-readback-encoder"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(std::iter::once(encoder.finish()));

        let slice = target.readback_buffer.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|e| ZydraError::Runtime(format!("GPU readback channel failed: {e}")))?
            .map_err(|e| ZydraError::Runtime(format!("GPU buffer map_async failed: {e}")))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| ZydraError::Runtime(format!("GPU get_mapped_range failed: {e}")))?;
        let unpadded_row = (width as usize) * 4;
        let padded_row = target.padded_bytes_per_row as usize;
        let mut rgba = vec![0u8; unpadded_row * (height as usize)];
        for y in 0..height as usize {
            let src = &mapped[y * padded_row..y * padded_row + unpadded_row];
            let dst = &mut rgba[y * unpadded_row..(y + 1) * unpadded_row];
            dst.copy_from_slice(src);
        }
        drop(mapped);
        target.readback_buffer.unmap();

        Ok(rgba)
    }
}

#[derive(Clone, Copy)]
struct GpuCanvasState {
    transform: Affine,
    clip_depth: usize,
}

fn to_peniko_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn encode_commands_to_scene(
    scene: &mut Scene,
    width: u32,
    height: u32,
    commands: &[DrawCommand],
) -> Color {
    let mut base_color = Color::TRANSPARENT;
    let mut state_stack: Vec<GpuCanvasState> = Vec::with_capacity(8);
    let mut current = GpuCanvasState {
        transform: Affine::IDENTITY,
        clip_depth: 0,
    };

    let full_rect = KRect::new(0.0, 0.0, f64::from(width), f64::from(height));

    for (idx, cmd) in commands.iter().enumerate() {
        match cmd {
            DrawCommand::Clear { color } => {
                if idx == 0 && current.clip_depth == 0 {
                    base_color = to_peniko_color(*color);
                } else {
                    scene.fill(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        to_peniko_color(*color),
                        None,
                        &full_rect,
                    );
                }
            }
            DrawCommand::FillRect { rect, color } => {
                if rect.right > rect.left && rect.bottom > rect.top {
                    let r = KRect::new(
                        f64::from(rect.left),
                        f64::from(rect.top),
                        f64::from(rect.right),
                        f64::from(rect.bottom),
                    );
                    scene.fill(Fill::NonZero, current.transform, to_peniko_color(*color), None, &r);
                }
            }
            DrawCommand::StrokeRect {
                rect,
                color,
                stroke_width,
            } => {
                if rect.right > rect.left && rect.bottom > rect.top {
                    let r = KRect::new(
                        f64::from(rect.left),
                        f64::from(rect.top),
                        f64::from(rect.right),
                        f64::from(rect.bottom),
                    );
                    let stroke = Stroke::new(f64::from((*stroke_width).max(0.5)));
                    scene.stroke(&stroke, current.transform, to_peniko_color(*color), None, &r);
                }
            }
            DrawCommand::RoundRect {
                rect,
                radius,
                fill,
                stroke,
            } => {
                if rect.right > rect.left && rect.bottom > rect.top {
                    let rr = RoundedRect::new(
                        f64::from(rect.left),
                        f64::from(rect.top),
                        f64::from(rect.right),
                        f64::from(rect.bottom),
                        f64::from((*radius).max(0.0)),
                    );
                    if let Some(fill_color) = fill {
                        scene.fill(
                            Fill::NonZero,
                            current.transform,
                            to_peniko_color(*fill_color),
                            None,
                            &rr,
                        );
                    }
                    if let Some((stroke_color, stroke_width)) = stroke {
                        let st = Stroke::new(f64::from((*stroke_width).max(0.5)));
                        scene.stroke(
                            &st,
                            current.transform,
                            to_peniko_color(*stroke_color),
                            None,
                            &rr,
                        );
                    }
                }
            }
            DrawCommand::Circle {
                center,
                radius,
                color,
            } => {
                if *radius > 0.0 {
                    let circle = Circle::new(
                        KPoint::new(f64::from(center.x), f64::from(center.y)),
                        f64::from(*radius),
                    );
                    scene.fill(
                        Fill::NonZero,
                        current.transform,
                        to_peniko_color(*color),
                        None,
                        &circle,
                    );
                }
            }
            DrawCommand::Line {
                from,
                to,
                color,
                stroke_width,
            } => {
                let line = Line::new(
                    KPoint::new(f64::from(from.x), f64::from(from.y)),
                    KPoint::new(f64::from(to.x), f64::from(to.y)),
                );
                let st = Stroke::new(f64::from((*stroke_width).max(0.5)));
                scene.stroke(&st, current.transform, to_peniko_color(*color), None, &line);
            }
            DrawCommand::Text {
                text,
                x,
                y,
                font_size,
                color,
                bold,
            } => {
                if !text.is_empty() && *font_size > 0.0 {
                    encode_bitmap_text_to_scene(
                        scene,
                        current.transform,
                        text,
                        f64::from(*x),
                        f64::from(*y),
                        f64::from(*font_size),
                        to_peniko_color(*color),
                        *bold,
                    );
                }
            }
            DrawCommand::Image {
                rect,
                width: img_w,
                height: img_h,
                rgba,
                corner_radius,
            } => {
                if *img_w > 0 && *img_h > 0 && rect.right > rect.left && rect.bottom > rect.top {
                    let expected = (*img_w as usize)
                        .saturating_mul(*img_h as usize)
                        .saturating_mul(4);
                    if rgba.len() == expected {
                        let image_data = vello::peniko::ImageData {
                            data: vello::peniko::Blob::from(rgba.clone()),
                            format: vello::peniko::ImageFormat::Rgba8,
                            alpha_type: vello::peniko::ImageAlphaType::Alpha,
                            width: *img_w,
                            height: *img_h,
                        };
                        let brush = vello::peniko::ImageBrush::new(image_data);
                        let sx = f64::from(rect.width()) / f64::from(*img_w);
                        let sy = f64::from(rect.height()) / f64::from(*img_h);
                        let img_transform = current.transform
                            * Affine::translate((f64::from(rect.left), f64::from(rect.top)))
                            * Affine::scale_non_uniform(sx, sy);
                        if *corner_radius > 0.0 {
                            let rr = RoundedRect::new(
                                f64::from(rect.left),
                                f64::from(rect.top),
                                f64::from(rect.right),
                                f64::from(rect.bottom),
                                f64::from(*corner_radius),
                            );
                            scene.push_clip_layer(Fill::NonZero, current.transform, &rr);
                            scene.draw_image(&brush, img_transform);
                            scene.pop_layer();
                        } else {
                            scene.draw_image(&brush, img_transform);
                        }
                    }
                }
            }
            DrawCommand::ClipRect { rect } => {
                let r = KRect::new(
                    f64::from(rect.left),
                    f64::from(rect.top),
                    f64::from(rect.right.max(rect.left)),
                    f64::from(rect.bottom.max(rect.top)),
                );
                scene.push_clip_layer(Fill::NonZero, current.transform, &r);
                current.clip_depth += 1;
            }
            DrawCommand::Save => {
                state_stack.push(current);
            }
            DrawCommand::Restore => {
                if let Some(prev) = state_stack.pop() {
                    while current.clip_depth > prev.clip_depth {
                        scene.pop_layer();
                        current.clip_depth -= 1;
                    }
                    current = prev;
                }
            }
            DrawCommand::Translate { dx, dy } => {
                current.transform *= Affine::translate((f64::from(*dx), f64::from(*dy)));
            }
            DrawCommand::Scale { sx, sy } => {
                current.transform *= Affine::scale_non_uniform(f64::from(*sx), f64::from(*sy));
            }
        }
    }

    // Balance any remaining pushed clip layers so the Vello scene is always well-formed.
    while current.clip_depth > 0 {
        scene.pop_layer();
        current.clip_depth -= 1;
    }

    base_color
}

#[allow(clippy::too_many_arguments)]
fn encode_bitmap_text_to_scene(
    scene: &mut Scene,
    transform: Affine,
    text: &str,
    origin_x: f64,
    origin_y: f64,
    font_size: f64,
    color: Color,
    bold: bool,
) {
    let cell = (font_size / 7.0).max(1.0);
    let advance = cell * 6.0;
    let line_h = cell * 9.0;
    let stroke_w = if bold { cell * 1.35 } else { cell };

    let mut cx = origin_x;
    let mut cy = origin_y;

    for ch in text.chars() {
        if ch == '\n' {
            cx = origin_x;
            cy += line_h;
            continue;
        }
        let rows = glyph_bitmap_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    let x0 = cx + (rx as f64) * cell;
                    let y0 = cy + (ry as f64) * cell;
                    let quad = KRect::new(x0, y0, x0 + stroke_w, y0 + cell);
                    scene.fill(Fill::NonZero, transform, color, None, &quad);
                }
            }
        }
        cx += advance;
    }
}
