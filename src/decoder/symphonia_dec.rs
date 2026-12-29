//! Pure-Rust audio decoding via `symphonia` (WAV, FLAC, MP3, M4A/AAC, OGG).

use crate::decoder::RawDecodedAudio;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{
    DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_FLAC, CODEC_TYPE_MP3, CODEC_TYPE_NULL,
    CODEC_TYPE_PCM_F32LE, CODEC_TYPE_PCM_F64LE, CODEC_TYPE_PCM_S16LE, CODEC_TYPE_PCM_S24LE,
    CODEC_TYPE_PCM_S32LE, CODEC_TYPE_VORBIS,
};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub fn decode_via_symphonia(path: &Path) -> Result<RawDecodedAudio, String> {
    let file = File::open(path).map_err(|e| format!("Erro ao abrir arquivo: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Formato não reconhecido pelo Symphonia: {e}"))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .or_else(|| {
            format
                .tracks()
                .iter()
                .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        })
        .ok_or_else(|| "Nenhuma trilha de áudio encontrada no arquivo.".to_string())?;

    let track_id = track.id;
    let codec_type = track.codec_params.codec;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| "Taxa de amostragem não informada no cabeçalho.".to_string())?;
    let original_channels = track
        .codec_params
        .channels
        .map(|c| c.count() as u16)
        .unwrap_or(2);

    let (codec_name, is_lossy) = match codec_type {
        CODEC_TYPE_PCM_S16LE => ("PCM 16-bit", false),
        CODEC_TYPE_PCM_S24LE => ("PCM 24-bit", false),
        CODEC_TYPE_PCM_S32LE => ("PCM 32-bit", false),
        CODEC_TYPE_PCM_F32LE => ("PCM Float32", false),
        CODEC_TYPE_PCM_F64LE => ("PCM Float64", false),
        CODEC_TYPE_FLAC => ("FLAC", false),
        CODEC_TYPE_MP3 => ("MP3", true),
        CODEC_TYPE_AAC => ("AAC / M4A", true),
        CODEC_TYPE_VORBIS => ("Ogg Vorbis", true),
        _ => ("Audio", !matches!(path.extension().and_then(|e| e.to_str()), Some("wav" | "WAV" | "flac" | "FLAC"))),
    };

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("Codec não suportado ({codec_name}): {e}"))?;

    let est_frames = track.codec_params.n_frames.unwrap_or(0) as usize;
    let mut left = Vec::with_capacity(est_frames);
    let mut right = Vec::with_capacity(est_frames);
    let mut sample_buf: Option<SampleBuffer<f32>> = None;
    let mut detected_channels = original_channels;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(format!("Erro de leitura de pacote: {e}")),
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let ch_count = spec.channels.count();
                if ch_count > 0 {
                    detected_channels = ch_count as u16;
                }

                let buf = sample_buf.get_or_insert_with(|| {
                    SampleBuffer::<f32>::new(decoded.capacity() as u64, spec)
                });
                buf.copy_interleaved_ref(decoded);
                let samples = buf.samples();

                if ch_count == 1 {
                    // Safety (RN-01): mono file has no L/R split; route ONLY to R (VS) and mute L (Click).
                    for &s in samples {
                        left.push(0.0);
                        right.push(s);
                    }
                } else if ch_count >= 2 {
                    for frame in samples.chunks_exact(ch_count) {
                        left.push(frame[0]);
                        right.push(frame[1]);
                    }
                }
            }
            Err(SymphoniaError::DecodeError(_)) => {
                // Tolerate single corrupted MP3/AAC frames gracefully without crashing.
                continue;
            }
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => return Err(format!("Erro de decodificação: {e}")),
        }
    }

    Ok(RawDecodedAudio {
        left,
        right,
        sample_rate,
        original_channels: detected_channels,
        codec: codec_name.to_string(),
        is_lossy,
    })
}

/// Fast header-only duration probe via `symphonia` (zero PCM decoding, ~0 MB RAM).
/// Returns `Ok(duration_sec)` when the container header provides frame count / duration.
pub fn probe_duration_symphonia(path: &Path) -> Result<f64, String> {
    let file = File::open(path).map_err(|e| format!("Erro ao abrir arquivo: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Formato não reconhecido pelo Symphonia: {e}"))?;

    let format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .or_else(|| {
            format
                .tracks()
                .iter()
                .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        })
        .ok_or_else(|| "Nenhuma trilha de áudio encontrada no arquivo.".to_string())?;

    if let Some(n_frames) = track.codec_params.n_frames {
        if n_frames > 0 {
            if let Some(tb) = track.codec_params.time_base {
                let t = tb.calc_time(n_frames);
                let dur = t.seconds as f64 + t.frac;
                if dur.is_finite() && dur > 0.0 {
                    return Ok(dur);
                }
            }
            if let Some(sr) = track.codec_params.sample_rate {
                if sr > 0 {
                    let dur = n_frames as f64 / sr as f64;
                    if dur.is_finite() && dur > 0.0 {
                        return Ok(dur);
                    }
                }
            }
        }
    }

    Err("Duração não disponível no cabeçalho Symphonia.".to_string())
}

/// Fast packet-header duration scan via `symphonia` without decoding PCM samples.
/// Used only as a last-resort fallback for headerless VBR streams.
pub fn probe_duration_symphonia_packet_scan(path: &Path) -> Result<f64, String> {
    let file = File::open(path).map_err(|e| format!("Erro ao abrir arquivo: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| format!("Formato não reconhecido pelo Symphonia: {e}"))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.sample_rate.is_some())
        .ok_or_else(|| "Nenhuma trilha de áudio encontrada no arquivo.".to_string())?;

    let track_id = track.id;
    let time_base = track.codec_params.time_base;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(0);

    let mut total_dur_units: u64 = 0;
    loop {
        match format.next_packet() {
            Ok(pkt) => {
                if pkt.track_id() == track_id {
                    total_dur_units = total_dur_units.saturating_add(pkt.dur());
                }
            }
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => continue,
            Err(_) => break,
        }
    }

    if total_dur_units == 0 {
        return Err("Não foi possível calcular duração via pacotes.".to_string());
    }

    if let Some(tb) = time_base {
        let t = tb.calc_time(total_dur_units);
        let dur = t.seconds as f64 + t.frac;
        if dur.is_finite() && dur > 0.0 {
            return Ok(dur);
        }
    }
    if sample_rate > 0 {
        let dur = total_dur_units as f64 / sample_rate as f64;
        if dur.is_finite() && dur > 0.0 {
            return Ok(dur);
        }
    }

    Err("Não foi possível converter duração via pacotes.".to_string())
}
