//! Real PNG (`png` crate) and JPEG / thumbnail (`image` crate) frame encoders.

use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{ExtendedColorType, RgbaImage};
use zydra_types::{ZydraError, ZydraResult};

/// Validate dimensions and RGBA8 byte slice length.
pub fn validate_rgba_buffer(width: u32, height: u32, rgba: &[u8]) -> ZydraResult<()> {
    if width == 0 || height == 0 {
        return Err(ZydraError::Usage(format!(
            "image dimensions must be non-zero, got {width}x{height}"
        )));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| ZydraError::Internal("image buffer size overflow".into()))?;
    if rgba.len() != expected {
        return Err(ZydraError::Usage(format!(
            "RGBA length mismatch: expected {expected} bytes for {width}x{height}, got {}",
            rgba.len()
        )));
    }
    Ok(())
}

/// Encode straight RGBA8 pixels to valid PNG bytes using the `png` crate.
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> ZydraResult<Vec<u8>> {
    validate_rgba_buffer(width, height, rgba)?;

    let mut out = Vec::with_capacity(rgba.len() / 4 + 128);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|e| ZydraError::Internal(format!("png header encoding failed: {e}")))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| ZydraError::Internal(format!("png frame encoding failed: {e}")))?;
    }
    Ok(out)
}

/// Convert RGBA8 pixels to packed RGB8 (dropping alpha) for JPEG encoding.
fn rgba_to_rgb(rgba: &[u8]) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((rgba.len() / 4) * 3);
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    rgb
}

/// Encode straight RGBA8 pixels to JPEG bytes at the requested quality (`1..=100`).
pub fn encode_rgba_to_jpeg(
    width: u32,
    height: u32,
    rgba: &[u8],
    quality: u8,
) -> ZydraResult<Vec<u8>> {
    validate_rgba_buffer(width, height, rgba)?;
    let clamped_quality = quality.clamp(1, 100);
    let rgb = rgba_to_rgb(rgba);

    let mut out = Vec::with_capacity(rgb.len() / 8 + 1024);
    let mut encoder = JpegEncoder::new_with_quality(&mut out, clamped_quality);
    encoder
        .encode(&rgb, width, height, ExtendedColorType::Rgb8)
        .map_err(|e| ZydraError::Internal(format!("JPEG encoding failed: {e}")))?;
    Ok(out)
}

/// Compute aspect-ratio-preserving thumbnail dimensions fitting within `max_width x max_height`.
pub fn fit_thumbnail_dimensions(
    width: u32,
    height: u32,
    max_width: u32,
    max_height: u32,
) -> (u32, u32) {
    if width <= max_width && height <= max_height {
        return (width, height);
    }
    let scale_w = f64::from(max_width) / f64::from(width);
    let scale_h = f64::from(max_height) / f64::from(height);
    let scale = scale_w.min(scale_h);
    let out_w = ((f64::from(width) * scale).round() as u32).max(1);
    let out_h = ((f64::from(height) * scale).round() as u32).max(1);
    (out_w, out_h)
}

/// Downscale an RGBA8 frame to fit inside `max_width x max_height` (preserving aspect ratio)
/// and encode a lightweight JPEG thumbnail for fleet previews.
///
/// Returns `(thumb_width, thumb_height, jpeg_bytes)`.
pub fn encode_jpeg_thumbnail(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_width: u32,
    max_height: u32,
    quality: u8,
) -> ZydraResult<(u32, u32, Vec<u8>)> {
    validate_rgba_buffer(width, height, rgba)?;
    if max_width == 0 || max_height == 0 {
        return Err(ZydraError::Usage(format!(
            "thumbnail max dimensions must be non-zero, got {max_width}x{max_height}"
        )));
    }

    let (tw, th) = fit_thumbnail_dimensions(width, height, max_width, max_height);
    if tw == width && th == height {
        let bytes = encode_rgba_to_jpeg(width, height, rgba, quality)?;
        return Ok((tw, th, bytes));
    }

    let img = RgbaImage::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| ZydraError::Internal("failed to wrap RGBA image buffer".into()))?;
    let resized = imageops::resize(&img, tw, th, FilterType::Triangle);
    let bytes = encode_rgba_to_jpeg(tw, th, resized.as_raw(), quality)?;
    Ok((tw, th, bytes))
}
