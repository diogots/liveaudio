pub mod dsp;
pub mod engine;
pub mod pitch;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

/// Output WASAPI share mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WasapiMode {
    /// Bypasses Windows audio mixer/enhancements — strongest L/R isolation for live shows.
    Exclusive,
    /// Shared with Windows audio mixer — fallback if Exclusive is unavailable or device is busy.
    Shared,
}

impl WasapiMode {
    pub fn label(self) -> &'static str {
        match self {
            WasapiMode::Exclusive => "WASAPI Exclusive",
            WasapiMode::Shared => "WASAPI Shared",
        }
    }
}

/// Information about a Windows audio playback device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Playback transport state reported via atomics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TransportState {
    Stopped = 0,
    Playing = 1,
    FadingOut = 2,
}

impl TransportState {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Playing,
            2 => Self::FadingOut,
            _ => Self::Stopped,
        }
    }
}

/// Soundcheck channel isolation test tone target (RF-13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestToneChannel {
    Off,
    LeftClick,
    RightVs,
}

/// Metadata extracted during audio decoding for pre-show validation (RF-01, RF-04).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackMetadata {
    pub path: PathBuf,
    pub title: String,
    pub codec: String,
    pub original_sample_rate: u32,
    pub sample_rate: u32,
    pub original_channels: u16,
    pub duration_sec: f64,
    /// Effective duration after trimming trailing silence detected on R (VS).
    #[serde(default)]
    pub trimmed_duration_sec: f64,
    /// Pitch transposition applied to R (VS) in semitones (-6..=+6; 0 = original).
    #[serde(default)]
    pub pitch_semitones: i8,
    pub is_lossy: bool,
    pub was_resampled: bool,
    pub is_mono_warning: bool,
}

/// Fully decoded stereo planar buffer at the output engine's native sample rate.
/// Channel separation contract (RN-01):
/// - `left`  = Click / Guide (IEMs) — shared via `Arc` across pitched variants (zero copy)
/// - `right` = VS Mono (FOH / PA)
#[derive(Debug)]
pub struct DecodedTrack {
    pub metadata: TrackMetadata,
    pub left: Arc<Vec<f32>>,
    pub right: Arc<Vec<f32>>,
    /// Effective end frame computed by scanning `right` (VS) backwards for trailing silence
    /// plus a safety reverb/tail margin. Always `<= frame_count()`.
    pub trimmed_end_frame: usize,
}

impl DecodedTrack {
    pub fn frame_count(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    pub fn effective_frame_count(&self, trim_trailing_silence: bool) -> usize {
        let total = self.frame_count();
        if trim_trailing_silence {
            self.trimmed_end_frame.min(total)
        } else {
            total
        }
    }
}

/// Lock-free commands sent from UI / Worker into the real-time audio thread.
#[allow(dead_code)]
pub enum AudioCommand {
    /// Load and arm a track at frame 0 without starting playback.
    LoadActiveTrack {
        track: Arc<DecodedTrack>,
        trim_l_linear: f32,
        trim_r_linear: f32,
        /// Optional pre-synthesized mono voice announcement played ONLY on L (Click) before frame 0.
        preroll_l: Option<Arc<Vec<f32>>>,
    },
    /// Atomically load a track at frame 0 and begin click-free playback immediately.
    LoadAndPlay {
        track: Arc<DecodedTrack>,
        trim_l_linear: f32,
        trim_r_linear: f32,
        /// Optional pre-synthesized mono voice announcement played ONLY on L (Click) before frame 0.
        preroll_l: Option<Arc<Vec<f32>>>,
    },
    Play,
    /// Click-free seek to an exact sample frame (works while playing or stopped).
    Seek(u64),
    /// Click-free quick stop (15 ms cosine fade-out) and rewind to frame 0.
    Stop,
    /// Emergency smooth fade-out (350 ms cosine fade-out) and stop.
    PanicStop,
    SetGainL(f32),
    SetGainR(f32),
    SetMuteL(bool),
    SetMuteR(bool),
    SetTrackTrimL(f32),
    SetTrackTrimR(f32),
    SetTrimTrailingSilence(bool),
    SetTestTone(TestToneChannel),
    ResetTelemetry,
}

/// Atomic telemetry snapshot read lock-free by the UI at ~60 FPS (RF-12, RF-17).
pub struct AudioTelemetry {
    pub underrun_count: AtomicU64,
    /// Callback CPU load percentage * 100 (e.g., 1250 = 12.50%).
    pub callback_load_x100: AtomicU32,
    pub max_callback_load_x100: AtomicU32,
    /// Linear peak amplitudes (stored as f32 bits).
    pub peak_l_bits: AtomicU32,
    pub peak_r_bits: AtomicU32,
    /// Sticky clip flags (cleared via ResetTelemetry).
    pub clip_l: AtomicBool,
    pub clip_r: AtomicBool,
    pub position_frames: AtomicU64,
    pub total_frames: AtomicU64,
    pub transport_state: AtomicU8,
    pub sample_rate: AtomicU32,
    pub buffer_frames: AtomicU32,
    /// Monotonic counter incremented each time a playing track reaches its natural end.
    pub track_finished_seq: AtomicU64,
}

impl Default for AudioTelemetry {
    fn default() -> Self {
        Self {
            underrun_count: AtomicU64::new(0),
            callback_load_x100: AtomicU32::new(0),
            max_callback_load_x100: AtomicU32::new(0),
            peak_l_bits: AtomicU32::new(0.0f32.to_bits()),
            peak_r_bits: AtomicU32::new(0.0f32.to_bits()),
            clip_l: AtomicBool::new(false),
            clip_r: AtomicBool::new(false),
            position_frames: AtomicU64::new(0),
            total_frames: AtomicU64::new(0),
            transport_state: AtomicU8::new(TransportState::Stopped as u8),
            sample_rate: AtomicU32::new(48_000),
            buffer_frames: AtomicU32::new(256),
            track_finished_seq: AtomicU64::new(0),
        }
    }
}

/// Plain-value copy of atomic telemetry for convenient UI rendering.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct TelemetrySnapshot {
    pub underrun_count: u64,
    pub callback_load_pct: f32,
    pub max_callback_load_pct: f32,
    pub peak_l: f32,
    pub peak_r: f32,
    pub clip_l: bool,
    pub clip_r: bool,
    pub position_frames: u64,
    pub total_frames: u64,
    pub transport_state: TransportState,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub track_finished_seq: u64,
}

impl AudioTelemetry {
    pub fn snapshot(&self) -> TelemetrySnapshot {
        let track_finished_seq = self.track_finished_seq.load(Ordering::Acquire);
        TelemetrySnapshot {
            underrun_count: self.underrun_count.load(Ordering::Relaxed),
            callback_load_pct: self.callback_load_x100.load(Ordering::Relaxed) as f32 / 100.0,
            max_callback_load_pct: self.max_callback_load_x100.load(Ordering::Relaxed) as f32
                / 100.0,
            peak_l: f32::from_bits(self.peak_l_bits.load(Ordering::Relaxed)),
            peak_r: f32::from_bits(self.peak_r_bits.load(Ordering::Relaxed)),
            clip_l: self.clip_l.load(Ordering::Relaxed),
            clip_r: self.clip_r.load(Ordering::Relaxed),
            position_frames: self.position_frames.load(Ordering::Relaxed),
            total_frames: self.total_frames.load(Ordering::Relaxed),
            transport_state: TransportState::from_u8(
                self.transport_state.load(Ordering::Relaxed),
            ),
            sample_rate: self.sample_rate.load(Ordering::Relaxed),
            buffer_frames: self.buffer_frames.load(Ordering::Relaxed),
            track_finished_seq,
        }
    }

    pub fn reset_sticky(&self) {
        self.underrun_count.store(0, Ordering::Relaxed);
        self.max_callback_load_x100.store(0, Ordering::Relaxed);
        self.clip_l.store(false, Ordering::Relaxed);
        self.clip_r.store(false, Ordering::Relaxed);
    }
}

/// Convert linear amplitude to dBFS (clamped at -96 dB for display).
pub fn linear_to_dbfs(amp: f32) -> f32 {
    if amp <= 1e-5 {
        -96.0
    } else {
        (20.0 * amp.log10()).clamp(-96.0, 6.0)
    }
}

/// Convert dB to linear gain multiplier.
pub fn db_to_linear(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}
