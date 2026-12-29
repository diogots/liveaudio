//! Offline in-memory Windows TTS preroll synthesizer for channel L (Click / Guide).
//!
//! Safety & Isolation guarantees (RN-01 / RNF-01 / RNF-09):
//! - NEVER writes to the Windows audio output device (which would leak into R/PA and
//!   conflict with WASAPI Exclusive). Synthesizes 100% into an in-memory WAV stream via
//!   Windows WinRT `SpeechSynthesizer` (OneCore voices, e.g. Microsoft Maria / Daniel pt-BR).
//! - Runs on a dedicated low-priority background thread (`liveaudio-tts-worker`) completely
//!   decoupled from both the audio decoder worker and the hard-real-time WASAPI render loop.
//! - Lazily initializes `SpeechSynthesizer` only on the first request (0 MB RAM overhead
//!   when TTS preroll is disabled).
//! - Produces a mono `Arc<Vec<f32>>` resampled to the active WASAPI sample rate, routed
//!   EXCLUSIVELY to channel L (Click) before frame 0 of the song.

use crate::audio::{DecodedTrack, TrackMetadata};
use crate::i18n::AppLanguage;
use rubato::{FftFixedIn, Resampler};
use std::f32::consts::PI;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

/// Spoken speed multiplier requested for stage prerolls (1.5x, pitch-preserving).
pub const TTS_SPEAKING_RATE: f64 = 1.5;

/// Target peak level for spoken announcement on L (-5.0 dBFS ≈ 0.562 linear).
const TTS_TARGET_PEAK: f32 = 0.562_341_33;

/// Build a `DecodedTrack` for an L-only spoken stage cue (`R` is guaranteed identically `0.0`).
///
/// Safety guarantees (RN-01 / RN-07):
/// - `right` contains exact `0.0` across all frames (zero bleed into FOH/PA).
/// - `trimmed_end_frame == frames` so R-channel silence trimming never truncates the cue.
pub fn build_left_only_cue_track(
    title: &str,
    samples_l: Arc<Vec<f32>>,
    sample_rate: u32,
) -> Arc<DecodedTrack> {
    let frames = samples_l.len();
    let sr = sample_rate.max(1);
    let duration_sec = frames as f64 / sr as f64;
    let right = Arc::new(vec![0.0f32; frames]);
    Arc::new(DecodedTrack {
        metadata: TrackMetadata {
            path: PathBuf::new(),
            title: title.to_string(),
            codec: "TTS L".to_string(),
            original_sample_rate: sr,
            sample_rate: sr,
            original_channels: 1,
            duration_sec,
            trimmed_duration_sec: duration_sec,
            pitch_semitones: 0,
            is_lossy: false,
            was_resampled: false,
            is_mono_warning: false,
        },
        left: samples_l,
        right,
        trimmed_end_frame: frames,
    })
}

/// Request sent from the UI thread to `liveaudio-tts-worker`.
pub struct TtsRequest {
    pub cache_key: String,
    pub speech_text: String,
    pub target_sample_rate: u32,
    pub language: AppLanguage,
    /// Speech rate multiplier (`TTS_SPEAKING_RATE` = 1.5x for title prerolls; 1.0/1.25/1.5x for cues).
    pub speaking_rate: f64,
}

/// Completed preroll buffer returned to the UI thread.
pub struct TtsResponse {
    pub cache_key: String,
    pub target_sample_rate: u32,
    pub language: AppLanguage,
    pub result: Result<Arc<Vec<f32>>, String>,
}

/// Clean a raw song title / filename stem into concise, natural spoken text.
///
/// Business rule:
/// - Strips any leading track number prefix (e.g. `"01 - "`, `"02. "`) first.
/// - Cuts at the first `,` or `-` (or `–`/`—`) so only the song title is spoken, ignoring
///   artist names, playback notes, and trailing tags:
///   - `"Peão todo tatuado, Playback original com a #voz feminina"` -> `"Peão todo tatuado"`
///   - `"Parece Castigo - João Bosco e Vinicius (Playback Com Letra)"` -> `"Parece Castigo"`
///   - `"Pode Chorar - Jorge & Mateus (Cante Junto) 256KBPS"` -> `"Pode Chorar"`
///   - `"01 - Coração Partido - Menos é Mais"` -> `"Coração Partido"`
pub fn clean_title_for_speech(raw_title: &str) -> String {
    let original = raw_title.trim();
    if original.is_empty() {
        return String::new();
    }

    // 1. Replace underscores with spaces.
    let s = original.replace('_', " ");

    // 2. Strip leading numeric track index like "01 - ", "02. ", "03- " BEFORE cutting at `-`.
    let s = strip_leading_track_number(&s);

    // 3. Business rule: read only up to the first `,` or `-` (or `–` / `—`), if non-empty before it.
    let s = if let Some(cut_idx) = s.find([',', '-', '–', '—']) {
        let prefix = s[..cut_idx].trim();
        if !prefix.is_empty() {
            prefix.to_string()
        } else {
            s
        }
    } else {
        s
    };

    // 4. Remove technical bracketed tags `[...]` and technical parenthesized tags `(...)`.
    let s = strip_technical_brackets(&s);

    // 5. Filter out standalone trailing/technical tokens (e.g. "VS", "48k", "128bpm").
    let mut words: Vec<&str> = s.split_whitespace().collect();
    while let Some(&last) = words.last() {
        if is_technical_token(last) {
            words.pop();
        } else {
            break;
        }
    }
    while matches!(words.last().copied(), Some("-" | "–" | "—" | "/" | "|")) {
        words.pop();
    }
    while matches!(words.first().copied(), Some("-" | "–" | "—" | "/" | "|")) {
        words.remove(0);
    }

    let cleaned = words.join(" ");
    if cleaned.is_empty() {
        original.to_string()
    } else {
        cleaned
    }
}

fn strip_leading_track_number(s: &str) -> String {
    let trimmed = s.trim_start();
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len == 0 || digit_len > 3 {
        return trimmed.to_string();
    }
    let rest = &trimmed[digit_len..];
    let rest_trimmed = rest.trim_start();
    let stripped = if let Some(after) = rest_trimmed
        .strip_prefix('-')
        .or_else(|| rest_trimmed.strip_prefix('.'))
        .or_else(|| rest_trimmed.strip_prefix(')'))
        .or_else(|| rest_trimmed.strip_prefix('–'))
    {
        after.trim_start()
    } else if rest.starts_with(' ') && !rest_trimmed.is_empty() {
        // e.g. "01 Evidencias" (only when leading digits look like 2-digit track prefix)
        if digit_len <= 2 && rest_trimmed.chars().next().is_some_and(|c| c.is_alphabetic()) {
            rest_trimmed
        } else {
            return trimmed.to_string();
        }
    } else {
        return trimmed.to_string();
    };

    if stripped.is_empty() {
        trimmed.to_string()
    } else {
        stripped.to_string()
    }
}

fn strip_technical_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '[' {
            // Skip `[...]` completely (typically `[48k]`, `[VS]`, `[Click]`, `[128bpm]`).
            if let Some(close) = chars[i + 1..].iter().position(|&c| c == ']') {
                i += close + 2;
                out.push(' ');
                continue;
            }
        } else if chars[i] == '(' {
            if let Some(close) = chars[i + 1..].iter().position(|&c| c == ')') {
                let inside: String = chars[i + 1..i + 1 + close].iter().collect();
                let all_tech = inside
                    .split(|c: char| c.is_whitespace() || c == '-' || c == '/' || c == ',')
                    .filter(|t| !t.is_empty())
                    .all(is_technical_token);
                if all_tech {
                    i += close + 2;
                    out.push(' ');
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    out
}

fn is_technical_token(token: &str) -> bool {
    let t = token
        .trim_matches(|c: char| matches!(c, '-' | '.' | ',' | '(' | ')' | '[' | ']' | '/'))
        .to_ascii_lowercase();
    if t.is_empty() {
        return false;
    }
    if matches!(
        t.as_str(),
        "vs" | "click"
            | "klik"
            | "guia"
            | "guide"
            | "lr"
            | "l-r"
            | "l/r"
            | "mono"
            | "stereo"
            | "pb"
            | "playback"
            | "48k"
            | "48khz"
            | "44k"
            | "44.1k"
            | "44100"
            | "48000"
            | "wav"
            | "mp3"
            | "wma"
            | "flac"
            | "m4a"
            | "24bit"
            | "16bit"
    ) {
        return true;
    }
    // Match "<digits>bpm" (e.g., "128bpm")
    if let Some(prefix) = t.strip_suffix("bpm") {
        if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
    }
    false
}

/// Spawn the dedicated background TTS worker thread (`liveaudio-tts-worker`).
/// Lazily initializes Windows WinRT SpeechSynthesizer only when the first request arrives.
pub fn spawn_tts_worker() -> (Sender<TtsRequest>, Receiver<TtsResponse>) {
    let (req_tx, worker_rx) = mpsc::channel::<TtsRequest>();
    let (worker_tx, resp_rx) = mpsc::channel::<TtsResponse>();

    thread::Builder::new()
        .name("liveaudio-tts-worker".to_string())
        .spawn(move || {
            #[cfg(windows)]
            let mut engine: Option<WinRtTtsEngine> = None;

            while let Ok(req) = worker_rx.recv() {
                // Empty speech_text = background cold-start warmup (loads voice engine off UI thread).
                if req.speech_text.trim().is_empty() {
                    #[cfg(windows)]
                    {
                        if engine.is_none() {
                            if let Ok(e) = WinRtTtsEngine::new(req.language) {
                                engine = Some(e);
                            }
                        } else if let Some(e) = engine.as_mut() {
                            e.set_language(req.language);
                        }
                    }
                    continue;
                }

                let result = {
                    #[cfg(windows)]
                    {
                        if engine.is_none() {
                            match WinRtTtsEngine::new(req.language) {
                                Ok(e) => engine = Some(e),
                                Err(err) => {
                                    let _ = worker_tx.send(TtsResponse {
                                        cache_key: req.cache_key,
                                        target_sample_rate: req.target_sample_rate,
                                        language: req.language,
                                        result: Err(err),
                                    });
                                    continue;
                                }
                            }
                        }
                        match engine.as_mut() {
                            Some(e) => {
                                e.set_language(req.language);
                                e.set_speaking_rate(req.speaking_rate);
                                e.synthesize_mono_f32(&req.speech_text, req.target_sample_rate)
                                    .map(Arc::new)
                            }
                            None => Err("Motor TTS indisponível.".to_string()),
                        }
                    }
                    #[cfg(not(windows))]
                    {
                        let _ = (
                            &req.speech_text,
                            req.target_sample_rate,
                            req.language,
                            req.speaking_rate,
                        );
                        Err("TTS nativo disponível apenas no Windows.".to_string())
                    }
                };

                if worker_tx
                    .send(TtsResponse {
                        cache_key: req.cache_key,
                        target_sample_rate: req.target_sample_rate,
                        language: req.language,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .expect("Failed to spawn TTS worker thread");

    (req_tx, resp_rx)
}

#[cfg(windows)]
struct WinRtTtsEngine {
    synth: windows::Media::SpeechSynthesis::SpeechSynthesizer,
    com_initialized: bool,
    active_language: Option<AppLanguage>,
    active_speaking_rate: Option<f64>,
}

#[cfg(windows)]
impl Drop for WinRtTtsEngine {
    fn drop(&mut self) {
        if self.com_initialized {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(windows)]
impl WinRtTtsEngine {
    fn new(language: AppLanguage) -> Result<Self, String> {
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

        let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let com_initialized = com_hr.is_ok();

        let synth = SpeechSynthesizer::new()
            .map_err(|e| format!("Falha ao iniciar Windows SpeechSynthesizer: {e}"))?;

        let mut engine = Self {
            synth,
            com_initialized,
            active_language: None,
            active_speaking_rate: None,
        };
        engine.set_speaking_rate(TTS_SPEAKING_RATE);
        engine.set_language(language);
        Ok(engine)
    }

    fn set_speaking_rate(&mut self, rate: f64) {
        let clamped = rate.clamp(0.5, 2.5);
        if self
            .active_speaking_rate
            .is_some_and(|cur| (cur - clamped).abs() < 1e-4)
        {
            return;
        }
        if let Ok(opts) = self.synth.Options() {
            let _ = opts.SetSpeakingRate(clamped);
            self.active_speaking_rate = Some(clamped);
        }
    }

    fn set_language(&mut self, language: AppLanguage) {
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;

        if self.active_language == Some(language) {
            return;
        }
        self.active_language = Some(language);

        let (exact_prefix, family_prefix) = language.tts_voice_prefixes();
        if let Ok(voices) = SpeechSynthesizer::AllVoices() {
            let mut exact_voice = None;
            let mut family_voice = None;

            for voice in voices {
                if let Ok(lang) = voice.Language() {
                    let lang_lower = lang.to_string_lossy().to_ascii_lowercase();
                    if lang_lower == exact_prefix || lang_lower.starts_with(exact_prefix) {
                        exact_voice = Some(voice);
                        break;
                    } else if family_voice.is_none() && lang_lower.starts_with(family_prefix) {
                        family_voice = Some(voice);
                    }
                }
            }

            if let Some(chosen) = exact_voice.or(family_voice) {
                let _ = self.synth.SetVoice(&chosen);
            } else if let Ok(default_voice) = SpeechSynthesizer::DefaultVoice() {
                let _ = self.synth.SetVoice(&default_voice);
            }
        }
    }

    fn synthesize_mono_f32(&self, text: &str, target_sample_rate: u32) -> Result<Vec<f32>, String> {
        use windows::core::HSTRING;
        use windows::Storage::Streams::DataReader;

        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err("Texto vazio para síntese TTS.".to_string());
        }

        let stream = self
            .synth
            .SynthesizeTextToStreamAsync(&HSTRING::from(trimmed))
            .map_err(|e| format!("Falha ao iniciar síntese TTS: {e}"))?
            .get()
            .map_err(|e| format!("Falha durante síntese TTS: {e}"))?;

        let size = stream
            .Size()
            .map_err(|e| format!("Falha ao consultar tamanho do stream TTS: {e}"))?;
        if size == 0 || size > 32 * 1024 * 1024 {
            return Err(format!("Tamanho inesperado do stream TTS: {size} bytes"));
        }

        let input = stream
            .GetInputStreamAt(0)
            .map_err(|e| format!("Falha ao abrir stream de leitura TTS: {e}"))?;
        let reader = DataReader::CreateDataReader(&input)
            .map_err(|e| format!("Falha ao criar DataReader TTS: {e}"))?;
        let loaded = reader
            .LoadAsync(size as u32)
            .map_err(|e| format!("Falha ao carregar bytes TTS: {e}"))?
            .get()
            .map_err(|e| format!("Falha ao ler stream TTS: {e}"))? as usize;

        let mut wav_bytes = vec![0u8; loaded];
        reader
            .ReadBytes(&mut wav_bytes)
            .map_err(|e| format!("Falha ao copiar bytes PCM do TTS: {e}"))?;

        let (raw_mono, raw_sr) = parse_wav_to_mono_f32(&wav_bytes)?;
        let cleaned = postprocess_speech_pcm(raw_mono, raw_sr);
        if cleaned.is_empty() {
            return Err("Síntese TTS produziu áudio vazio.".to_string());
        }

        if raw_sr != target_sample_rate {
            resample_mono(cleaned, raw_sr, target_sample_rate)
        } else {
            Ok(cleaned)
        }
    }
}

/// Minimal zero-dependency RIFF/WAVE PCM parser for Windows TTS in-memory streams.
fn parse_wav_to_mono_f32(wav: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("Cabeçalho RIFF/WAVE inválido no stream TTS.".to_string());
    }

    let mut pos = 12usize;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= wav.len() {
        let chunk_id = &wav[pos..pos + 4];
        let chunk_size =
            u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        pos += 8;
        let end = pos.saturating_add(chunk_size).min(wav.len());

        if chunk_id == b"fmt " && end - pos >= 16 {
            audio_format = u16::from_le_bytes([wav[pos], wav[pos + 1]]);
            channels = u16::from_le_bytes([wav[pos + 2], wav[pos + 3]]);
            sample_rate =
                u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]);
            bits_per_sample = u16::from_le_bytes([wav[pos + 14], wav[pos + 15]]);
        } else if chunk_id == b"data" {
            data_slice = Some(&wav[pos..end]);
            break;
        }

        // RIFF chunks are word-aligned (even byte boundaries).
        pos = end + (chunk_size & 1);
    }

    let data = data_slice.ok_or_else(|| "Chunk 'data' ausente no WAV do TTS.".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("Metadados WAV inválidos no stream TTS.".to_string());
    }

    let ch = channels as usize;
    let is_float = audio_format == 3;
    let mono = match (is_float, bits_per_sample) {
        (false, 16) => {
            let bytes_per_frame = 2 * ch;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for f in 0..frame_count {
                let mut sum = 0.0f32;
                for c in 0..ch {
                    let o = f * bytes_per_frame + c * 2;
                    let s = i16::from_le_bytes([data[o], data[o + 1]]) as f32 / 32768.0;
                    sum += s;
                }
                out.push(sum / ch as f32);
            }
            out
        }
        (false, 8) => {
            let bytes_per_frame = ch;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for f in 0..frame_count {
                let mut sum = 0.0f32;
                for c in 0..ch {
                    let s = (data[f * bytes_per_frame + c] as f32 - 128.0) / 128.0;
                    sum += s;
                }
                out.push(sum / ch as f32);
            }
            out
        }
        (true, 32) => {
            let bytes_per_frame = 4 * ch;
            let frame_count = data.len() / bytes_per_frame;
            let mut out = Vec::with_capacity(frame_count);
            for f in 0..frame_count {
                let mut sum = 0.0f32;
                for c in 0..ch {
                    let o = f * bytes_per_frame + c * 4;
                    let s = f32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
                    sum += s;
                }
                out.push(sum / ch as f32);
            }
            out
        }
        _ => {
            return Err(format!(
                "Formato PCM TTS não suportado: format={audio_format}, bits={bits_per_sample}"
            ));
        }
    };

    Ok((mono, sample_rate))
}

/// Trim dead leading/trailing air from Windows TTS, normalize to a crisp IEM level (-5 dBFS),
/// apply 5 ms click-free edge fades, and append a short 100 ms breath gap before the song starts.
fn postprocess_speech_pcm(samples: Vec<f32>, sample_rate: u32) -> Vec<f32> {
    if samples.is_empty() || sample_rate == 0 {
        return Vec::new();
    }

    let thresh = 0.004f32; // ~ -48 dBFS
    let first_active = samples.iter().position(|&s| s.abs() >= thresh);
    let last_active = samples.iter().rposition(|&s| s.abs() >= thresh);

    let (Some(start), Some(end)) = (first_active, last_active) else {
        return Vec::new();
    };

    let lead_pad = ((sample_rate as f64) * 0.015).round() as usize;
    let tail_pad = ((sample_rate as f64) * 0.030).round() as usize;
    let slice_start = start.saturating_sub(lead_pad);
    let slice_end = (end + 1 + tail_pad).min(samples.len());

    let mut out = samples[slice_start..slice_end].to_vec();

    // Normalize peak to -5 dBFS (clamped gain <= 4.0x) for clear intelligibility in IEMs.
    let peak = out.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
    if peak > 1e-4 {
        let gain = (TTS_TARGET_PEAK / peak).min(4.0);
        for s in &mut out {
            *s = (*s * gain).clamp(-0.95, 0.95);
        }
    }

    // Apply 5 ms raised-cosine edge fades to guarantee zero discontinuities.
    let fade_len = (((sample_rate as f64) * 0.005).round() as usize).min(out.len() / 2);
    for i in 0..fade_len {
        let t = (i + 1) as f32 / fade_len as f32;
        let g = 0.5 * (1.0 - (PI * t).cos());
        out[i] *= g;
        let tail_idx = out.len() - 1 - i;
        out[tail_idx] *= g;
    }

    // Append a clean 100 ms breath gap so frame 0 of the song doesn't collide with the last syllable.
    let breath_gap = ((sample_rate as f64) * 0.100).round() as usize;
    out.resize(out.len() + breath_gap, 0.0);

    out
}

/// High-quality mono FFT resampler (typically 16 kHz / 22.05 kHz -> 48 kHz).
fn resample_mono(samples: Vec<f32>, from_rate: u32, to_rate: u32) -> Result<Vec<f32>, String> {
    let total_in = samples.len();
    if total_in == 0 {
        return Ok(Vec::new());
    }

    let chunk_size = 512usize;
    let mut resampler = FftFixedIn::<f32>::new(
        from_rate as usize,
        to_rate as usize,
        chunk_size,
        2,
        1,
    )
    .map_err(|e| format!("Falha ao inicializar resampler TTS ({from_rate} -> {to_rate} Hz): {e}"))?;

    let expected_out = ((total_in as f64) * (to_rate as f64 / from_rate as f64)).ceil() as usize;
    let mut out = Vec::with_capacity(expected_out + chunk_size);

    let mut pos = 0usize;
    while pos + chunk_size <= total_in {
        let waves_in = [&samples[pos..pos + chunk_size]];
        let waves_out = resampler
            .process(&waves_in, None)
            .map_err(|e| format!("Erro durante resampling TTS: {e}"))?;
        out.extend_from_slice(&waves_out[0]);
        pos += chunk_size;
    }

    if pos < total_in {
        let waves_in = [&samples[pos..total_in]];
        let waves_out = resampler
            .process_partial(Some(&waves_in), None)
            .map_err(|e| format!("Erro ao finalizar resampling TTS: {e}"))?;
        out.extend_from_slice(&waves_out[0]);
    }

    let delay = resampler.output_delay();
    if delay < out.len() {
        out.drain(..delay);
    }
    out.truncate(expected_out.min(out.len()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_title_for_speech_strips_numbers_and_technical_tags() {
        // Real-world user examples: cut at first `,` or `-`.
        assert_eq!(
            clean_title_for_speech("Peão todo tatuado, Playback original com a #voz feminina"),
            "Peão todo tatuado"
        );
        assert_eq!(
            clean_title_for_speech("Parece Castigo - João Bosco e Vinicius (Playback Com Letra)"),
            "Parece Castigo"
        );
        assert_eq!(
            clean_title_for_speech("Pode Chorar - Jorge & Mateus (Cante Junto) 256KBPS"),
            "Pode Chorar"
        );

        // Leading track numbers are stripped before cutting at `,` or `-`.
        assert_eq!(
            clean_title_for_speech("01 - Coração Partido - Menos é Mais [48k]"),
            "Coração Partido"
        );
        assert_eq!(
            clean_title_for_speech("01 - Coração Partido (VS) [48k]"),
            "Coração Partido"
        );
        assert_eq!(
            clean_title_for_speech("03_Evidencias_128bpm_click"),
            "Evidencias"
        );
        assert_eq!(
            clean_title_for_speech("12. Só Você - L-R VS"),
            "Só Você"
        );
        assert_eq!(clean_title_for_speech("1999"), "1999");
        assert_eq!(
            clean_title_for_speech("02 - Cheia de Manias (Ao Vivo) [VS 48k]"),
            "Cheia de Manias (Ao Vivo)"
        );
    }

    #[cfg(windows)]
    #[test]
    fn test_winrt_tts_synthesizes_pt_br_in_memory_at_48k_and_benchmark() {
        let cold_start = std::time::Instant::now();
        let engine = WinRtTtsEngine::new(AppLanguage::PtBr)
            .expect("WinRT SpeechSynthesizer should initialize");
        let init_ms = cold_start.elapsed().as_secs_f64() * 1000.0;

        let t1 = std::time::Instant::now();
        let buf1 = engine
            .synthesize_mono_f32("Evidências", 48_000)
            .expect("first TTS synthesis should succeed");
        let first_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let t2 = std::time::Instant::now();
        let buf2 = engine
            .synthesize_mono_f32("Coração Partido", 48_000)
            .expect("warm TTS synthesis should succeed");
        let warm_ms = t2.elapsed().as_secs_f64() * 1000.0;

        assert!(buf1.len() > 8_000, "expected audible speech frames");
        assert!(buf2.len() > 8_000, "expected audible speech frames");
        let peak2 = buf2.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
        assert!(
            peak2 > 0.3 && peak2 <= 0.96,
            "unexpected normalized speech peak: {peak2}"
        );
        assert!(buf2.iter().all(|s| s.is_finite()));

        eprintln!(
            "[TTS BENCH] init={init_ms:.1} ms | 1st={first_ms:.1} ms ({:.2}s, {} KB) | warm={warm_ms:.1} ms ({:.2}s, {} KB)",
            buf1.len() as f64 / 48_000.0,
            (buf1.len() * 4) / 1024,
            buf2.len() as f64 / 48_000.0,
            (buf2.len() * 4) / 1024,
        );
    }

    #[test]
    fn test_build_left_only_cue_track_has_strict_zero_right_channel() {
        let samples = Arc::new(vec![0.25f32, -0.5, 0.4, 0.0, 0.1]);
        let track = build_left_only_cue_track("Trocar violão", Arc::clone(&samples), 48_000);
        assert_eq!(track.frame_count(), 5);
        assert_eq!(track.trimmed_end_frame, 5);
        assert_eq!(track.effective_frame_count(true), 5);
        assert_eq!(track.effective_frame_count(false), 5);
        assert!(
            track.right.iter().all(|&s| s == 0.0),
            "Cue right channel (PA) must be strictly 0.0"
        );
        assert_eq!(track.left.as_slice(), samples.as_slice());
        assert!(!track.metadata.is_mono_warning);
    }

    #[cfg(windows)]
    #[test]
    fn test_winrt_tts_synthesizes_full_stage_cue_at_1x_with_punctuation() {
        let mut engine = WinRtTtsEngine::new(AppLanguage::PtBr)
            .expect("WinRT SpeechSynthesizer should initialize");
        engine.set_speaking_rate(1.0);
        let samples = engine
            .synthesize_mono_f32("Trocar violão para Ré, entrar no quatro - sem pausa", 48_000)
            .expect("cue synthesis at 1.0x should succeed");
        let track = build_left_only_cue_track("Troca de violão", Arc::new(samples), 48_000);
        assert!(track.frame_count() > 24_000, "full cue sentence should produce >0.5s audio");
        assert!(
            track.right.iter().all(|&s| s == 0.0),
            "synthesized cue must have zero PA bleed"
        );
    }
}
