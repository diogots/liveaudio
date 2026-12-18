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

/// Raw decoded planar stereo buffer before resampling.
pub struct RawDecodedAudio {
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: u32,
    pub original_channels: u16,
    pub codec: String,
    pub is_lossy: bool,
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
    let duration_sec = frames as f64 / target_sample_rate.max(1) as f64;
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
            is_lossy: raw.is_lossy,
            was_resampled,
            is_mono_warning,
        },
        left,
        right,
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
}
