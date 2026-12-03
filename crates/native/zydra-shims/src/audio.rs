//! Headless-safe Android `AudioTrack` / OpenSL ES buffer sink shim.
//!
//! Tracks sample rate, channels, encoding, playback state, ring-buffered PCM frames, and
//! underruns completely in memory without touching host audio hardware or blocking headless
//! virtual device instances.

use parking_lot::Mutex;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use zydra_types::{ZydraError, ZydraResult};

/// PCM sample encoding matching Android `AudioFormat.ENCODING_PCM_*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEncoding {
    Pcm8Bit,
    Pcm16Bit,
    PcmFloat32,
}

impl AudioEncoding {
    pub const fn bytes_per_sample(self) -> usize {
        match self {
            Self::Pcm8Bit => 1,
            Self::Pcm16Bit => 2,
            Self::PcmFloat32 => 4,
        }
    }
}

/// Playback lifecycle state of a virtual `AudioTrack` / OpenSL ES player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioState {
    Stopped,
    Playing,
    Paused,
}

/// Configuration for creating a headless-safe [`AudioTrack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub encoding: AudioEncoding,
    pub buffer_frames: usize,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 2,
            encoding: AudioEncoding::Pcm16Bit,
            buffer_frames: 4_800, // 100 ms at 48 kHz
        }
    }
}

impl AudioConfig {
    pub const fn bytes_per_frame(&self) -> usize {
        (self.channels as usize) * self.encoding.bytes_per_sample()
    }

    pub fn validate(&self) -> ZydraResult<()> {
        if self.sample_rate < 4_000 || self.sample_rate > 192_000 {
            return Err(ZydraError::Usage(format!(
                "unsupported audio sample rate: {} Hz",
                self.sample_rate
            )));
        }
        if self.channels == 0 || self.channels > 8 {
            return Err(ZydraError::Usage(format!(
                "unsupported audio channel count: {}",
                self.channels
            )));
        }
        if self.buffer_frames == 0 {
            return Err(ZydraError::Usage("audio buffer_frames must be > 0".into()));
        }
        Ok(())
    }
}

/// Snapshot of runtime counters and configuration for a single [`AudioTrack`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioTrackStats {
    pub sample_rate: u32,
    pub channels: u16,
    pub bytes_per_frame: usize,
    pub state: AudioState,
    pub buffered_frames: usize,
    pub capacity_frames: usize,
    pub total_frames_written: u64,
    pub total_frames_consumed: u64,
    pub dropped_frames: u64,
    pub underruns: u64,
    pub volume_left: f32,
    pub volume_right: f32,
}

struct AudioTrackInner {
    state: AudioState,
    buffer: VecDeque<u8>,
    capacity_bytes: usize,
    bytes_per_frame: usize,
    total_frames_written: u64,
    total_frames_consumed: u64,
    dropped_frames: u64,
    underruns: u64,
    volume_left: f32,
    volume_right: f32,
}

/// Non-blocking headless PCM sink emulating Android `AudioTrack` / OpenSL ES buffer queues.
pub struct AudioTrack {
    id: u32,
    config: AudioConfig,
    inner: Mutex<AudioTrackInner>,
}

impl AudioTrack {
    pub fn new(id: u32, config: AudioConfig) -> ZydraResult<Self> {
        config.validate()?;
        let bytes_per_frame = config.bytes_per_frame();
        let capacity_bytes = config.buffer_frames * bytes_per_frame;
        Ok(Self {
            id,
            config,
            inner: Mutex::new(AudioTrackInner {
                state: AudioState::Stopped,
                buffer: VecDeque::with_capacity(capacity_bytes.min(65_536)),
                capacity_bytes,
                bytes_per_frame,
                total_frames_written: 0,
                total_frames_consumed: 0,
                dropped_frames: 0,
                underruns: 0,
                volume_left: 1.0,
                volume_right: 1.0,
            }),
        })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn config(&self) -> AudioConfig {
        self.config
    }

    pub fn play(&self) {
        self.inner.lock().state = AudioState::Playing;
    }

    pub fn pause(&self) {
        let mut g = self.inner.lock();
        if g.state == AudioState::Playing {
            g.state = AudioState::Paused;
        }
    }

    pub fn stop(&self) {
        let mut g = self.inner.lock();
        g.state = AudioState::Stopped;
        g.buffer.clear();
    }

    pub fn flush(&self) {
        self.inner.lock().buffer.clear();
    }

    pub fn set_volume(&self, left: f32, right: f32) {
        let mut g = self.inner.lock();
        g.volume_left = left.clamp(0.0, 1.0);
        g.volume_right = right.clamp(0.0, 1.0);
    }

    /// Write raw PCM bytes without blocking. Excess bytes drop the oldest buffered frames so
    /// headless apps never deadlock waiting for a hardware DAC.
    pub fn write_pcm(&self, pcm_bytes: &[u8]) -> ZydraResult<usize> {
        let mut g = self.inner.lock();
        let bpf = g.bytes_per_frame;
        if pcm_bytes.len() % bpf != 0 {
            return Err(ZydraError::Usage(format!(
                "PCM write length {} is not aligned to frame size {} bytes",
                pcm_bytes.len(),
                bpf
            )));
        }

        let incoming_frames = (pcm_bytes.len() / bpf) as u64;
        g.total_frames_written += incoming_frames;

        if pcm_bytes.len() >= g.capacity_bytes {
            // Keep only the newest `capacity_bytes` tail.
            let prev_frames = (g.buffer.len() / bpf) as u64;
            let overflow_frames = ((pcm_bytes.len() - g.capacity_bytes) / bpf) as u64;
            g.dropped_frames += prev_frames + overflow_frames;
            g.buffer.clear();
            let tail = &pcm_bytes[pcm_bytes.len() - g.capacity_bytes..];
            g.buffer.extend(tail);
            return Ok(pcm_bytes.len());
        }

        let needed = g.buffer.len() + pcm_bytes.len();
        if needed > g.capacity_bytes {
            let excess = needed - g.capacity_bytes;
            let drop_frames = excess.div_ceil(bpf);
            let drop_bytes = (drop_frames * bpf).min(g.buffer.len());
            g.buffer.drain(..drop_bytes);
            g.dropped_frames += (drop_bytes / bpf) as u64;
        }

        g.buffer.extend(pcm_bytes);
        Ok(pcm_bytes.len())
    }

    /// Convenience helper for writing interleaved signed 16-bit PCM samples.
    pub fn write_pcm_i16(&self, samples: &[i16]) -> ZydraResult<usize> {
        if self.config.encoding != AudioEncoding::Pcm16Bit {
            return Err(ZydraError::Usage(
                "write_pcm_i16 requires AudioEncoding::Pcm16Bit".into(),
            ));
        }
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for &s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        self.write_pcm(&bytes)
    }

    /// Consume `frames` from the buffer sink.
    ///
    /// If playing and fewer frames are buffered than requested, increments `underruns` and pads
    /// the remainder with silence (`0x00`) without blocking.
    pub fn drain_frames(&self, frames: usize) -> Vec<u8> {
        let mut g = self.inner.lock();
        let total_bytes = frames * g.bytes_per_frame;
        let mut out = vec![0u8; total_bytes];

        if g.state != AudioState::Playing || total_bytes == 0 {
            return out;
        }

        let available = g.buffer.len().min(total_bytes);
        for dst in out.iter_mut().take(available) {
            *dst = g.buffer.pop_front().unwrap_or(0);
        }

        g.total_frames_consumed += (available / g.bytes_per_frame) as u64;
        if available < total_bytes {
            g.underruns += 1;
        }
        out
    }

    pub fn stats(&self) -> AudioTrackStats {
        let g = self.inner.lock();
        AudioTrackStats {
            sample_rate: self.config.sample_rate,
            channels: self.config.channels,
            bytes_per_frame: g.bytes_per_frame,
            state: g.state,
            buffered_frames: g.buffer.len() / g.bytes_per_frame,
            capacity_frames: self.config.buffer_frames,
            total_frames_written: g.total_frames_written,
            total_frames_consumed: g.total_frames_consumed,
            dropped_frames: g.dropped_frames,
            underruns: g.underruns,
            volume_left: g.volume_left,
            volume_right: g.volume_right,
        }
    }
}

/// Registry managing all active headless `AudioTrack` / OpenSL ES streams for an instance.
pub struct AudioShim {
    next_id: AtomicU32,
    tracks: Mutex<HashMap<u32, Arc<AudioTrack>>>,
}

impl Default for AudioShim {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioShim {
    pub fn new() -> Self {
        Self {
            next_id: AtomicU32::new(1),
            tracks: Mutex::new(HashMap::new()),
        }
    }

    pub fn create_track(&self, config: AudioConfig) -> ZydraResult<Arc<AudioTrack>> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let track = Arc::new(AudioTrack::new(id, config)?);
        self.tracks.lock().insert(id, Arc::clone(&track));
        Ok(track)
    }

    pub fn get_track(&self, id: u32) -> Option<Arc<AudioTrack>> {
        self.tracks.lock().get(&id).cloned()
    }

    pub fn release_track(&self, id: u32) -> bool {
        if let Some(track) = self.tracks.lock().remove(&id) {
            track.stop();
            true
        } else {
            false
        }
    }

    pub fn active_track_count(&self) -> usize {
        self.tracks.lock().len()
    }

    pub fn total_underruns(&self) -> u64 {
        self.tracks
            .lock()
            .values()
            .map(|t| t.stats().underruns)
            .sum()
    }
}
