//! Pure-Rust off-RT Pitch Shifter for channel R (VS Mono) with 0-sample L/R drift.
//!
//! Architecture (Strategy B — Background / Off-RT):
//! - Processes ONLY channel R (`right: Arc<Vec<f32>>`), sharing channel L (`left: Arc<Vec<f32>>`)
//!   with zero memory copy and 0.0 alteration to Click / Guide / TTS (RN-01).
//! - Stage 1: STFT Phase Vocoder (`realfft`, Hann window `N = 2048`, 75% overlap, fractional
//!   analysis hop for exact pitch ratio) with Laroche & Dolson Identity Phase Locking to minimize
//!   phasiness on full polyphonic VS mixes.
//! - Stage 2: Anti-aliased windowed-sinc resampling (`rubato::SincFixedIn`) restoring exact
//!   original sample length (`output.len() == input.len()` -> 0-sample drift with Click).
//! - Runs on a dedicated background worker (`liveaudio-pitch-worker`) with latest-wins coalescing
//!   so rapid `-1 -> -2 -> -3` clicks skip obsolete intermediate renders.
//! - 0% CPU impact on the hard-real-time WASAPI audio callback.

use crate::audio::DecodedTrack;
use crate::decoder::detect_trailing_silence_end_frame;
use realfft::num_complex::Complex;
use realfft::RealFftPlanner;
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

/// Supported musical transposition range in semitones (-6..=+6).
pub const MIN_PITCH_SEMITONES: i8 = -6;
pub const MAX_PITCH_SEMITONES: i8 = 6;

const FFT_SIZE: usize = 2048;
const SYNTHESIS_HOP: usize = FFT_SIZE / 4; // 512 samples (75% overlap -> exact Hann^2 COLA)

/// Purpose tag mirroring `DecodePurpose` so the UI knows what to do when pitch shift completes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PitchPurpose {
    PlayNow,
    ArmOnly,
    PreloadOnly,
}

/// Request sent from UI to `liveaudio-pitch-worker`.
pub struct PitchRequest {
    pub entry_id: u64,
    pub path: PathBuf,
    pub source: Arc<DecodedTrack>,
    pub semitones: i8,
    pub purpose: PitchPurpose,
}

/// Completed transposed track returned from `liveaudio-pitch-worker`.
pub struct PitchResponse {
    pub entry_id: u64,
    pub path: PathBuf,
    pub semitones: i8,
    pub purpose: PitchPurpose,
    pub result: Result<Arc<DecodedTrack>, String>,
}

/// Spawn the dedicated background pitch-shifting worker with latest-wins coalescing per file path.
pub fn spawn_pitch_worker() -> (Sender<PitchRequest>, Receiver<PitchResponse>) {
    let (req_tx, worker_rx) = mpsc::channel::<PitchRequest>();
    let (worker_tx, resp_rx) = mpsc::channel::<PitchResponse>();

    thread::Builder::new()
        .name("liveaudio-pitch-worker".to_string())
        .spawn(move || {
            let mut pending: VecDeque<PitchRequest> = VecDeque::new();

            loop {
                if pending.is_empty() {
                    match worker_rx.recv() {
                        Ok(req) => pending.push_back(req),
                        Err(_) => break,
                    }
                }

                // Drain all queued requests and coalesce duplicates for the same path (latest wins!).
                while let Ok(newer) = worker_rx.try_recv() {
                    if let Some(pos) = pending.iter().position(|r| r.path == newer.path) {
                        pending.remove(pos);
                    }
                    pending.push_back(newer);
                }

                let Some(req) = pending.pop_front() else {
                    continue;
                };

                let semitones = req
                    .semitones
                    .clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
                let result = pitch_shift_track_right(&req.source, semitones).map(Arc::new);

                if worker_tx
                    .send(PitchResponse {
                        entry_id: req.entry_id,
                        path: req.path,
                        semitones,
                        purpose: req.purpose,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .expect("Failed to spawn pitch worker thread");

    (req_tx, resp_rx)
}

/// Produce a new `DecodedTrack` whose channel R (`right`) is pitch-shifted by `semitones`
/// while channel L (`left`) is shared zero-copy via `Arc::clone` (strict RN-01 isolation).
pub fn pitch_shift_track_right(
    source: &DecodedTrack,
    semitones: i8,
) -> Result<DecodedTrack, String> {
    let clamped = semitones.clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
    if clamped == 0 {
        return Ok(DecodedTrack {
            metadata: source.metadata.clone(),
            left: Arc::clone(&source.left),
            right: Arc::clone(&source.right),
            trimmed_end_frame: source.trimmed_end_frame,
        });
    }

    let sr = source.metadata.sample_rate;
    let shifted_r = pitch_shift_mono(&source.right, clamped)?;
    let frames = source.left.len().min(shifted_r.len());
    let trimmed_end_frame = detect_trailing_silence_end_frame(&shifted_r[..frames], sr);
    let trimmed_duration_sec = trimmed_end_frame as f64 / sr.max(1) as f64;

    let mut metadata = source.metadata.clone();
    metadata.pitch_semitones = clamped;
    metadata.trimmed_duration_sec = trimmed_duration_sec;

    Ok(DecodedTrack {
        metadata,
        left: Arc::clone(&source.left),
        right: Arc::new(shifted_r),
        trimmed_end_frame,
    })
}

/// Pitch-shift a mono `f32` buffer by `semitones` while preserving exact sample length
/// (`output.len() == input.len()` -> 0-sample drift).
pub fn pitch_shift_mono(input: &[f32], semitones: i8) -> Result<Vec<f32>, String> {
    let clamped = semitones.clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
    if clamped == 0 || input.is_empty() {
        return Ok(input.to_vec());
    }

    // For tiny clips shorter than one FFT window, return cleanly without panicking.
    if input.len() < FFT_SIZE / 2 {
        return Ok(input.to_vec());
    }

    let pitch_ratio = 2.0f64.powf(clamped as f64 / 12.0);

    // Stage 1: Time-stretch by `pitch_ratio` (keeps pitch unchanged, scales duration by pitch_ratio).
    let stretched = phase_vocoder_time_stretch(input, pitch_ratio)?;

    // Stage 2: Anti-aliased sinc resample by `1 / pitch_ratio` back to exact `input.len()` samples.
    let mut pitched = resample_mono_sinc(&stretched, 1.0 / pitch_ratio, input.len())?;

    // Guarantee finite, safe range and exact sample length.
    for s in &mut pitched {
        if !s.is_finite() || s.abs() < 1.0e-20 {
            *s = 0.0;
        } else {
            *s = s.clamp(-1.0, 1.0);
        }
    }
    pitched.resize(input.len(), 0.0);

    Ok(pitched)
}

#[inline(always)]
fn wrap_phase(mut x: f64) -> f64 {
    x = (x + PI).rem_euclid(TAU) - PI;
    x
}

/// Pure-Rust STFT Phase Vocoder with Laroche & Dolson Identity Phase Locking.
/// Stretches `input` duration by `stretch_ratio` while preserving original pitch.
fn phase_vocoder_time_stretch(input: &[f32], stretch_ratio: f64) -> Result<Vec<f32>, String> {
    let n = FFT_SIZE;
    let half_n = n / 2;
    let bins = half_n + 1;
    let hop_s = SYNTHESIS_HOP;
    let hop_a_exact = hop_s as f64 / stretch_ratio;

    // Pad input symmetrically so window 0 centers at input[0] and the tail decays cleanly.
    let pad_front = half_n;
    let pad_back = n + hop_s;
    let mut padded = Vec::with_capacity(pad_front + input.len() + pad_back);
    padded.resize(pad_front, 0.0f32);
    padded.extend_from_slice(input);
    padded.resize(pad_front + input.len() + pad_back, 0.0f32);

    // Periodic Hann window (exact COLA for w^2 at 75% overlap).
    let mut window = vec![0.0f32; n];
    for (i, w) in window.iter_mut().enumerate() {
        *w = (0.5 * (1.0 - (TAU * i as f64 / n as f64).cos())) as f32;
    }

    let mut planner = RealFftPlanner::<f32>::new();
    let r2c = planner.plan_fft_forward(n);
    let c2r = planner.plan_fft_inverse(n);

    let mut time_buf = r2c.make_input_vec();
    let mut spectrum = r2c.make_output_vec();
    let mut inv_spectrum = c2r.make_input_vec();
    let mut out_time = c2r.make_output_vec();
    let mut fwd_scratch = r2c.make_scratch_vec();
    let mut inv_scratch = c2r.make_scratch_vec();

    let max_a_pos = padded.len().saturating_sub(n);
    let num_frames = ((max_a_pos as f64) / hop_a_exact).floor() as usize + 1;
    let total_out_len = num_frames * hop_s + n;

    let mut out_accum = vec![0.0f32; total_out_len];
    let mut weight_accum = vec![0.0f32; total_out_len];

    let mut mag = vec![0.0f32; bins];
    let mut phase = vec![0.0f64; bins];
    let mut prev_phase = vec![0.0f64; bins];
    let mut syn_phase = vec![0.0f64; bins];
    let mut prev_syn_phase = vec![0.0f64; bins];
    let mut peaks: Vec<usize> = Vec::with_capacity(bins / 4);

    let inv_n = 1.0f32 / n as f32;
    let mut prev_a_pos = 0usize;

    for frame_idx in 0..num_frames {
        let a_pos = ((frame_idx as f64) * hop_a_exact).round() as usize;
        if a_pos + n > padded.len() {
            break;
        }

        // Apply analysis Hann window.
        let src = &padded[a_pos..a_pos + n];
        for i in 0..n {
            time_buf[i] = src[i] * window[i];
        }

        r2c.process_with_scratch(&mut time_buf, &mut spectrum, &mut fwd_scratch)
            .map_err(|e| format!("Erro na FFT direta do Phase Vocoder: {e}"))?;

        for k in 0..bins {
            let c = spectrum[k];
            mag[k] = c.norm();
            phase[k] = (c.im as f64).atan2(c.re as f64);
        }

        if frame_idx == 0 {
            syn_phase.copy_from_slice(&phase);
        } else {
            let delta_a = a_pos.saturating_sub(prev_a_pos).max(1) as f64;
            let hop_ratio = hop_s as f64 / delta_a;

            // 1. Identify local spectral magnitude peaks (4-neighbor radius = ±2 bins).
            peaks.clear();
            for k in 1..bins - 1 {
                let m = mag[k];
                if m <= 1.0e-7 {
                    continue;
                }
                let lo = k.saturating_sub(2);
                let hi = (k + 2).min(bins - 1);
                let mut is_peak = true;
                for j in lo..=hi {
                    if j != k && mag[j] > m {
                        is_peak = false;
                        break;
                    }
                }
                if is_peak {
                    peaks.push(k);
                }
            }

            if peaks.is_empty() {
                // Silent or flat frame: fall back to standard bin-wise phase propagation.
                for k in 0..bins {
                    let expected = TAU * (k as f64) * delta_a / (n as f64);
                    let diff = wrap_phase(phase[k] - prev_phase[k] - expected);
                    syn_phase[k] = wrap_phase(prev_syn_phase[k] + (expected + diff) * hop_ratio);
                }
            } else {
                // 2. Propagate phase at each spectral peak and lock neighboring bins (Identity Phase Locking).
                let mut region_start = 0usize;
                for p_idx in 0..peaks.len() {
                    let p = peaks[p_idx];
                    let region_end = if p_idx + 1 < peaks.len() {
                        (p + peaks[p_idx + 1]) / 2 + 1
                    } else {
                        bins
                    };

                    let expected = TAU * (p as f64) * delta_a / (n as f64);
                    let diff = wrap_phase(phase[p] - prev_phase[p] - expected);
                    let peak_syn = wrap_phase(prev_syn_phase[p] + (expected + diff) * hop_ratio);
                    let rot = peak_syn - phase[p];

                    for k in region_start..region_end {
                        syn_phase[k] = wrap_phase(phase[k] + rot);
                    }
                    region_start = region_end;
                }
            }
        }

        prev_phase.copy_from_slice(&phase);
        prev_syn_phase.copy_from_slice(&syn_phase);
        prev_a_pos = a_pos;

        // 3. Reconstruct Hermitian-valid spectrum for Real-to-Complex inverse FFT.
        inv_spectrum[0] = Complex::new(spectrum[0].re, 0.0);
        inv_spectrum[bins - 1] = Complex::new(spectrum[bins - 1].re, 0.0);
        for k in 1..bins - 1 {
            let (s, c) = syn_phase[k].sin_cos();
            let m = mag[k];
            inv_spectrum[k] = Complex::new(m * c as f32, m * s as f32);
        }

        c2r.process_with_scratch(&mut inv_spectrum, &mut out_time, &mut inv_scratch)
            .map_err(|e| format!("Erro na IFFT do Phase Vocoder: {e}"))?;

        // 4. Synthesis Hann window + Overlap-Add.
        let out_pos = frame_idx * hop_s;
        for i in 0..n {
            let w = window[i];
            out_accum[out_pos + i] += out_time[i] * inv_n * w;
            weight_accum[out_pos + i] += w * w;
        }
    }

    // Normalize by exact accumulated window energy.
    for i in 0..total_out_len {
        let w = weight_accum[i];
        if w > 1.0e-5 {
            out_accum[i] /= w;
        } else {
            out_accum[i] = 0.0;
        }
    }

    // Slice out the aligned stretched region corresponding to `input[0..input.len()]`.
    let out_start = ((pad_front as f64) * stretch_ratio).round() as usize;
    let target_len = ((input.len() as f64) * stretch_ratio).round() as usize;
    let available_end = (out_start + target_len).min(out_accum.len());
    let mut result = if out_start < available_end {
        out_accum[out_start..available_end].to_vec()
    } else {
        Vec::new()
    };
    result.resize(target_len, 0.0);

    Ok(result)
}

/// High-quality anti-aliased windowed-sinc mono resampler for arbitrary continuous ratios.
fn resample_mono_sinc(
    input: &[f32],
    resample_ratio: f64,
    expected_out_len: usize,
) -> Result<Vec<f32>, String> {
    if input.is_empty() || expected_out_len == 0 {
        return Ok(vec![0.0; expected_out_len]);
    }

    let chunk_size = 1024usize;
    let params = SincInterpolationParameters {
        sinc_len: 128,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Cubic,
        oversampling_factor: 128,
        window: WindowFunction::BlackmanHarris2,
    };

    let mut resampler = SincFixedIn::<f32>::new(resample_ratio, 1.0, params, chunk_size, 1)
        .map_err(|e| format!("Falha ao inicializar resampler sinc do pitch shifter: {e}"))?;

    let delay = resampler.output_delay();
    let mut out = Vec::with_capacity(expected_out_len + delay + chunk_size);

    let mut pos = 0usize;
    while pos + chunk_size <= input.len() {
        let waves_in = [&input[pos..pos + chunk_size]];
        let waves_out = resampler
            .process(&waves_in, None)
            .map_err(|e| format!("Erro no resampling sinc: {e}"))?;
        out.extend_from_slice(&waves_out[0]);
        pos += chunk_size;
    }

    if pos < input.len() {
        let waves_in = [&input[pos..]];
        let waves_out = resampler
            .process_partial(Some(&waves_in), None)
            .map_err(|e| format!("Erro ao finalizar resampling sinc: {e}"))?;
        out.extend_from_slice(&waves_out[0]);
    }

    // Flush the sinc filter tail so the very end of the track is preserved cleanly.
    let flush_zeros = vec![0.0f32; delay.max(chunk_size)];
    let mut flushed = 0usize;
    while flushed < flush_zeros.len() && out.len() < expected_out_len + delay {
        let end = (flushed + chunk_size).min(flush_zeros.len());
        let waves_in = [&flush_zeros[flushed..end]];
        let waves_out = resampler
            .process_partial(Some(&waves_in), None)
            .map_err(|e| format!("Erro no flush do resampling sinc: {e}"))?;
        out.extend_from_slice(&waves_out[0]);
        flushed = end;
    }

    if delay < out.len() {
        out.drain(..delay);
    }
    out.resize(expected_out_len, 0.0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::TrackMetadata;

    /// Estimate dominant frequency in the steady middle 50% of a pure sine buffer via zero crossings.
    fn measure_sine_freq_hz(buf: &[f32], sr: u32) -> f64 {
        let start = buf.len() / 4;
        let end = (buf.len() * 3) / 4;
        let slice = &buf[start..end];
        let crossings = slice
            .windows(2)
            .filter(|w| (w[0] <= 0.0 && w[1] > 0.0) || (w[0] >= 0.0 && w[1] < 0.0))
            .count();
        let duration_sec = slice.len() as f64 / sr as f64;
        (crossings as f64 / 2.0) / duration_sec
    }

    #[test]
    fn test_pitch_shift_frequency_accuracy_and_zero_sample_drift() {
        let sr = 48_000u32;
        let len = sr as usize * 2; // 2.0 seconds @ 48 kHz
        let base_hz = 440.0f64;
        let input: Vec<f32> = (0..len)
            .map(|i| (TAU * base_hz * i as f64 / sr as f64).sin() as f32 * 0.5)
            .collect();

        for &semitones in &[-6i8, -3, -1, 0, 1, 2, 5, 6] {
            let out = pitch_shift_mono(&input, semitones).expect("pitch shift must succeed");
            // Exact 0-sample drift guarantee!
            assert_eq!(
                out.len(),
                input.len(),
                "0-sample drift violated for {semitones} st"
            );
            assert!(
                out.iter().all(|s| s.is_finite()),
                "non-finite sample for {semitones} st"
            );

            let expected_hz = base_hz * 2.0f64.powf(semitones as f64 / 12.0);
            let measured_hz = measure_sine_freq_hz(&out, sr);
            let rel_err = ((measured_hz - expected_hz) / expected_hz).abs();
            assert!(
                rel_err < 0.01,
                "{semitones} st: expected {expected_hz:.2} Hz, got {measured_hz:.2} Hz (err={:.3}%)",
                rel_err * 100.0
            );

            let peak = out.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
            assert!(
                peak > 0.30 && peak <= 0.85,
                "{semitones} st: unexpected amplitude peak {peak:.3}"
            );
        }
    }

    #[test]
    fn test_pitch_shift_track_shares_left_channel_zero_copy() {
        let sr = 48_000u32;
        let len = sr as usize;
        let left = Arc::new(vec![0.4f32; len]);
        let right: Vec<f32> = (0..len)
            .map(|i| (TAU * 440.0 * i as f64 / sr as f64).sin() as f32 * 0.5)
            .collect();

        let src = DecodedTrack {
            metadata: TrackMetadata {
                path: PathBuf::from("test.wav"),
                title: "test".to_string(),
                codec: "WAV".to_string(),
                original_sample_rate: sr,
                sample_rate: sr,
                original_channels: 2,
                duration_sec: 1.0,
                trimmed_duration_sec: 1.0,
                pitch_semitones: 0,
                is_lossy: false,
                was_resampled: false,
                is_mono_warning: false,
            },
            left: Arc::clone(&left),
            right: Arc::new(right),
            trimmed_end_frame: len,
        };

        let shifted = pitch_shift_track_right(&src, -2).expect("track pitch shift must succeed");
        // Strict RN-01 + Zero-copy RAM optimization: Left (Click) points to the EXACT same allocation!
        assert!(Arc::ptr_eq(&src.left, &shifted.left));
        assert!(!Arc::ptr_eq(&src.right, &shifted.right));
        assert_eq!(shifted.frame_count(), src.frame_count());
        assert_eq!(shifted.metadata.pitch_semitones, -2);
    }

    #[test]
    fn test_benchmark_pitch_shift_4min_mono_48k() {
        let sr = 48_000u32;
        // Full 4-minute benchmark in --release; 15-second fast check in debug builds.
        let secs = if cfg!(debug_assertions) { 15 } else { 240 };
        let len = sr as usize * secs;
        let input: Vec<f32> = (0..len)
            .map(|i| {
                let t = i as f64 / sr as f64;
                ((TAU * 220.0 * t).sin() * 0.35 + (TAU * 554.37 * t).sin() * 0.25) as f32
            })
            .collect();

        let start = std::time::Instant::now();
        let out = pitch_shift_mono(&input, -2).expect("4-min pitch shift benchmark");
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

        assert_eq!(out.len(), input.len());
        let ram_mb = (out.len() * std::mem::size_of::<f32>()) as f64 / (1024.0 * 1024.0);
        eprintln!(
            "[PITCH BENCH] {secs}s @ 48 kHz mono (-2 st) took {elapsed_ms:.1} ms | output buffer = {ram_mb:.1} MB"
        );
    }
}
