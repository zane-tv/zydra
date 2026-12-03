//! Ultra-low-RAM software 2D rasterizer powered by `tiny-skia` and `cosmic-text`,
//! with a built-in crisp 5x7 bitmap font fallback when system fonts are unavailable.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap,
    PremultipliedColorU8, Rect as SkiaRect, Stroke, Transform,
};
use zydra_abi::DrawCommand;
use zydra_types::{ColorRgba, Rect, ZydraError, ZydraResult};

/// Axis-aligned device-space clip bounds in pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClipBounds {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl ClipBounds {
    fn full(width: u32, height: u32) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        }
    }

    fn intersect(self, other: Self) -> Self {
        let left = self.left.max(other.left);
        let top = self.top.max(other.top);
        let right = self.right.min(other.right).max(left);
        let bottom = self.bottom.min(other.bottom).max(top);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
}

#[derive(Debug, Clone, Copy)]
struct CanvasState {
    transform: Transform,
    clip: Option<ClipBounds>,
}

/// On-demand software 2D rasterizer that keeps memory usage minimal until a frame
/// actually needs to be rasterized.
pub struct SoftwareRasterizer {
    pixmap: Option<Pixmap>,
    font_system: Option<FontSystem>,
    swash_cache: SwashCache,
    use_system_fonts: bool,
}

impl Default for SoftwareRasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareRasterizer {
    pub fn new() -> Self {
        Self {
            pixmap: None,
            font_system: None,
            swash_cache: SwashCache::new(),
            use_system_fonts: true,
        }
    }

    /// Disable system font loading (forces the built-in deterministic 5x7 bitmap fallback).
    pub fn set_use_system_fonts(&mut self, enabled: bool) {
        self.use_system_fonts = enabled;
        if !enabled {
            self.font_system = None;
        }
    }

    /// Release the backing pixmap to reclaim RAM when idle or headless.
    pub fn release_buffers(&mut self) {
        self.pixmap = None;
    }

    /// Returns true if a software pixmap is currently allocated.
    pub fn has_allocated_pixmap(&self) -> bool {
        self.pixmap.is_some()
    }

    /// Rasterize a full command list into a straight RGBA8 pixel buffer of size `width * height * 4`.
    pub fn rasterize(
        &mut self,
        width: u32,
        height: u32,
        commands: &[DrawCommand],
    ) -> ZydraResult<Vec<u8>> {
        if width == 0 || height == 0 {
            return Err(ZydraError::Usage(format!(
                "render target dimensions must be non-zero, got {width}x{height}"
            )));
        }

        let needs_alloc = match &self.pixmap {
            Some(pm) => pm.width() != width || pm.height() != height,
            None => true,
        };
        if needs_alloc {
            let pm = Pixmap::new(width, height).ok_or_else(|| {
                ZydraError::ResourceExhausted(format!(
                    "failed to allocate {width}x{height} tiny-skia pixmap"
                ))
            })?;
            self.pixmap = Some(pm);
        }

        let mut pixmap = self
            .pixmap
            .take()
            .ok_or_else(|| ZydraError::Internal("missing software pixmap".into()))?;

        // Start from transparent black before replaying the frame command list.
        pixmap.fill(Color::TRANSPARENT);

        let mut state_stack: Vec<CanvasState> = Vec::with_capacity(8);
        let mut current = CanvasState {
            transform: Transform::identity(),
            clip: None,
        };
        let mut clip_mask: Option<Mask> = None;

        for cmd in commands {
            match cmd {
                DrawCommand::Clear { color } => {
                    if let Some(clip) = current.clip {
                        if !clip.is_empty() {
                            if let Some(rect) = SkiaRect::from_ltrb(
                                clip.left as f32,
                                clip.top as f32,
                                clip.right as f32,
                                clip.bottom as f32,
                            ) {
                                let mut paint = paint_from_rgba(*color);
                                paint.blend_mode = tiny_skia::BlendMode::Source;
                                pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                            }
                        }
                    } else {
                        pixmap.fill(skia_color(*color));
                    }
                }
                DrawCommand::FillRect { rect, color } => {
                    if let Some(sk_rect) = to_skia_rect(*rect) {
                        let paint = paint_from_rgba(*color);
                        pixmap.fill_rect(sk_rect, &paint, current.transform, clip_mask.as_ref());
                    }
                }
                DrawCommand::StrokeRect {
                    rect,
                    color,
                    stroke_width,
                } => {
                    if let Some(sk_rect) = to_skia_rect(*rect) {
                        let path = PathBuilder::from_rect(sk_rect);
                        let paint = paint_from_rgba(*color);
                        let stroke = Stroke {
                            width: (*stroke_width).max(0.5),
                            line_cap: LineCap::Square,
                            line_join: LineJoin::Miter,
                            ..Stroke::default()
                        };
                        pixmap.stroke_path(
                            &path,
                            &paint,
                            &stroke,
                            current.transform,
                            clip_mask.as_ref(),
                        );
                    }
                }
                DrawCommand::RoundRect {
                    rect,
                    radius,
                    fill,
                    stroke,
                } => {
                    if let Some(path) = build_round_rect_path(*rect, *radius) {
                        if let Some(fill_color) = fill {
                            let paint = paint_from_rgba(*fill_color);
                            pixmap.fill_path(
                                &path,
                                &paint,
                                FillRule::Winding,
                                current.transform,
                                clip_mask.as_ref(),
                            );
                        }
                        if let Some((stroke_color, stroke_width)) = stroke {
                            let paint = paint_from_rgba(*stroke_color);
                            let sk_stroke = Stroke {
                                width: (*stroke_width).max(0.5),
                                line_cap: LineCap::Round,
                                line_join: LineJoin::Round,
                                ..Stroke::default()
                            };
                            pixmap.stroke_path(
                                &path,
                                &paint,
                                &sk_stroke,
                                current.transform,
                                clip_mask.as_ref(),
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
                        if let Some(path) = PathBuilder::from_circle(center.x, center.y, *radius) {
                            let paint = paint_from_rgba(*color);
                            pixmap.fill_path(
                                &path,
                                &paint,
                                FillRule::Winding,
                                current.transform,
                                clip_mask.as_ref(),
                            );
                        }
                    }
                }
                DrawCommand::Line {
                    from,
                    to,
                    color,
                    stroke_width,
                } => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(from.x, from.y);
                    pb.line_to(to.x, to.y);
                    if let Some(path) = pb.finish() {
                        let paint = paint_from_rgba(*color);
                        let stroke = Stroke {
                            width: (*stroke_width).max(0.5),
                            line_cap: LineCap::Round,
                            line_join: LineJoin::Round,
                            ..Stroke::default()
                        };
                        pixmap.stroke_path(
                            &path,
                            &paint,
                            &stroke,
                            current.transform,
                            clip_mask.as_ref(),
                        );
                    }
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
                        let effective_clip = current
                            .clip
                            .unwrap_or_else(|| ClipBounds::full(width, height));
                        if !effective_clip.is_empty() {
                            self.draw_text(
                                &mut pixmap,
                                text,
                                *x,
                                *y,
                                *font_size,
                                *color,
                                *bold,
                                current.transform,
                                effective_clip,
                            );
                        }
                    }
                }
                DrawCommand::Image {
                    rect,
                    width: img_w,
                    height: img_h,
                    rgba,
                    corner_radius,
                } => {
                    if *img_w > 0 && *img_h > 0 && rect.width() > 0 && rect.height() > 0 {
                        let expected = (*img_w as usize)
                            .saturating_mul(*img_h as usize)
                            .saturating_mul(4);
                        if rgba.len() == expected {
                            if let Some(src_pm) = straight_rgba_to_pixmap(*img_w, *img_h, rgba) {
                                if let Some(path) = build_round_rect_path(*rect, *corner_radius) {
                                    let sx = (rect.width() as f32) / (*img_w as f32);
                                    let sy = (rect.height() as f32) / (*img_h as f32);
                                    let pat_transform = Transform::from_row(
                                        sx,
                                        0.0,
                                        0.0,
                                        sy,
                                        rect.left as f32,
                                        rect.top as f32,
                                    );
                                    let paint = Paint {
                                        anti_alias: true,
                                        shader: tiny_skia::Pattern::new(
                                            src_pm.as_ref(),
                                            tiny_skia::SpreadMode::Pad,
                                            tiny_skia::FilterQuality::Bilinear,
                                            1.0,
                                            pat_transform,
                                        ),
                                        ..Paint::default()
                                    };
                                    pixmap.fill_path(
                                        &path,
                                        &paint,
                                        FillRule::Winding,
                                        current.transform,
                                        clip_mask.as_ref(),
                                    );
                                }
                            }
                        }
                    }
                }
                DrawCommand::ClipRect { rect } => {
                    let transformed = transform_rect_to_clip(*rect, current.transform, width, height);
                    current.clip = Some(match current.clip {
                        Some(existing) => existing.intersect(transformed),
                        None => transformed,
                    });
                    clip_mask = build_clip_mask(width, height, current.clip);
                }
                DrawCommand::Save => {
                    state_stack.push(current);
                }
                DrawCommand::Restore => {
                    if let Some(prev) = state_stack.pop() {
                        current = prev;
                        clip_mask = build_clip_mask(width, height, current.clip);
                    }
                }
                DrawCommand::Translate { dx, dy } => {
                    current.transform = current.transform.pre_translate(*dx, *dy);
                }
                DrawCommand::Scale { sx, sy } => {
                    current.transform = current.transform.pre_scale(*sx, *sy);
                }
            }
        }

        let rgba = pixmap_to_straight_rgba(&pixmap);
        self.pixmap = Some(pixmap);
        Ok(rgba)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        font_size: f32,
        color: ColorRgba,
        bold: bool,
        transform: Transform,
        clip: ClipBounds,
    ) {
        let scale_x = transform.sx.abs().max(0.01);
        let scale_y = transform.sy.abs().max(0.01);
        let effective_size = (font_size * scale_y).clamp(4.0, 256.0);
        let origin_x = x * transform.sx + transform.tx;
        let origin_y = y * transform.sy + transform.ty;

        let mut drew_any_pixel = false;
        if self.use_system_fonts {
            drew_any_pixel = self.draw_text_cosmic(
                pixmap,
                text,
                origin_x,
                origin_y,
                effective_size,
                color,
                bold,
                clip,
            );
        }

        if !drew_any_pixel {
            draw_text_bitmap_fallback(
                pixmap,
                text,
                origin_x,
                origin_y,
                font_size * scale_x,
                effective_size,
                color,
                bold,
                clip,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_cosmic(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        origin_x: f32,
        origin_y: f32,
        font_size: f32,
        color: ColorRgba,
        bold: bool,
        clip: ClipBounds,
    ) -> bool {
        let font_system = self.font_system.get_or_insert_with(FontSystem::new);
        if font_system.db().faces().next().is_none() {
            return false;
        }

        let line_height = (font_size * 1.25).max(font_size + 2.0);
        let metrics = Metrics::new(font_size, line_height);
        let mut buffer = Buffer::new(font_system, metrics);
        let max_w = (pixmap.width() as f32 - origin_x).max(font_size * 4.0);
        buffer.set_size(font_system, Some(max_w), None);

        let attrs = Attrs::new()
            .family(Family::SansSerif)
            .weight(if bold { Weight::BOLD } else { Weight::NORMAL });
        buffer.set_text(font_system, text, &attrs, Shaping::Advanced);
        buffer.shape_until_scroll(font_system, false);

        let mut drew_any = false;
        let pm_w = pixmap.width() as i32;
        let pm_h = pixmap.height() as i32;
        let pixels = pixmap.pixels_mut();

        for run in buffer.layout_runs() {
            let line_y = origin_y + run.line_y;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((origin_x, line_y), 1.0);
                let Some(image) = self.swash_cache.get_image(font_system, physical.cache_key)
                else {
                    continue;
                };
                let gx = physical.x + image.placement.left;
                let gy = physical.y - image.placement.top;
                let gw = image.placement.width as i32;
                let gh = image.placement.height as i32;

                match image.content {
                    SwashContent::Mask => {
                        for row in 0..gh {
                            let py = gy + row;
                            if py < 0 || py >= pm_h {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col;
                                if px < 0 || px >= pm_w || !clip.contains(px, py) {
                                    continue;
                                }
                                let cov = image.data[(row * gw + col) as usize];
                                if cov == 0 {
                                    continue;
                                }
                                let eff_alpha = ((color.a as u16 * cov as u16) / 255) as u8;
                                if eff_alpha > 0 {
                                    blend_pixel(
                                        &mut pixels[(py * pm_w + px) as usize],
                                        color.r,
                                        color.g,
                                        color.b,
                                        eff_alpha,
                                    );
                                    drew_any = true;
                                }
                            }
                        }
                    }
                    SwashContent::Color => {
                        for row in 0..gh {
                            let py = gy + row;
                            if py < 0 || py >= pm_h {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col;
                                if px < 0 || px >= pm_w || !clip.contains(px, py) {
                                    continue;
                                }
                                let idx = ((row * gw + col) as usize) * 4;
                                let (r, g, b, a) = (
                                    image.data[idx],
                                    image.data[idx + 1],
                                    image.data[idx + 2],
                                    image.data[idx + 3],
                                );
                                let eff_alpha = ((a as u16 * color.a as u16) / 255) as u8;
                                if eff_alpha > 0 {
                                    blend_pixel(&mut pixels[(py * pm_w + px) as usize], r, g, b, eff_alpha);
                                    drew_any = true;
                                }
                            }
                        }
                    }
                    SwashContent::SubpixelMask => {
                        for row in 0..gh {
                            let py = gy + row;
                            if py < 0 || py >= pm_h {
                                continue;
                            }
                            for col in 0..gw {
                                let px = gx + col;
                                if px < 0 || px >= pm_w || !clip.contains(px, py) {
                                    continue;
                                }
                                let idx = ((row * gw + col) as usize) * 3;
                                let cov = ((image.data[idx] as u16
                                    + image.data[idx + 1] as u16
                                    + image.data[idx + 2] as u16)
                                    / 3) as u8;
                                let eff_alpha = ((color.a as u16 * cov as u16) / 255) as u8;
                                if eff_alpha > 0 {
                                    blend_pixel(
                                        &mut pixels[(py * pm_w + px) as usize],
                                        color.r,
                                        color.g,
                                        color.b,
                                        eff_alpha,
                                    );
                                    drew_any = true;
                                }
                            }
                        }
                    }
                }
            }
        }

        drew_any
    }
}

/// Convert a straight RGBA8 pixel slice into a premultiplied `tiny_skia::Pixmap`.
fn straight_rgba_to_pixmap(width: u32, height: u32, rgba: &[u8]) -> Option<Pixmap> {
    let size = tiny_skia::IntSize::from_wh(width, height)?;
    let mut premul = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        let a = px[3];
        if a == 0 {
            premul.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            premul.extend_from_slice(&[px[0], px[1], px[2], 255]);
        } else {
            let a_u = u32::from(a);
            let r = ((u32::from(px[0]) * a_u + 127) / 255).min(a_u) as u8;
            let g = ((u32::from(px[1]) * a_u + 127) / 255).min(a_u) as u8;
            let b = ((u32::from(px[2]) * a_u + 127) / 255).min(a_u) as u8;
            premul.extend_from_slice(&[r, g, b, a]);
        }
    }
    Pixmap::from_vec(premul, size)
}

/// Convert a premultiplied `tiny_skia::Pixmap` into straight RGBA8 bytes.
pub fn pixmap_to_straight_rgba(pixmap: &Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixmap.data().len());
    for px in pixmap.pixels() {
        let a = px.alpha();
        if a == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            out.extend_from_slice(&[px.red(), px.green(), px.blue(), 255]);
        } else {
            let a_u32 = u32::from(a);
            let r = ((u32::from(px.red()) * 255 + a_u32 / 2) / a_u32).min(255) as u8;
            let g = ((u32::from(px.green()) * 255 + a_u32 / 2) / a_u32).min(255) as u8;
            let b = ((u32::from(px.blue()) * 255 + a_u32 / 2) / a_u32).min(255) as u8;
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    out
}

/// Encode straight RGBA8 pixels to PNG bytes using the `png` crate.
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> ZydraResult<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| ZydraError::Internal("PNG buffer size overflow".into()))?;
    if width == 0 || height == 0 || rgba.len() != expected {
        return Err(ZydraError::Usage(format!(
            "invalid RGBA buffer for PNG encoding ({width}x{height}, len={})",
            rgba.len()
        )));
    }

    let mut out = Vec::with_capacity(rgba.len() / 4 + 128);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| ZydraError::Internal(format!("png header write failed: {e}")))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| ZydraError::Internal(format!("png image write failed: {e}")))?;
    }
    Ok(out)
}

fn skia_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn paint_from_rgba(c: ColorRgba) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color(skia_color(c));
    paint.anti_alias = true;
    paint
}

fn to_skia_rect(rect: Rect) -> Option<SkiaRect> {
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return None;
    }
    SkiaRect::from_ltrb(
        rect.left as f32,
        rect.top as f32,
        rect.right as f32,
        rect.bottom as f32,
    )
}

fn transform_rect_to_clip(rect: Rect, transform: Transform, width: u32, height: u32) -> ClipBounds {
    let corners = [
        (rect.left as f32, rect.top as f32),
        (rect.right as f32, rect.top as f32),
        (rect.right as f32, rect.bottom as f32),
        (rect.left as f32, rect.bottom as f32),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (cx, cy) in corners {
        let tx = cx * transform.sx + cy * transform.kx + transform.tx;
        let ty = cx * transform.ky + cy * transform.sy + transform.ty;
        min_x = min_x.min(tx);
        min_y = min_y.min(ty);
        max_x = max_x.max(tx);
        max_y = max_y.max(ty);
    }
    let bounds = ClipBounds {
        left: min_x.floor() as i32,
        top: min_y.floor() as i32,
        right: max_x.ceil() as i32,
        bottom: max_y.ceil() as i32,
    };
    ClipBounds::full(width, height).intersect(bounds)
}

fn build_clip_mask(width: u32, height: u32, clip: Option<ClipBounds>) -> Option<Mask> {
    let clip = clip?;
    let mut mask = Mask::new(width, height)?;
    if !clip.is_empty() {
        if let Some(sk_rect) = SkiaRect::from_ltrb(
            clip.left as f32,
            clip.top as f32,
            clip.right as f32,
            clip.bottom as f32,
        ) {
            let path = PathBuilder::from_rect(sk_rect);
            mask.fill_path(&path, FillRule::Winding, false, Transform::identity());
        }
    }
    Some(mask)
}

/// Construct a smooth rounded rectangle path using cubic Bézier quarter-circle arcs.
fn build_round_rect_path(rect: Rect, radius: f32) -> Option<Path> {
    let sk_rect = to_skia_rect(rect)?;
    let r = radius
        .max(0.0)
        .min(sk_rect.width() * 0.5)
        .min(sk_rect.height() * 0.5);
    if r <= 0.001 {
        return Some(PathBuilder::from_rect(sk_rect));
    }

    // Standard kappa constant for quarter-circle cubic Bézier approximation.
    const KAPPA: f32 = 0.552_284_8;
    let k = r * KAPPA;
    let l = sk_rect.left();
    let t = sk_rect.top();
    let ri = sk_rect.right();
    let b = sk_rect.bottom();

    let mut pb = PathBuilder::new();
    pb.move_to(l + r, t);
    pb.line_to(ri - r, t);
    pb.cubic_to(ri - r + k, t, ri, t + r - k, ri, t + r);
    pb.line_to(ri, b - r);
    pb.cubic_to(ri, b - r + k, ri - r + k, b, ri - r, b);
    pb.line_to(l + r, b);
    pb.cubic_to(l + r - k, b, l, b - r + k, l, b - r);
    pb.line_to(l, t + r);
    pb.cubic_to(l, t + r - k, l + r - k, t, l + r, t);
    pb.close();
    pb.finish()
}

/// Porter-Duff SourceOver alpha blend of straight RGBA `(r, g, b, a)` onto premultiplied `dst`.
#[inline]
fn blend_pixel(dst: &mut PremultipliedColorU8, sr: u8, sg: u8, sb: u8, sa: u8) {
    if sa == 0 {
        return;
    }
    if sa == 255 {
        if let Some(p) = PremultipliedColorU8::from_rgba(sr, sg, sb, 255) {
            *dst = p;
        }
        return;
    }
    let sa_u = u32::from(sa);
    let inv = 255 - sa_u;
    let sr_p = (u32::from(sr) * sa_u + 127) / 255;
    let sg_p = (u32::from(sg) * sa_u + 127) / 255;
    let sb_p = (u32::from(sb) * sa_u + 127) / 255;

    let out_a = (sa_u + (u32::from(dst.alpha()) * inv + 127) / 255).min(255) as u8;
    let out_r = (sr_p + (u32::from(dst.red()) * inv + 127) / 255).min(u32::from(out_a)) as u8;
    let out_g = (sg_p + (u32::from(dst.green()) * inv + 127) / 255).min(u32::from(out_a)) as u8;
    let out_b = (sb_p + (u32::from(dst.blue()) * inv + 127) / 255).min(u32::from(out_a)) as u8;

    if let Some(p) = PremultipliedColorU8::from_rgba(out_r, out_g, out_b, out_a) {
        *dst = p;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_bitmap_fallback(
    pixmap: &mut Pixmap,
    text: &str,
    origin_x: f32,
    origin_y: f32,
    width_size: f32,
    height_size: f32,
    color: ColorRgba,
    bold: bool,
    clip: ClipBounds,
) {
    let cell_w = ((width_size / 7.0).max(1.0)).round() as i32;
    let cell_h = ((height_size / 7.0).max(1.0)).round() as i32;
    let advance_x = cell_w * 6;
    let line_h = cell_h * 9;

    let pm_w = pixmap.width() as i32;
    let pm_h = pixmap.height() as i32;
    let pixels = pixmap.pixels_mut();

    let mut cursor_x = origin_x.round() as i32;
    let mut cursor_y = origin_y.round() as i32;

    for ch in text.chars() {
        if ch == '\n' {
            cursor_x = origin_x.round() as i32;
            cursor_y += line_h;
            continue;
        }
        let rows = glyph_bitmap_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) == 0 {
                    continue;
                }
                let extra_bold = if bold { 1 } else { 0 };
                let x0 = cursor_x + rx * cell_w;
                let y0 = cursor_y + (ry as i32) * cell_h;
                for dy in 0..cell_h {
                    let py = y0 + dy;
                    if py < 0 || py >= pm_h {
                        continue;
                    }
                    for dx in 0..(cell_w + extra_bold) {
                        let px = x0 + dx;
                        if px >= 0 && px < pm_w && clip.contains(px, py) {
                            blend_pixel(
                                &mut pixels[(py * pm_w + px) as usize],
                                color.r,
                                color.g,
                                color.b,
                                color.a,
                            );
                        }
                    }
                }
            }
        }
        cursor_x += advance_x;
    }
}

/// Compact built-in 5x7 ASCII bitmap font (MSB = leftmost pixel, 5 bits wide x 7 rows tall).
pub(crate) fn glyph_bitmap_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '"' => [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00],
        '#' => [0x0A, 0x1F, 0x0A, 0x0A, 0x1F, 0x0A, 0x00],
        '$' => [0x04, 0x0F, 0x14, 0x0E, 0x05, 0x1E, 0x04],
        '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
        '&' => [0x0C, 0x12, 0x14, 0x08, 0x15, 0x12, 0x0D],
        '\'' => [0x04, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '*' => [0x00, 0x04, 0x15, 0x0E, 0x15, 0x04, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '/' => [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x06, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        ';' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x08],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        '\\' => [0x10, 0x10, 0x08, 0x04, 0x02, 0x01, 0x01],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '^' => [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        _ => [0x1F, 0x11, 0x15, 0x15, 0x15, 0x11, 0x1F],
    }
}
