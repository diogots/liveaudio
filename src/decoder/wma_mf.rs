//! Native Windows Media Foundation (`MFSourceReader`) decoder for `.wma`
//! (and fallback for any Windows-supported codec) with zero external binaries.

use crate::decoder::RawDecodedAudio;
use std::path::Path;

#[cfg(windows)]
pub fn decode_via_media_foundation(path: &Path) -> Result<RawDecodedAudio, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Media::MediaFoundation::{
        MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio,
        MFShutdown, MFStartup, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
        MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
        MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_VERSION,
        MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComMfGuard {
        com_initialized: bool,
    }
    impl Drop for ComMfGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
                if self.com_initialized {
                    CoUninitialize();
                }
            }
        }
    }

    unsafe {
        let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let com_initialized = com_hr.is_ok();

        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
            .map_err(|e| format!("MFStartup falhou: {e}"))?;
        let _guard = ComMfGuard { com_initialized };

        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide_path.as_ptr()), None)
            .map_err(|e| format!("Media Foundation não conseguiu abrir arquivo: {e}"))?;

        let stream_idx = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

        // Read original native channel count & sample rate before asking MF for f32 PCM.
        let native_type = reader
            .GetNativeMediaType(stream_idx, 0)
            .map_err(|e| format!("Falha ao consultar tipo de mídia nativo: {e}"))?;
        let orig_channels = native_type.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2) as u16;
        let orig_sr = native_type
            .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .unwrap_or(44_100);

        // Request uncompressed IEEE Float32 PCM output from Media Foundation.
        let partial_type = MFCreateMediaType()
            .map_err(|e| format!("MFCreateMediaType falhou: {e}"))?;
        partial_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| format!("SetGUID major type falhou: {e}"))?;
        partial_type
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
            .map_err(|e| format!("SetGUID float subtype falhou: {e}"))?;

        reader
            .SetCurrentMediaType(stream_idx, None, &partial_type)
            .map_err(|e| format!("SetCurrentMediaType (Float32) falhou: {e}"))?;

        let actual_type = reader
            .GetCurrentMediaType(stream_idx)
            .map_err(|e| format!("GetCurrentMediaType falhou: {e}"))?;
        let out_channels = actual_type
            .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
            .unwrap_or(orig_channels as u32) as usize;
        let out_sr = actual_type
            .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
            .unwrap_or(orig_sr);
        let bits = actual_type
            .GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)
            .unwrap_or(32);
        if bits != 32 {
            return Err(format!(
                "Media Foundation retornou {bits}-bit em vez de 32-bit Float."
            ));
        }

        let mut left = Vec::new();
        let mut right = Vec::new();

        loop {
            let mut stream_flags: u32 = 0;
            let mut sample = None;
            reader
                .ReadSample(
                    stream_idx,
                    0,
                    None,
                    Some(&mut stream_flags),
                    None,
                    Some(&mut sample),
                )
                .map_err(|e| format!("MFSourceReader::ReadSample falhou: {e}"))?;

            if (stream_flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
                break;
            }

            if let Some(mf_sample) = sample {
                let buffer = mf_sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| format!("ConvertToContiguousBuffer falhou: {e}"))?;

                let mut ptr = std::ptr::null_mut();
                let mut current_len: u32 = 0;
                buffer
                    .Lock(&mut ptr, None, Some(&mut current_len))
                    .map_err(|e| format!("IMFMediaBuffer::Lock falhou: {e}"))?;

                if !ptr.is_null() && current_len >= 4 {
                    let byte_slice = std::slice::from_raw_parts(ptr, current_len as usize);
                    let float_count = byte_slice.len() / 4;
                    let mut floats = Vec::with_capacity(float_count);
                    for chunk in byte_slice.chunks_exact(4) {
                        floats.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                    }

                    if out_channels == 1 {
                        // Safety (RN-01): mono file routes only to R (VS), keeping L (Click) silent.
                        for &s in &floats {
                            left.push(0.0);
                            right.push(s);
                        }
                    } else if out_channels >= 2 {
                        for frame in floats.chunks_exact(out_channels) {
                            left.push(frame[0]);
                            right.push(frame[1]);
                        }
                    }
                }

                let _ = buffer.Unlock();
            }
        }

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| "MF".to_string());
        let is_lossy = !matches!(ext.as_str(), "WAV" | "FLAC");

        Ok(RawDecodedAudio {
            left,
            right,
            sample_rate: out_sr,
            original_channels: orig_channels,
            codec: format!("{ext} (Media Foundation)"),
            is_lossy,
        })
    }
}

#[cfg(not(windows))]
pub fn decode_via_media_foundation(_path: &Path) -> Result<RawDecodedAudio, String> {
    Err("Decodificação nativa WMA via Media Foundation está disponível apenas no Windows.".into())
}

/// Fast header-only duration probe via Windows Media Foundation (`MF_PD_DURATION`).
/// Reads zero PCM samples (~1-3 ms per file, ~0 MB RAM).
#[cfg(windows)]
pub fn probe_duration_media_foundation(path: &Path) -> Result<f64, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Media::MediaFoundation::{
        MFCreateSourceReaderFromURL, MFShutdown, MFStartup, MF_PD_DURATION,
        MF_SOURCE_READER_MEDIASOURCE, MF_VERSION, MFSTARTUP_NOSOCKET,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComMfGuard {
        com_initialized: bool,
    }
    impl Drop for ComMfGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
                if self.com_initialized {
                    CoUninitialize();
                }
            }
        }
    }

    unsafe {
        let com_hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let com_initialized = com_hr.is_ok();

        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
            .map_err(|e| format!("MFStartup falhou: {e}"))?;
        let _guard = ComMfGuard { com_initialized };

        let wide_path: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide_path.as_ptr()), None)
            .map_err(|e| format!("Media Foundation não abriu arquivo para probe: {e}"))?;

        let prop = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .map_err(|e| format!("MF_PD_DURATION indisponível: {e}"))?;

        let ticks_100ns = u64::try_from(&prop)
            .or_else(|_| i64::try_from(&prop).map(|v| v.max(0) as u64))
            .map_err(|e| format!("Falha ao converter MF_PD_DURATION: {e}"))?;

        let dur_sec = ticks_100ns as f64 / 10_000_000.0;
        if dur_sec.is_finite() && dur_sec > 0.0 {
            Ok(dur_sec)
        } else {
            Err("Duração MF inválida ou zero.".to_string())
        }
    }
}

#[cfg(not(windows))]
pub fn probe_duration_media_foundation(_path: &Path) -> Result<f64, String> {
    Err("Probe de duração via Media Foundation disponível apenas no Windows.".into())
}
