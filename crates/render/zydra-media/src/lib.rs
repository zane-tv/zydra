//! Pure-Rust media encoding, screen recording, virtual camera, and bidirectional clipboard
//! bridge (`zydra-media`) for Zydra.
//!
//! Implements [`zydra_abi::MediaController`] via [`ZydraMediaController`]:
//! - [`encoding`]: Real RGBA -> PNG (`png` crate) and JPEG / thumbnail (`image` crate) encoders.
//! - [`recorder`]: Per-instance frame recording session manager writing valid ISO BMFF
//!   (MJPEG-in-MP4) files + `.meta.json` sidecars with zero external ffmpeg requirement.
//! - [`camera`]: [`VirtualCameraFeed`] generating synthetic test patterns and exposing a
//!   macOS host webcam forwarding hook ([`HostWebcamHook`]).
//! - [`clipboard`]: Bidirectional macOS clipboard bridge ([`MacOsClipboard`]) with an
//!   isolated [`InMemoryClipboard`] backend for side-effect-free unit tests.

pub mod camera;
pub mod clipboard;
pub mod encoding;
pub mod recorder;

pub use camera::{
    generate_pattern_rgba, CameraFrame, HostCameraDevice, HostWebcamHook, MacOsWebcamHook,
    TestPattern, VirtualCameraFeed,
};
pub use clipboard::{ClipboardBackend, ClipboardSyncBridge, InMemoryClipboard, MacOsClipboard};
pub use encoding::{
    encode_jpeg_thumbnail, encode_rgba_to_jpeg, encode_rgba_to_png, fit_thumbnail_dimensions,
    validate_rgba_buffer,
};
pub use recorder::{
    sidecar_path_for, RecordingManager, RecordingSummary, DEFAULT_RECORDING_JPEG_QUALITY,
};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use zydra_abi::MediaController;
use zydra_types::ZydraResult;

/// Production media controller implementing [`zydra_abi::MediaController`].
#[derive(Debug)]
pub struct ZydraMediaController {
    recorder: RecordingManager,
    clipboard: ClipboardSyncBridge,
}

impl Default for ZydraMediaController {
    fn default() -> Self {
        Self::new()
    }
}

impl ZydraMediaController {
    /// Create a media controller wired to the native host clipboard
    /// (`MacOsClipboard` on macOS, `InMemoryClipboard` elsewhere).
    pub fn new() -> Self {
        #[cfg(target_os = "macos")]
        let backend: Arc<dyn ClipboardBackend> = Arc::new(MacOsClipboard::new());
        #[cfg(not(target_os = "macos"))]
        let backend: Arc<dyn ClipboardBackend> = Arc::new(InMemoryClipboard::new());

        Self::with_clipboard(backend)
    }

    /// Create a media controller backed by a custom [`ClipboardBackend`].
    pub fn with_clipboard(backend: Arc<dyn ClipboardBackend>) -> Self {
        Self {
            recorder: RecordingManager::new(),
            clipboard: ClipboardSyncBridge::new(backend),
        }
    }

    /// Create a media controller with an isolated [`InMemoryClipboard`] that never touches
    /// the host macOS clipboard (ideal for unit & integration tests).
    pub fn new_for_testing() -> Self {
        Self::with_clipboard(Arc::new(InMemoryClipboard::new()))
    }

    /// Encode RGBA8 pixels to JPEG bytes (`quality` in `1..=100`).
    pub fn encode_rgba_to_jpeg(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
        quality: u8,
    ) -> ZydraResult<Vec<u8>> {
        encoding::encode_rgba_to_jpeg(width, height, rgba, quality)
    }

    /// Downscale RGBA8 pixels into a lightweight aspect-preserving JPEG thumbnail for fleet grids.
    pub fn encode_jpeg_thumbnail(
        &self,
        width: u32,
        height: u32,
        rgba: &[u8],
        max_width: u32,
        max_height: u32,
        quality: u8,
    ) -> ZydraResult<(u32, u32, Vec<u8>)> {
        encoding::encode_jpeg_thumbnail(width, height, rgba, max_width, max_height, quality)
    }

    /// Push a timestamped RGBA8 video frame into an active recording session for `instance`.
    pub fn push_frame(
        &self,
        instance: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
        timestamp_ms: u64,
    ) -> ZydraResult<usize> {
        self.recorder
            .push_frame(instance, width, height, rgba, timestamp_ms)
    }

    /// Check whether `instance` currently has an active screen recording session.
    pub fn is_recording(&self, instance: &str) -> bool {
        self.recorder.is_recording(instance)
    }

    /// Stop an active recording and return the full [`RecordingSummary`].
    pub fn stop_recording_with_summary(&self, instance: &str) -> ZydraResult<RecordingSummary> {
        self.recorder.stop_recording_with_summary(instance)
    }

    /// Access the underlying bidirectional [`ClipboardSyncBridge`].
    pub fn clipboard_bridge(&self) -> &ClipboardSyncBridge {
        &self.clipboard
    }

    /// Access the underlying [`RecordingManager`].
    pub fn recording_manager(&self) -> &RecordingManager {
        &self.recorder
    }

    /// Create a new [`VirtualCameraFeed`] configured with the given resolution and pattern.
    pub fn create_virtual_camera(
        &self,
        width: u32,
        height: u32,
        pattern: TestPattern,
    ) -> ZydraResult<VirtualCameraFeed> {
        VirtualCameraFeed::new(width, height, pattern)
    }
}

impl MediaController for ZydraMediaController {
    fn encode_rgba_to_png(&self, width: u32, height: u32, rgba: &[u8]) -> ZydraResult<Vec<u8>> {
        encoding::encode_rgba_to_png(width, height, rgba)
    }

    fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        self.recorder.start_recording(instance, output_path)
    }

    fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        self.recorder.stop_recording(instance)
    }

    fn clipboard_get(&self) -> ZydraResult<String> {
        self.clipboard.host_get()
    }

    fn clipboard_set(&self, text: &str) -> ZydraResult<()> {
        self.clipboard.host_set(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zydra_types::ColorRgba;

    fn assert_send_sync<T: Send + Sync>() {}

    fn sample_gradient_rgba(width: u32, height: u32) -> Vec<u8> {
        generate_pattern_rgba(width, height, TestPattern::AnimatedGradient, 1)
    }

    #[test]
    fn media_controller_is_send_and_sync() {
        assert_send_sync::<ZydraMediaController>();
        assert_send_sync::<VirtualCameraFeed>();
        assert_send_sync::<ClipboardSyncBridge>();
    }

    #[test]
    fn encodes_valid_png_and_jpeg_thumbnails() {
        let controller = ZydraMediaController::new_for_testing();
        let rgba = sample_gradient_rgba(120, 240);

        // PNG encoding + decode verification
        let png_bytes = controller
            .encode_rgba_to_png(120, 240, &rgba)
            .expect("encode png");
        assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");
        let decoder = png::Decoder::new(std::io::Cursor::new(&png_bytes));
        let mut reader = decoder.read_info().expect("read png info");
        let mut decoded = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut decoded).expect("decode png frame");
        assert_eq!((info.width, info.height), (120, 240));
        assert_eq!(&decoded[..rgba.len()], &rgba[..]);

        // Full-res JPEG encoding verification
        let jpeg_bytes = controller
            .encode_rgba_to_jpeg(120, 240, &rgba, 80)
            .expect("encode jpeg");
        assert_eq!(&jpeg_bytes[0..2], &[0xFF, 0xD8]); // JPEG SOI marker
        assert_eq!(&jpeg_bytes[jpeg_bytes.len() - 2..], &[0xFF, 0xD9]); // JPEG EOI marker

        // Aspect-preserving JPEG thumbnail verification (120x240 -> 60x120 inside 120x120 box)
        let (tw, th, thumb_bytes) = controller
            .encode_jpeg_thumbnail(120, 240, &rgba, 120, 120, 75)
            .expect("encode jpeg thumbnail");
        assert_eq!((tw, th), (60, 120));
        assert_eq!(&thumb_bytes[0..2], &[0xFF, 0xD8]);
        let decoded_thumb = image::load_from_memory_with_format(&thumb_bytes, image::ImageFormat::Jpeg)
            .expect("decode jpeg thumbnail");
        assert_eq!((decoded_thumb.width(), decoded_thumb.height()), (60, 120));
    }

    #[test]
    fn recording_start_push_stop_produces_valid_mp4_and_sidecar() {
        let dir = tempfile::tempdir().expect("create tempdir");
        let output_mp4 = dir.path().join("session.mp4");
        let controller = ZydraMediaController::new_for_testing();

        controller
            .start_recording("zyd-rec-1", &output_mp4)
            .expect("start recording");
        assert!(controller.is_recording("zyd-rec-1"));

        // Duplicate start on same instance must fail cleanly with Busy.
        assert!(controller.start_recording("zyd-rec-1", &output_mp4).is_err());

        for i in 0..4u64 {
            let rgba = generate_pattern_rgba(96, 64, TestPattern::SmpteColorBars, i);
            let count = controller
                .push_frame("zyd-rec-1", 96, 64, &rgba, i * 33)
                .expect("push frame");
            assert_eq!(count, (i + 1) as usize);
        }

        let summary = controller
            .stop_recording_with_summary("zyd-rec-1")
            .expect("stop recording");
        assert!(!controller.is_recording("zyd-rec-1"));
        assert_eq!(summary.output_path, output_mp4);
        assert_eq!(summary.frame_count, 4);
        assert_eq!((summary.width, summary.height), (96, 64));
        assert_eq!(summary.duration_ms, 132);
        assert!(summary.file_size_bytes > 200);

        // Verify valid ISO BMFF MP4 top-level box structure: ftyp -> mdat -> moov
        let bytes = std::fs::read(&output_mp4).expect("read mp4");
        assert_eq!(bytes.len() as u64, summary.file_size_bytes);
        let mut cursor = 0usize;
        let mut top_boxes = Vec::new();
        while cursor + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[cursor..cursor + 4].try_into().unwrap()) as usize;
            let tag = std::str::from_utf8(&bytes[cursor + 4..cursor + 8]).unwrap();
            assert!(size >= 8 && cursor + size <= bytes.len());
            top_boxes.push(tag.to_string());
            cursor += size;
        }
        assert_eq!(cursor, bytes.len(), "MP4 boxes must cover exact file length");
        assert_eq!(top_boxes, vec!["ftyp", "mdat", "moov"]);

        // Verify metadata sidecar file exists and contains accurate fields.
        let meta = std::fs::read_to_string(&summary.sidecar_path).expect("read sidecar");
        assert!(meta.contains("\"instance\": \"zyd-rec-1\""));
        assert!(meta.contains("\"codec\": \"mjpeg\""));
        assert!(meta.contains("\"frame_count\": 4"));
    }

    #[test]
    fn recording_zero_frames_still_produces_valid_nonempty_mp4() {
        let dir = tempfile::tempdir().expect("tempdir");
        let output_mp4 = dir.path().join("empty_session.mp4");
        let controller = ZydraMediaController::new_for_testing();

        controller
            .start_recording("zyd-zero", &output_mp4)
            .expect("start");
        let path = controller.stop_recording("zyd-zero").expect("stop");
        assert_eq!(path, output_mp4);

        let bytes = std::fs::read(&output_mp4).expect("read mp4");
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[4..8], b"ftyp");
    }

    #[test]
    fn virtual_camera_generates_patterns_and_supports_host_webcam_hook() {
        let feed = VirtualCameraFeed::new(64, 48, TestPattern::SmpteColorBars)
            .expect("create virtual camera");

        let f0 = feed.next_frame().expect("frame 0");
        let f1 = feed.next_frame().expect("frame 1");
        assert_eq!((f0.width, f0.height), (64, 48));
        assert_eq!(f0.rgba.len(), 64 * 48 * 4);
        assert_eq!(f0.frame_index, 0);
        assert_eq!(f1.frame_index, 1);
        // Animated scanline moves between frame 0 and frame 1.
        assert_ne!(f0.rgba, f1.rgba);

        // Switch to Solid pattern and verify exact color.
        feed.set_pattern(TestPattern::Solid(ColorRgba::rgba(11, 22, 33, 255)));
        let solid = feed.next_frame().expect("solid frame");
        assert_eq!(&solid.rgba[0..4], &[11, 22, 33, 255]);

        // Attach macOS host webcam hook metadata and verify discovery interface.
        let hook = Arc::new(MacOsWebcamHook::new());
        hook.register_device(HostCameraDevice {
            id: "facetime-hd-0".into(),
            name: "FaceTime HD Camera".into(),
            width: 1280,
            height: 720,
            fps: 30,
        });
        feed.attach_host_webcam(hook, Some("facetime-hd-0".into()));
        let cams = feed.list_host_cameras();
        assert_eq!(cams.len(), 1);
        assert_eq!(cams[0].name, "FaceTime HD Camera");

        // External fixture frame injection overrides synthetic pattern.
        let custom = vec![99u8; 64 * 48 * 4];
        feed.push_external_frame(custom.clone())
            .expect("push external");
        let injected = feed.next_frame().expect("injected frame");
        assert_eq!(injected.rgba, custom);
        feed.clear_external_frame();
    }

    #[test]
    fn clipboard_roundtrip_and_bidirectional_bridge_are_isolated_from_host() {
        let mem = Arc::new(InMemoryClipboard::with_initial("initial-host"));
        let controller = ZydraMediaController::with_clipboard(mem.clone());

        assert_eq!(controller.clipboard_get().unwrap(), "initial-host");

        // Pull from host -> Android
        let pulled = controller
            .clipboard_bridge()
            .pull_host_to_android()
            .unwrap();
        assert_eq!(pulled.as_deref(), Some("initial-host"));
        assert_eq!(controller.clipboard_bridge().android_text(), "initial-host");

        // Second pull with no host change returns None (echo suppression).
        assert_eq!(
            controller
                .clipboard_bridge()
                .pull_host_to_android()
                .unwrap(),
            None
        );

        // Push from Android -> host
        controller
            .clipboard_bridge()
            .push_android_to_host("copied-in-android-app")
            .unwrap();
        assert_eq!(controller.clipboard_get().unwrap(), "copied-in-android-app");
        assert_eq!(mem.get_text().unwrap(), "copied-in-android-app");

        // Standard MediaController::clipboard_set roundtrip
        controller.clipboard_set("hello zydra 🚀").unwrap();
        assert_eq!(controller.clipboard_get().unwrap(), "hello zydra 🚀");
    }
}
