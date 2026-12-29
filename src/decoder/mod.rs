//! Unified background audio decoder for LiveAudio.
//!
//! Supports:
//! - WAV, FLAC, MP3, M4A/AAC, OGG via pure-Rust `symphonia`.
//! - WMA (and Windows fallback codecs) natively via Windows Media Foundation (`MFSourceReader`).
//! - High-quality stereo resampling to the output device sample rate via `rubato`.
//! - Strict L/R preservation (RN-01); mono files are flagged and routed safely to R (VS) only.

pub mod symphonia_dec;
pub mod wma_mf;

use crate::audio::{DecodedTrack, TrackMetadata};
use rubato::{FftFixedIn, Resampler};
use std::path::Path;
use std::sync::Arc;

/// Raw decoded planar stereo buffer before resampling.
pub struct RawDecodedAudio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
    pub original_channels: u16,
    pub codec: String,
    pub is_lossy: bool,
}

/// Trailing silence detection constants (applied ONLY to channel R / VS).
/// - RMS window of 50 ms ignores isolated 1-sample clicks/glitches.
/// - Threshold of -45 dBFS RMS safely ignores MP3/WMA noise floor & dither.
/// - 400 ms safety tail margin preserves natural reverb / cymbal decay.
/// - Only trims if at least 1.0 s of trailing silence is removed.
const TRAILING_SILENCE_THRESHOLD_DBFS: f32 = -45.0;
const TRAILING_SILENCE_WINDOW_MS: f64 = 50.0;
const TRAILING_SILENCE_TAIL_PAD_MS: f64 = 400.0;
const TRAILING_SILENCE_MIN_SAVING_MS: f64 = 1000.0;

/// Scan `right` (VS channel) backwards from the end to find where musical content stops,
/// returning the effective end frame (with a 400 ms safety tail margin).
///
/// Safety guarantees:
/// - Never inspects `left` (Click), so long trailing click-only tails are trimmed cleanly.
/// - If the entire R channel is below threshold (e.g., click-only track), returns `right.len()`
///   so playback is never truncated to 0.
pub fn detect_trailing_silence_end_frame(right: &[f32], sample_rate: u32) -> usize {
    let total = right.len();
    if total == 0 || sample_rate == 0 {
        return total;
    }

    let sr = sample_rate as f64;
    let window_frames = ((TRAILING_SILENCE_WINDOW_MS * 0.001 * sr).round() as usize).max(1);
    let tail_pad_frames = (TRAILING_SILENCE_TAIL_PAD_MS * 0.001 * sr).round() as usize;
    let min_saving_frames = (TRAILING_SILENCE_MIN_SAVING_MS * 0.001 * sr).round() as usize;

    let thresh_linear = 10.0f32.powf(TRAILING_SILENCE_THRESHOLD_DBFS / 20.0);
    let thresh_sq = thresh_linear * thresh_linear;

    let mut end = total;
    while end > 0 {
        let start = end.saturating_sub(window_frames);
        let slice = &right[start..end];
        let mut sum_sq = 0.0f32;
        for &s in slice {
            sum_sq += s * s;
        }
        let mean_sq = sum_sq / slice.len() as f32;
        if mean_sq >= thresh_sq {
            let candidate = end.saturating_add(tail_pad_frames).min(total);
            return if total.saturating_sub(candidate) >= min_saving_frames {
                candidate
            } else {
                total
            };
        }
        end = start;
    }

    // Fail-safe: entire R channel was silent (e.g., click-only guide track) — do not truncate to 0.
    total
}

/// Fast header-only audio duration probe (zero PCM decoding, ~0 MB RAM).
///
/// Strategy:
/// - `.wma`/`.asf` -> Windows Media Foundation `MF_PD_DURATION`.
/// - Other formats -> `symphonia` header (`n_frames` / `time_base`) -> Windows MF fallback ->
///   fast `symphonia` packet-header scan fallback.
pub fn probe_audio_duration(path: &Path) -> Result<f64, String> {
    if !path.is_file() {
        return Err(format!("Arquivo não encontrado: {}", path.display()));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "wma" || ext == "asf" {
        return wma_mf::probe_duration_media_foundation(path);
    }

    if let Ok(dur) = symphonia_dec::probe_duration_symphonia(path) {
        return Ok(dur);
    }

    #[cfg(windows)]
    if let Ok(dur) = wma_mf::probe_duration_media_foundation(path) {
        return Ok(dur);
    }

    symphonia_dec::probe_duration_symphonia_packet_scan(path)
}

/// Decode any supported audio file (`.wav`, `.flac`, `.mp3`, `.wma`, `.m4a`, `.ogg`)
/// and resample to `target_sample_rate` while strictly preserving L/R separation.
pub fn decode_audio_file(path: &Path, target_sample_rate: u32) -> Result<DecodedTrack, String> {
    if !path.is_file() {
        return Err(format!("Arquivo não encontrado: {}", path.display()));
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let raw = if ext == "wma" || ext == "asf" {
        wma_mf::decode_via_media_foundation(path)?
    } else {
        match symphonia_dec::decode_via_symphonia(path) {
            Ok(decoded) => decoded,
            Err(symph_err) => {
                // Fallback to Windows Media Foundation for uncommon Windows codecs/containers.
                #[cfg(windows)]
                {
                    wma_mf::decode_via_media_foundation(path).map_err(|mf_err| {
                        format!(
                            "Falha ao decodificar '{}': Symphonia ({symph_err}) | Media Foundation ({mf_err})",
                            path.display()
                        )
                    })?
                }
                #[cfg(not(windows))]
                {
                    return Err(symph_err);
                }
            }
        }
    };

    if raw.left.is_empty() && raw.right.is_empty() {
        return Err(format!(
            "Nenhum dado de áudio decodificado em '{}'.",
            path.display()
        ));
    }

    let is_mono_warning = raw.original_channels == 1;
    let was_resampled = raw.sample_rate != target_sample_rate;

    let (left, right) = if was_resampled {
        resample_stereo(raw.left, raw.right, raw.sample_rate, target_sample_rate)?
    } else {
        (raw.left, raw.right)
    };

    let frames = left.len().min(right.len());
    let sr_f64 = target_sample_rate.max(1) as f64;
    let duration_sec = frames as f64 / sr_f64;
    let trimmed_end_frame = detect_trailing_silence_end_frame(&right[..frames], target_sample_rate);
    let trimmed_duration_sec = trimmed_end_frame as f64 / sr_f64;
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Faixa sem nome")
        .to_string();

    Ok(DecodedTrack {
        metadata: TrackMetadata {
            path: path.to_path_buf(),
            title,
            codec: raw.codec,
            original_sample_rate: raw.sample_rate,
            sample_rate: target_sample_rate,
            original_channels: raw.original_channels,
            duration_sec,
            trimmed_duration_sec,
            pitch_semitones: 0,
            is_lossy: raw.is_lossy,
            was_resampled,
            is_mono_warning,
        },
        left: Arc::new(left),
        right: Arc::new(right),
        trimmed_end_frame,
    })
}

/// High-quality FFT stereo resampler preserving exact sample alignment between L and R.
fn resample_stereo(
    left: Vec<f32>,
    right: Vec<f32>,
    from_rate: u32,
    to_rate: u32,
) -> Result<(Vec<f32>, Vec<f32>), String> {
    let total_in = left.len().min(right.len());
    if total_in == 0 {
        return Ok((Vec::new(), Vec::new()));
    }

    let chunk_size = 1024usize;
    let mut resampler = FftFixedIn::<f32>::new(
        from_rate as usize,
        to_rate as usize,
        chunk_size,
        2,
        2,
    )
    .map_err(|e| format!("Falha ao inicializar resampler ({from_rate} -> {to_rate} Hz): {e}"))?;

    let expected_out = ((total_in as f64) * (to_rate as f64 / from_rate as f64)).ceil() as usize;
    let mut out_l = Vec::with_capacity(expected_out + chunk_size);
    let mut out_r = Vec::with_capacity(expected_out + chunk_size);

    let mut pos = 0usize;
    while pos + chunk_size <= total_in {
        let waves_in = [&left[pos..pos + chunk_size], &right[pos..pos + chunk_size]];
        let waves_out = resampler
            .process(&waves_in, None)
            .map_err(|e| format!("Erro durante resampling: {e}"))?;
        out_l.extend_from_slice(&waves_out[0]);
        out_r.extend_from_slice(&waves_out[1]);
        pos += chunk_size;
    }

    // Process remaining tail frames cleanly.
    if pos < total_in {
        let waves_in = [&left[pos..total_in], &right[pos..total_in]];
        let waves_out = resampler
            .process_partial(Some(&waves_in), None)
            .map_err(|e| format!("Erro ao finalizar resampling: {e}"))?;
        out_l.extend_from_slice(&waves_out[0]);
        out_r.extend_from_slice(&waves_out[1]);
    }

    // Trim initial filter delay and match expected duration cleanly.
    let delay = resampler.output_delay();
    if delay < out_l.len() && delay < out_r.len() {
        out_l.drain(..delay);
        out_r.drain(..delay);
    }
    let final_len = out_l.len().min(out_r.len()).min(expected_out);
    out_l.truncate(final_len);
    out_r.truncate(final_len);

    Ok((out_l, out_r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn ffmpeg_available() -> bool {
        Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Generate a synthetic split L/R audio file (L = 440 Hz, R = 880 Hz) via FFmpeg and test decoding.
    fn assert_decode_fixture(ext: &str, codec_args: &[&str], sr: u32, expect_lossy: bool) {
        if !ffmpeg_available() {
            return;
        }
        let path = std::env::temp_dir().join(format!("liveaudio_test_{sr}.{ext}"));
        let filter = format!(
            "sine=frequency=440:sample_rate={sr}:duration=1[l];\
             sine=frequency=880:sample_rate={sr}:duration=1[r];\
             [l][r]amerge=inputs=2[out]"
        );

        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-filter_complex"])
            .arg(&filter)
            .args(["-map", "[out]"])
            .args(codec_args)
            .arg(&path);
        let status = cmd.status().expect("failed to execute ffmpeg");
        assert!(status.success(), "ffmpeg failed generating {ext} fixture");

        let decoded = decode_audio_file(&path, 48_000)
            .unwrap_or_else(|e| panic!("decode_audio_file failed for {ext}: {e}"));
        let _ = std::fs::remove_file(&path);

        assert_eq!(decoded.metadata.sample_rate, 48_000);
        assert_eq!(decoded.metadata.original_channels, 2);
        assert_eq!(decoded.metadata.is_lossy, expect_lossy);
        assert!(!decoded.metadata.is_mono_warning);
        assert!(
            decoded.metadata.duration_sec > 0.85 && decoded.metadata.duration_sec < 1.25,
            "unexpected duration for {ext}: {}",
            decoded.metadata.duration_sec
        );

        // FFmpeg `sine` defaults to amplitude 0.125 (-18 dBFS -> RMS ~= 0.0884).
        let rms_l = (decoded.left.iter().map(|x| x * x).sum::<f32>() / decoded.left.len() as f32).sqrt();
        let rms_r = (decoded.right.iter().map(|x| x * x).sum::<f32>() / decoded.right.len() as f32).sqrt();
        assert!(
            rms_l > 0.06 && rms_l < 0.12,
            "{ext}: unexpected L channel RMS ({rms_l})"
        );
        assert!(
            rms_r > 0.06 && rms_r < 0.12,
            "{ext}: unexpected R channel RMS ({rms_r})"
        );

        // Verify L (440 Hz) and R (880 Hz) remained distinct & unmixed over the steady middle 50%
        // (avoids MP3/WMA encoder priming/padding silence at the edges).
        let zc_mid = |buf: &[f32]| -> usize {
            let start = buf.len() / 4;
            let end = (buf.len() * 3) / 4;
            buf[start..end]
                .windows(2)
                .filter(|w| (w[0] >= 0.0 && w[1] < 0.0) || (w[0] < 0.0 && w[1] >= 0.0))
                .count()
        };
        let zc_l = zc_mid(&decoded.left) as f32;
        let zc_r = zc_mid(&decoded.right) as f32;
        let ratio = zc_r / zc_l.max(1.0);
        assert!(
            ratio > 1.9 && ratio < 2.1,
            "{ext}: expected R/L frequency ratio ~2.0 (880/440 Hz), got {ratio:.2} (zc_l={zc_l}, zc_r={zc_r})"
        );
    }

    #[test]
    fn test_decode_wav_48k() {
        assert_decode_fixture("wav", &["-c:a", "pcm_s16le"], 48_000, false);
    }

    #[test]
    fn test_decode_mp3_44k_resampled_to_48k() {
        assert_decode_fixture("mp3", &["-c:a", "libmp3lame", "-b:a", "192k"], 44_100, true);
    }

    #[test]
    fn test_decode_wma_44k_via_media_foundation() {
        #[cfg(windows)]
        assert_decode_fixture("wma", &["-c:a", "wmav2", "-b:a", "192k"], 44_100, true);
    }

    #[test]
    fn test_decode_mp4_audio_with_h264_video_stream() {
        if !ffmpeg_available() {
            return;
        }
        let path = std::env::temp_dir().join("liveaudio_test_av_48k.mp4");
        let filter = "sine=frequency=440:sample_rate=48000:duration=1[l];\
                      sine=frequency=880:sample_rate=48000:duration=1[r];\
                      [l][r]amerge=inputs=2[aout]";
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:s=320x180:r=24:d=1",
                "-filter_complex",
                filter,
                "-map",
                "0:v:0",
                "-map",
                "[aout]",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "192k",
            ])
            .arg(&path)
            .status()
            .expect("failed to execute ffmpeg");
        assert!(status.success(), "ffmpeg failed generating mp4 fixture");

        let decoded = decode_audio_file(&path, 48_000)
            .unwrap_or_else(|e| panic!("decode_audio_file failed for mp4: {e}"));
        let _ = std::fs::remove_file(&path);

        assert_eq!(decoded.metadata.sample_rate, 48_000);
        assert_eq!(decoded.metadata.original_channels, 2);
        assert!(decoded.metadata.is_lossy);
        assert!(decoded.metadata.duration_sec > 0.85 && decoded.metadata.duration_sec < 1.25);

        let zc_mid = |buf: &[f32]| -> usize {
            let start = buf.len() / 4;
            let end = (buf.len() * 3) / 4;
            buf[start..end]
                .windows(2)
                .filter(|w| (w[0] >= 0.0 && w[1] < 0.0) || (w[0] < 0.0 && w[1] >= 0.0))
                .count()
        };
        let ratio = zc_mid(&decoded.right) as f32 / (zc_mid(&decoded.left) as f32).max(1.0);
        assert!(
            ratio > 1.9 && ratio < 2.1,
            "mp4: expected R/L frequency ratio ~2.0 (880/440 Hz), got {ratio:.2}"
        );
    }

    #[test]
    fn test_trailing_silence_detection_trims_tail_with_safety_margin() {
        let sr = 48_000u32;
        // 5 s of musical signal (-12 dBFS sine) + 10 s of faint MP3 noise floor (-60 dBFS).
        let active_frames = sr as usize * 5;
        let silent_frames = sr as usize * 10;
        let mut right = vec![0.0f32; active_frames + silent_frames];
        for (i, s) in right[..active_frames].iter_mut().enumerate() {
            *s = (std::f32::consts::TAU * 440.0 * i as f32 / sr as f32).sin() * 0.25;
        }
        // Add -60 dBFS noise floor (0.001 amplitude) to the trailing 10 s.
        for (i, s) in right[active_frames..].iter_mut().enumerate() {
            *s = if i % 2 == 0 { 0.0008 } else { -0.0008 };
        }

        let start = std::time::Instant::now();
        let trimmed = detect_trailing_silence_end_frame(&right, sr);
        let elapsed_us = start.elapsed().as_micros();

        // Should end near 5.4 s (5.0 s audio + 0.4 s safety tail margin).
        let trimmed_sec = trimmed as f64 / sr as f64;
        eprintln!(
            "[SILENCE BENCH] 10s trailing silence scan took {elapsed_us} us -> trimmed to {trimmed_sec:.3}s"
        );
        assert!(
            (5.35..=5.50).contains(&trimmed_sec),
            "expected trimmed end ~5.40s, got {trimmed_sec:.3}s (scan took {elapsed_us} us)"
        );
    }

    #[test]
    fn test_trailing_silence_ignores_short_tail_and_all_silent_failsafe() {
        let sr = 48_000u32;
        // 3 s active + 0.8 s silence -> saving < 1.0 s -> should keep full length.
        let mut short_tail = vec![0.2f32; sr as usize * 3];
        short_tail.extend(vec![0.0f32; (sr as f64 * 0.8) as usize]);
        assert_eq!(
            detect_trailing_silence_end_frame(&short_tail, sr),
            short_tail.len()
        );

        // 100% silent R (e.g., click-only track) -> fail-safe must keep full length, never 0!
        let all_silent = vec![0.0f32; sr as usize * 5];
        assert_eq!(
            detect_trailing_silence_end_frame(&all_silent, sr),
            all_silent.len()
        );
    }

    #[test]
    fn test_probe_audio_duration_wav_mp3_wma_mp4_without_decoding() {
        if !ffmpeg_available() {
            return;
        }
        let cases: &[(&str, &[&str], bool)] = &[
            ("wav", &["-c:a", "pcm_s16le"], false),
            ("mp3", &["-c:a", "libmp3lame", "-b:a", "192k"], false),
            #[cfg(windows)]
            ("wma", &["-c:a", "wmav2", "-b:a", "192k"], false),
            ("mp4", &["-c:v", "mpeg4", "-c:a", "aac", "-b:a", "128k"], true),
        ];

        for &(ext, codec_args, with_video) in cases {
            let path = std::env::temp_dir().join(format!("liveaudio_probe_test.{ext}"));
            let mut cmd = Command::new("ffmpeg");
            cmd.args(["-y", "-hide_banner", "-loglevel", "error"]);
            if with_video {
                cmd.args([
                    "-f",
                    "lavfi",
                    "-i",
                    "color=c=black:s=320x240:r=24:d=2.5",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=48000:duration=2.5",
                ])
                .args(codec_args)
                .args(["-shortest"])
                .arg(&path);
            } else {
                cmd.args([
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=48000:duration=2.5",
                ])
                .args(codec_args)
                .arg(&path);
            }
            let status = cmd.status().expect("ffmpeg probe fixture");
            assert!(status.success(), "ffmpeg failed generating probe fixture {ext}");

            let probed = probe_audio_duration(&path)
                .unwrap_or_else(|e| panic!("probe_audio_duration failed for {ext}: {e}"));
            let _ = std::fs::remove_file(&path);

            assert!(
                (2.35..=2.70).contains(&probed),
                "unexpected probed duration for {ext}: {probed:.3}s (expected ~2.5s)"
            );
        }
    }
}
