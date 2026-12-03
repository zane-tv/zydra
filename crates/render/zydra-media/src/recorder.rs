//! Frame recording session manager and pure-Rust ISO BMFF (MJPEG-in-MP4) muxer + metadata sidecar.

use crate::encoding::encode_rgba_to_jpeg;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use zydra_types::{ZydraError, ZydraResult};

/// Default JPEG quality used for recorded video frames.
pub const DEFAULT_RECORDING_JPEG_QUALITY: u8 = 82;

/// Default frame duration (33 ms ≈ 30 fps) used for single-frame or trailing samples.
const DEFAULT_FRAME_DELTA_MS: u32 = 33;

/// Summary returned when a recording session finishes cleanly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingSummary {
    pub instance: String,
    pub output_path: PathBuf,
    pub sidecar_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frame_count: usize,
    pub duration_ms: u64,
    pub file_size_bytes: u64,
    pub codec: String,
}

#[derive(Debug, Clone)]
struct RecordedFrame {
    timestamp_ms: u64,
    jpeg_bytes: Vec<u8>,
}

struct RecordingSession {
    instance: String,
    output_path: PathBuf,
    width: u32,
    height: u32,
    jpeg_quality: u8,
    frames: Vec<RecordedFrame>,
}

/// Thread-safe manager tracking active screen recording sessions across Android instances.
pub struct RecordingManager {
    sessions: Mutex<HashMap<String, RecordingSession>>,
    jpeg_quality: u8,
}

impl Default for RecordingManager {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for RecordingManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordingManager")
            .field("active_sessions", &self.sessions.lock().len())
            .field("jpeg_quality", &self.jpeg_quality)
            .finish()
    }
}

impl RecordingManager {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            jpeg_quality: DEFAULT_RECORDING_JPEG_QUALITY,
        }
    }

    pub fn with_jpeg_quality(jpeg_quality: u8) -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            jpeg_quality: jpeg_quality.clamp(1, 100),
        }
    }

    /// Begin recording frames for `instance` targeting `output_path`.
    pub fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        if instance.is_empty() {
            return Err(ZydraError::Usage("instance name must not be empty".into()));
        }
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut sessions = self.sessions.lock();
        if sessions.contains_key(instance) {
            return Err(ZydraError::Busy(format!(
                "recording already active for instance '{instance}'"
            )));
        }

        sessions.insert(
            instance.to_string(),
            RecordingSession {
                instance: instance.to_string(),
                output_path: output_path.to_path_buf(),
                width: 0,
                height: 0,
                jpeg_quality: self.jpeg_quality,
                frames: Vec::new(),
            },
        );
        Ok(())
    }

    /// Encode an RGBA8 frame and append it to an active recording session.
    ///
    /// Returns the total frame count recorded so far for this session.
    pub fn push_frame(
        &self,
        instance: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
        timestamp_ms: u64,
    ) -> ZydraResult<usize> {
        let quality = {
            let sessions = self.sessions.lock();
            sessions
                .get(instance)
                .map(|s| s.jpeg_quality)
                .ok_or_else(|| {
                    ZydraError::NotFound(format!(
                        "no active recording session for instance '{instance}'"
                    ))
                })?
        };

        let jpeg_bytes = encode_rgba_to_jpeg(width, height, rgba, quality)?;
        self.push_jpeg_frame(instance, width, height, jpeg_bytes, timestamp_ms)
    }

    /// Append a pre-encoded JPEG frame to an active recording session.
    pub fn push_jpeg_frame(
        &self,
        instance: &str,
        width: u32,
        height: u32,
        jpeg_bytes: Vec<u8>,
        timestamp_ms: u64,
    ) -> ZydraResult<usize> {
        if width == 0 || height == 0 || jpeg_bytes.is_empty() {
            return Err(ZydraError::Usage(
                "recorded frame must have non-zero dimensions and non-empty payload".into(),
            ));
        }

        let mut sessions = self.sessions.lock();
        let session = sessions.get_mut(instance).ok_or_else(|| {
            ZydraError::NotFound(format!(
                "no active recording session for instance '{instance}'"
            ))
        })?;

        if session.width == 0 && session.height == 0 {
            session.width = width;
            session.height = height;
        }
        session.frames.push(RecordedFrame {
            timestamp_ms,
            jpeg_bytes,
        });
        Ok(session.frames.len())
    }

    pub fn is_recording(&self, instance: &str) -> bool {
        self.sessions.lock().contains_key(instance)
    }

    pub fn active_frame_count(&self, instance: &str) -> Option<usize> {
        self.sessions.lock().get(instance).map(|s| s.frames.len())
    }

    /// Finalize the active recording for `instance`, flushing a valid MJPEG-in-MP4 file
    /// and a JSON metadata sidecar, and returning the output file path.
    pub fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        Ok(self.stop_recording_with_summary(instance)?.output_path)
    }

    /// Finalize the active recording for `instance` and return full [`RecordingSummary`] details.
    pub fn stop_recording_with_summary(&self, instance: &str) -> ZydraResult<RecordingSummary> {
        let mut session = self.sessions.lock().remove(instance).ok_or_else(|| {
            ZydraError::NotFound(format!(
                "no active recording session for instance '{instance}'"
            ))
        })?;

        // Guarantee a valid non-empty MP4 even if stop_recording is invoked before any frame arrives.
        if session.frames.is_empty() {
            let fallback_w = if session.width > 0 { session.width } else { 64 };
            let fallback_h = if session.height > 0 { session.height } else { 64 };
            let mut black_rgba = vec![0u8; (fallback_w as usize) * (fallback_h as usize) * 4];
            for px in black_rgba.chunks_exact_mut(4) {
                px[3] = 255;
            }
            let jpeg = encode_rgba_to_jpeg(fallback_w, fallback_h, &black_rgba, session.jpeg_quality)?;
            session.width = fallback_w;
            session.height = fallback_h;
            session.frames.push(RecordedFrame {
                timestamp_ms: 0,
                jpeg_bytes: jpeg,
            });
        }

        let (mp4_bytes, duration_ms) = build_mjpeg_mp4(session.width, session.height, &session.frames)?;
        let mut file = File::create(&session.output_path)?;
        file.write_all(&mp4_bytes)?;
        file.flush()?;

        let sidecar_path = sidecar_path_for(&session.output_path);
        let sidecar_json = format_metadata_sidecar(
            &session.instance,
            &session.output_path,
            session.width,
            session.height,
            &session.frames,
            duration_ms,
            mp4_bytes.len() as u64,
        );
        fs::write(&sidecar_path, sidecar_json)?;

        Ok(RecordingSummary {
            instance: session.instance,
            output_path: session.output_path,
            sidecar_path,
            width: session.width,
            height: session.height,
            frame_count: session.frames.len(),
            duration_ms,
            file_size_bytes: mp4_bytes.len() as u64,
            codec: "mjpeg".to_string(),
        })
    }
}

/// Compute the metadata sidecar path (`<file>.meta.json`) associated with a recording file.
pub fn sidecar_path_for(output_path: &Path) -> PathBuf {
    let mut os = output_path.as_os_str().to_os_string();
    os.push(".meta.json");
    PathBuf::from(os)
}

fn format_metadata_sidecar(
    instance: &str,
    output_path: &Path,
    width: u32,
    height: u32,
    frames: &[RecordedFrame],
    duration_ms: u64,
    file_size_bytes: u64,
) -> String {
    let esc = |s: &str| {
        s.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\r', "\\r")
    };
    let timestamps: Vec<String> = frames.iter().map(|f| f.timestamp_ms.to_string()).collect();
    let sizes: Vec<String> = frames.iter().map(|f| f.jpeg_bytes.len().to_string()).collect();
    format!(
        "{{\n  \"instance\": \"{}\",\n  \"output_path\": \"{}\",\n  \"container\": \"mp4\",\n  \"codec\": \"mjpeg\",\n  \"width\": {},\n  \"height\": {},\n  \"frame_count\": {},\n  \"duration_ms\": {},\n  \"file_size_bytes\": {},\n  \"timestamps_ms\": [{}],\n  \"frame_sizes_bytes\": [{}]\n}}\n",
        esc(instance),
        esc(&output_path.to_string_lossy()),
        width,
        height,
        frames.len(),
        duration_ms,
        file_size_bytes,
        timestamps.join(", "),
        sizes.join(", "),
    )
}

// =============================================================================
// Minimal Spec-Compliant ISO BMFF / QuickTime MJPEG-in-MP4 Muxer
// =============================================================================

fn write_box(box_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let total_len = (8 + payload.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(box_type);
    out.extend_from_slice(payload);
    out
}

fn write_full_box(box_type: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
    let total_len = (12 + payload.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(box_type);
    let vf = (u32::from(version) << 24) | (flags & 0x00FF_FFFF);
    out.extend_from_slice(&vf.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn write_unity_matrix(buf: &mut Vec<u8>) {
    let matrix: [u32; 9] = [
        0x0001_0000,
        0,
        0,
        0,
        0x0001_0000,
        0,
        0,
        0,
        0x4000_0000,
    ];
    for v in matrix {
        buf.extend_from_slice(&v.to_be_bytes());
    }
}

fn build_ftyp() -> Vec<u8> {
    let mut payload = Vec::with_capacity(24);
    payload.extend_from_slice(b"isom"); // major_brand
    payload.extend_from_slice(&0x0000_0200u32.to_be_bytes()); // minor_version
    payload.extend_from_slice(b"isom");
    payload.extend_from_slice(b"iso2");
    payload.extend_from_slice(b"mp41");
    payload.extend_from_slice(b"qt  ");
    write_box(b"ftyp", &payload)
}

fn build_mvhd(timescale: u32, duration: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(96);
    p.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    p.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    p.extend_from_slice(&timescale.to_be_bytes());
    p.extend_from_slice(&duration.to_be_bytes());
    p.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    p.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
    p.extend_from_slice(&[0u8; 10]); // reserved
    write_unity_matrix(&mut p);
    p.extend_from_slice(&[0u8; 24]); // pre_defined
    p.extend_from_slice(&2u32.to_be_bytes()); // next_track_id
    write_full_box(b"mvhd", 0, 0, &p)
}

fn build_tkhd(duration: u32, width: u32, height: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(80);
    p.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    p.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    p.extend_from_slice(&1u32.to_be_bytes()); // track_id = 1
    p.extend_from_slice(&0u32.to_be_bytes()); // reserved
    p.extend_from_slice(&duration.to_be_bytes());
    p.extend_from_slice(&[0u8; 8]); // reserved
    p.extend_from_slice(&0u16.to_be_bytes()); // layer
    p.extend_from_slice(&0u16.to_be_bytes()); // alternate_group
    p.extend_from_slice(&0u16.to_be_bytes()); // volume (video = 0)
    p.extend_from_slice(&0u16.to_be_bytes()); // reserved
    write_unity_matrix(&mut p);
    p.extend_from_slice(&(width << 16).to_be_bytes()); // fixed 16.16 width
    p.extend_from_slice(&(height << 16).to_be_bytes()); // fixed 16.16 height
    // flags: 0x000003 = track_enabled | track_in_movie
    write_full_box(b"tkhd", 0, 0x0000_0003, &p)
}

fn build_mdhd(timescale: u32, duration: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(20);
    p.extend_from_slice(&0u32.to_be_bytes()); // creation_time
    p.extend_from_slice(&0u32.to_be_bytes()); // modification_time
    p.extend_from_slice(&timescale.to_be_bytes());
    p.extend_from_slice(&duration.to_be_bytes());
    p.extend_from_slice(&0x55C4u16.to_be_bytes()); // language = "und"
    p.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
    write_full_box(b"mdhd", 0, 0, &p)
}

fn build_hdlr() -> Vec<u8> {
    let mut p = Vec::with_capacity(32);
    p.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
    p.extend_from_slice(b"vide"); // handler_type
    p.extend_from_slice(&[0u8; 12]); // reserved
    p.extend_from_slice(b"Zydra Video\0");
    write_full_box(b"hdlr", 0, 0, &p)
}

fn build_vmhd() -> Vec<u8> {
    let p = [0u8; 8]; // graphicsmode=0, opcolor=[0,0,0]
    write_full_box(b"vmhd", 0, 1, &p)
}

fn build_dinf() -> Vec<u8> {
    let url = write_full_box(b"url ", 0, 1, &[]);
    let mut dref_payload = Vec::with_capacity(4 + url.len());
    dref_payload.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
    dref_payload.extend_from_slice(&url);
    let dref = write_full_box(b"dref", 0, 0, &dref_payload);
    write_box(b"dinf", &dref)
}

fn build_stsd_jpeg(width: u32, height: u32) -> Vec<u8> {
    let mut entry = Vec::with_capacity(78);
    entry.extend_from_slice(&[0u8; 6]); // reserved
    entry.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index = 1
    entry.extend_from_slice(&[0u8; 16]); // pre_defined & reserved
    entry.extend_from_slice(&(width as u16).to_be_bytes());
    entry.extend_from_slice(&(height as u16).to_be_bytes());
    entry.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // horizresolution = 72 dpi
    entry.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // vertresolution = 72 dpi
    entry.extend_from_slice(&0u32.to_be_bytes()); // reserved
    entry.extend_from_slice(&1u16.to_be_bytes()); // frame_count = 1

    // 32-byte Pascal compressorname string ("Motion JPEG")
    let mut compressor = [0u8; 32];
    let label = b"Motion JPEG";
    compressor[0] = label.len() as u8;
    compressor[1..=label.len()].copy_from_slice(label);
    entry.extend_from_slice(&compressor);

    entry.extend_from_slice(&0x0018u16.to_be_bytes()); // depth = 24
    entry.extend_from_slice(&(-1i16).to_be_bytes()); // pre_defined = -1

    let jpeg_box = write_box(b"jpeg", &entry);
    let mut stsd_payload = Vec::with_capacity(4 + jpeg_box.len());
    stsd_payload.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
    stsd_payload.extend_from_slice(&jpeg_box);
    write_full_box(b"stsd", 0, 0, &stsd_payload)
}

fn build_stts(deltas: &[u32]) -> Vec<u8> {
    let mut p = Vec::with_capacity(4 + deltas.len() * 8);
    p.extend_from_slice(&(deltas.len() as u32).to_be_bytes());
    for &delta in deltas {
        p.extend_from_slice(&1u32.to_be_bytes()); // sample_count = 1
        p.extend_from_slice(&delta.to_be_bytes()); // sample_delta
    }
    write_full_box(b"stts", 0, 0, &p)
}

fn build_stsc() -> Vec<u8> {
    let mut p = Vec::with_capacity(16);
    p.extend_from_slice(&1u32.to_be_bytes()); // entry_count = 1
    p.extend_from_slice(&1u32.to_be_bytes()); // first_chunk = 1
    p.extend_from_slice(&1u32.to_be_bytes()); // samples_per_chunk = 1
    p.extend_from_slice(&1u32.to_be_bytes()); // sample_description_index = 1
    write_full_box(b"stsc", 0, 0, &p)
}

fn build_stsz(sizes: &[u32]) -> Vec<u8> {
    let mut p = Vec::with_capacity(8 + sizes.len() * 4);
    p.extend_from_slice(&0u32.to_be_bytes()); // variable sample_size
    p.extend_from_slice(&(sizes.len() as u32).to_be_bytes());
    for &sz in sizes {
        p.extend_from_slice(&sz.to_be_bytes());
    }
    write_full_box(b"stsz", 0, 0, &p)
}

fn build_stco(offsets: &[u32]) -> Vec<u8> {
    let mut p = Vec::with_capacity(4 + offsets.len() * 4);
    p.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
    for &off in offsets {
        p.extend_from_slice(&off.to_be_bytes());
    }
    write_full_box(b"stco", 0, 0, &p)
}

fn build_mjpeg_mp4(width: u32, height: u32, frames: &[RecordedFrame]) -> ZydraResult<(Vec<u8>, u64)> {
    let ftyp = build_ftyp();
    let mdat_payload_start = ftyp.len() + 8;

    let mut mdat_payload = Vec::new();
    let mut chunk_offsets = Vec::with_capacity(frames.len());
    let mut sample_sizes = Vec::with_capacity(frames.len());

    for frame in frames {
        let offset = mdat_payload_start + mdat_payload.len();
        let off_u32 = u32::try_from(offset).map_err(|_| {
            ZydraError::ResourceExhausted("recording exceeds 32-bit MP4 stco offset limit".into())
        })?;
        let sz_u32 = u32::try_from(frame.jpeg_bytes.len()).map_err(|_| {
            ZydraError::ResourceExhausted("single recorded frame exceeds 4 GiB".into())
        })?;
        chunk_offsets.push(off_u32);
        sample_sizes.push(sz_u32);
        mdat_payload.extend_from_slice(&frame.jpeg_bytes);
    }
    let mdat = write_box(b"mdat", &mdat_payload);

    // Compute per-frame sample deltas in 1000 Hz (millisecond) timescale.
    let mut deltas = Vec::with_capacity(frames.len());
    for i in 0..frames.len() {
        let delta = if i + 1 < frames.len() {
            let diff = frames[i + 1]
                .timestamp_ms
                .saturating_sub(frames[i].timestamp_ms);
            u32::try_from(diff).unwrap_or(DEFAULT_FRAME_DELTA_MS).max(1)
        } else if let Some(&last_d) = deltas.last() {
            last_d
        } else {
            DEFAULT_FRAME_DELTA_MS
        };
        deltas.push(delta);
    }
    let total_duration_ms: u64 = deltas.iter().map(|&d| u64::from(d)).sum();
    let duration_u32 = u32::try_from(total_duration_ms).unwrap_or(u32::MAX);
    let timescale = 1000u32;

    let mut stbl_payload = Vec::new();
    stbl_payload.extend_from_slice(&build_stsd_jpeg(width, height));
    stbl_payload.extend_from_slice(&build_stts(&deltas));
    stbl_payload.extend_from_slice(&build_stsc());
    stbl_payload.extend_from_slice(&build_stsz(&sample_sizes));
    stbl_payload.extend_from_slice(&build_stco(&chunk_offsets));
    let stbl = write_box(b"stbl", &stbl_payload);

    let mut minf_payload = Vec::new();
    minf_payload.extend_from_slice(&build_vmhd());
    minf_payload.extend_from_slice(&build_dinf());
    minf_payload.extend_from_slice(&stbl);
    let minf = write_box(b"minf", &minf_payload);

    let mut mdia_payload = Vec::new();
    mdia_payload.extend_from_slice(&build_mdhd(timescale, duration_u32));
    mdia_payload.extend_from_slice(&build_hdlr());
    mdia_payload.extend_from_slice(&minf);
    let mdia = write_box(b"mdia", &mdia_payload);

    let mut trak_payload = Vec::new();
    trak_payload.extend_from_slice(&build_tkhd(duration_u32, width, height));
    trak_payload.extend_from_slice(&mdia);
    let trak = write_box(b"trak", &trak_payload);

    let mut moov_payload = Vec::new();
    moov_payload.extend_from_slice(&build_mvhd(timescale, duration_u32));
    moov_payload.extend_from_slice(&trak);
    let moov = write_box(b"moov", &moov_payload);

    let mut mp4 = Vec::with_capacity(ftyp.len() + mdat.len() + moov.len());
    mp4.extend_from_slice(&ftyp);
    mp4.extend_from_slice(&mdat);
    mp4.extend_from_slice(&moov);

    Ok((mp4, total_duration_ms))
}
