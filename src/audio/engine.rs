//! Native Windows WASAPI audio playback engine (Exclusive & Shared) with
//! zero-allocation hard-real-time render loop and deferred off-thread deallocation.

use crate::audio::dsp::{SplitLrProcessor, CLIP_WARNING_THRESHOLD};
use crate::audio::{
    AudioCommand, AudioTelemetry, DecodedTrack, OutputDeviceInfo, TelemetrySnapshot,
    TransportState, WasapiMode,
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

#[cfg(windows)]
use wasapi::{
    calculate_period_100ns, initialize_mta, Device, DeviceCollection, Direction, SampleType,
    StreamMode, WasapiError, WaveFormat,
};
#[cfg(windows)]
use windows::core::w;
#[cfg(windows)]
use windows::Win32::Media::Audio::AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED;
#[cfg(windows)]
use windows::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};

/// Active stream configuration negotiated with the OS audio driver.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ActiveStreamInfo {
    pub device_id: String,
    pub device_name: String,
    pub mode: WasapiMode,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub format_desc: String,
    pub fallback_notice: Option<String>,
}

/// Prevent Windows from turning off display or sleeping during live show mode (RNF-07).
pub fn set_show_awake_guard(keep_awake: bool) {
    #[cfg(windows)]
    unsafe {
        let flags = if keep_awake {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        let _ = SetThreadExecutionState(flags);
    }
    #[cfg(not(windows))]
    let _ = keep_awake;
}

/// Enumerate active Windows WASAPI playback devices (RF-14).
pub fn list_output_devices() -> Result<Vec<OutputDeviceInfo>, String> {
    #[cfg(windows)]
    {
        let _ = initialize_mta();
        let default_id = wasapi::get_default_device(&Direction::Render)
            .ok()
            .and_then(|d| d.get_id().ok());

        let collection = DeviceCollection::new(&Direction::Render)
            .map_err(|e| format!("Failed to enumerate WASAPI devices: {e:?}"))?;
        let count = collection
            .get_nbr_devices()
            .map_err(|e| format!("Failed to get device count: {e:?}"))?;

        let mut list = Vec::with_capacity(count as usize);
        for idx in 0..count {
            if let Ok(dev) = collection.get_device_at_index(idx) {
                let id = dev.get_id().unwrap_or_default();
                let name = dev
                    .get_friendlyname()
                    .unwrap_or_else(|_| format!("Audio Device #{idx}"));
                let is_default = default_id.as_deref() == Some(id.as_str());
                list.push(OutputDeviceInfo {
                    id,
                    name,
                    is_default,
                });
            }
        }
        Ok(list)
    }

    #[cfg(not(windows))]
    {
        Err("WASAPI backend is only supported on Windows.".to_string())
    }
}

/// Handle to the running real-time audio engine.
pub struct AudioEngine {
    cmd_tx: Producer<AudioCommand>,
    recycle_rx: Consumer<Arc<DecodedTrack>>,
    recycle_preroll_rx: Consumer<Arc<Vec<f32>>>,
    telemetry: Arc<AudioTelemetry>,
    stop_flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub stream_info: ActiveStreamInfo,
    pub stream_error: Arc<std::sync::Mutex<Option<String>>>,
}

impl AudioEngine {
    /// Start the audio engine on the selected device (or system default if `device_id` is None).
    /// If `WasapiMode::Exclusive` fails (e.g., device busy), automatically falls back to
    /// `WasapiMode::Shared` with a clear `fallback_notice`.
    pub fn start(
        device_id: Option<String>,
        requested_mode: WasapiMode,
        preferred_sample_rate: u32,
    ) -> Result<Self, String> {
        let (cmd_tx, cmd_rx) = RingBuffer::<AudioCommand>::new(128);
        let (recycle_tx, recycle_rx) = RingBuffer::<Arc<DecodedTrack>>::new(32);
        let (recycle_preroll_tx, recycle_preroll_rx) = RingBuffer::<Arc<Vec<f32>>>::new(32);
        let telemetry = Arc::new(AudioTelemetry::default());
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stream_error = Arc::new(std::sync::Mutex::new(None));

        let (init_tx, init_rx) = std::sync::mpsc::channel::<Result<ActiveStreamInfo, String>>();

        let tel_rt = Arc::clone(&telemetry);
        let stop_rt = Arc::clone(&stop_flag);
        let err_rt = Arc::clone(&stream_error);

        let thread = thread::Builder::new()
            .name("liveaudio-wasapi-rt".to_string())
            .spawn(move || {
                #[cfg(windows)]
                run_wasapi_thread(
                    device_id,
                    requested_mode,
                    preferred_sample_rate,
                    cmd_rx,
                    recycle_tx,
                    recycle_preroll_tx,
                    tel_rt,
                    stop_rt,
                    err_rt,
                    init_tx,
                );

                #[cfg(not(windows))]
                {
                    let _ = (
                        device_id,
                        requested_mode,
                        preferred_sample_rate,
                        cmd_rx,
                        recycle_tx,
                        recycle_preroll_tx,
                        tel_rt,
                        stop_rt,
                        err_rt,
                    );
                    let _ = init_tx.send(Err("WASAPI is only supported on Windows.".into()));
                }
            })
            .map_err(|e| format!("Failed to spawn audio thread: {e}"))?;

        let stream_info = init_rx
            .recv()
            .map_err(|_| "Audio thread terminated during initialization.".to_string())??;

        Ok(Self {
            cmd_tx,
            recycle_rx,
            recycle_preroll_rx,
            telemetry,
            stop_flag,
            thread: Some(thread),
            stream_info,
            stream_error,
        })
    }

    /// Push a command into the wait-free SPSC queue (never blocks).
    pub fn send(&mut self, cmd: AudioCommand) -> bool {
        self.drain_recycled();
        self.cmd_tx.push(cmd).is_ok()
    }

    /// Drop retired track & preroll buffers safely on the caller/UI thread (never on RT thread).
    pub fn drain_recycled(&mut self) {
        while let Ok(retired) = self.recycle_rx.pop() {
            drop(retired);
        }
        while let Ok(retired_preroll) = self.recycle_preroll_rx.pop() {
            drop(retired_preroll);
        }
    }

    pub fn telemetry(&self) -> TelemetrySnapshot {
        self.telemetry.snapshot()
    }

    pub fn reset_telemetry(&self) {
        self.telemetry.reset_sticky();
    }

    pub fn last_stream_error(&self) -> Option<String> {
        self.stream_error.lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        self.drain_recycled();
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
enum OutputSampleEncoding {
    Float32,
    Int32,
    Int24Packed,
    Int16,
}

#[cfg(windows)]
fn resolve_device(device_id: Option<&str>) -> Result<Device, String> {
    if let Some(target_id) = device_id {
        let collection = DeviceCollection::new(&Direction::Render)
            .map_err(|e| format!("Device enumeration failed: {e:?}"))?;
        let count = collection.get_nbr_devices().unwrap_or(0);
        for idx in 0..count {
            if let Ok(dev) = collection.get_device_at_index(idx) {
                if dev.get_id().ok().as_deref() == Some(target_id) {
                    return Ok(dev);
                }
            }
        }
    }
    wasapi::get_default_device(&Direction::Render)
        .map_err(|e| format!("No default WASAPI output device found: {e:?}"))
}

#[cfg(windows)]
fn classify_encoding(fmt: &WaveFormat) -> Result<OutputSampleEncoding, String> {
    let bits_per_sample = fmt.get_bitspersample();
    let valid_bits = fmt.get_validbitspersample();
    match fmt.get_subformat() {
        Ok(SampleType::Float) if bits_per_sample == 32 => Ok(OutputSampleEncoding::Float32),
        Ok(SampleType::Int) if bits_per_sample == 32 => Ok(OutputSampleEncoding::Int32),
        Ok(SampleType::Int) if bits_per_sample == 24 => Ok(OutputSampleEncoding::Int24Packed),
        Ok(SampleType::Int) if bits_per_sample == 16 => Ok(OutputSampleEncoding::Int16),
        other => Err(format!(
            "Unsupported WASAPI sample format: {:?} ({}-bit, valid {}-bit)",
            other, bits_per_sample, valid_bits
        )),
    }
}

#[cfg(windows)]
fn try_init_exclusive(
    device: &Device,
    preferred_sr: u32,
) -> Result<(wasapi::AudioClient, WaveFormat, OutputSampleEncoding), String> {
    let mut rates = vec![preferred_sr];
    if preferred_sr != 48_000 {
        rates.push(48_000);
    }
    if preferred_sr != 44_100 {
        rates.push(44_100);
    }

    let candidates: &[(usize, usize, SampleType)] = &[
        (32, 32, SampleType::Float),
        (32, 24, SampleType::Int),
        (24, 24, SampleType::Int),
        (16, 16, SampleType::Int),
    ];

    let mut audio_client = device
        .get_iaudioclient()
        .map_err(|e| format!("get_iaudioclient failed: {e:?}"))?;

    let mut negotiated: Option<WaveFormat> = None;
    'search: for &sr in &rates {
        for &(store_bits, valid_bits, ref stype) in candidates {
            let desired = WaveFormat::new(store_bits, valid_bits, stype, sr as usize, 2, None);
            if let Ok(supported) = audio_client.is_supported_exclusive_with_quirks(&desired) {
                negotiated = Some(supported);
                break 'search;
            }
        }
    }

    let fmt = negotiated.ok_or_else(|| {
        "Device does not support stereo 48k/44.1k WASAPI Exclusive format.".to_string()
    })?;
    let encoding = classify_encoding(&fmt)?;

    let (def_period, min_period) = audio_client
        .get_device_period()
        .map_err(|e| format!("get_device_period failed: {e:?}"))?;

    // Target ~5.33 ms (256 frames @ 48 kHz) or device minimum, aligned to 128 bytes for HDA compatibility.
    let target_hns = calculate_period_100ns(256, fmt.get_samplespersec() as i64)
        .max(min_period)
        .min(def_period.max(min_period));
    let aligned_hns = audio_client
        .calculate_aligned_period_near(target_hns, Some(128), &fmt)
        .unwrap_or(def_period);

    let mode = StreamMode::EventsExclusive {
        period_hns: aligned_hns,
    };

    match audio_client.initialize_client(&fmt, &Direction::Render, &mode) {
        Ok(()) => Ok((audio_client, fmt, encoding)),
        Err(WasapiError::Windows(werr)) if werr.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
            let aligned_frames = audio_client
                .get_buffer_size()
                .map_err(|e| format!("get_buffer_size after align error failed: {e:?}"))?;
            let retry_hns =
                calculate_period_100ns(aligned_frames as i64, fmt.get_samplespersec() as i64);
            let mut retry_client = device
                .get_iaudioclient()
                .map_err(|e| format!("re-acquiring IAudioClient failed: {e:?}"))?;
            let retry_mode = StreamMode::EventsExclusive {
                period_hns: retry_hns,
            };
            retry_client
                .initialize_client(&fmt, &Direction::Render, &retry_mode)
                .map_err(|e| format!("WASAPI Exclusive retry initialize failed: {e:?}"))?;
            Ok((retry_client, fmt, encoding))
        }
        Err(e) => Err(format!("WASAPI Exclusive initialize failed: {e:?}")),
    }
}

#[cfg(windows)]
fn try_init_shared(
    device: &Device,
    preferred_sr: u32,
) -> Result<(wasapi::AudioClient, WaveFormat, OutputSampleEncoding), String> {
    let mut audio_client = device
        .get_iaudioclient()
        .map_err(|e| format!("get_iaudioclient failed: {e:?}"))?;

    let mix_fmt = audio_client
        .get_mixformat()
        .map_err(|e| format!("get_mixformat failed: {e:?}"))?;
    let sr = mix_fmt.get_samplespersec() as usize;
    let target_sr = if sr > 0 { sr } else { preferred_sr as usize };

    // Request stereo Float32 with Windows autoconvert enabled (safe for Shared mode).
    let desired = WaveFormat::new(32, 32, &SampleType::Float, target_sr, 2, None);
    let (def_period, _) = audio_client
        .get_device_period()
        .map_err(|e| format!("get_device_period failed: {e:?}"))?;

    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: def_period,
    };
    audio_client
        .initialize_client(&desired, &Direction::Render, &mode)
        .map_err(|e| format!("WASAPI Shared initialize failed: {e:?}"))?;

    Ok((audio_client, desired, OutputSampleEncoding::Float32))
}

#[cfg(windows)]
#[inline(always)]
fn encode_sample_le(sample: f32, encoding: OutputSampleEncoding, dst: &mut [u8]) {
    let clamped = sample.clamp(-1.0, 1.0);
    match encoding {
        OutputSampleEncoding::Float32 => {
            dst[..4].copy_from_slice(&clamped.to_le_bytes());
        }
        OutputSampleEncoding::Int32 => {
            let v = (clamped as f64 * 2_147_483_647.0).round() as i32;
            dst[..4].copy_from_slice(&v.to_le_bytes());
        }
        OutputSampleEncoding::Int24Packed => {
            let v = (clamped as f64 * 8_388_607.0).round() as i32;
            let b = v.to_le_bytes();
            dst[0] = b[0];
            dst[1] = b[1];
            dst[2] = b[2];
        }
        OutputSampleEncoding::Int16 => {
            let v = (clamped as f64 * 32_767.0).round() as i16;
            dst[..2].copy_from_slice(&v.to_le_bytes());
        }
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn run_wasapi_thread(
    device_id: Option<String>,
    requested_mode: WasapiMode,
    preferred_sr: u32,
    mut cmd_rx: Consumer<AudioCommand>,
    mut recycle_tx: Producer<Arc<DecodedTrack>>,
    mut recycle_preroll_tx: Producer<Arc<Vec<f32>>>,
    telemetry: Arc<AudioTelemetry>,
    stop_flag: Arc<AtomicBool>,
    stream_error: Arc<std::sync::Mutex<Option<String>>>,
    init_tx: std::sync::mpsc::Sender<Result<ActiveStreamInfo, String>>,
) {
    if let Err(hr) = initialize_mta().ok() {
        let _ = init_tx.send(Err(format!("COM MTA init failed: {hr:?}")));
        return;
    }

    // Elevate thread priority via Windows MMCSS ("Pro Audio") for deterministic callbacks.
    let mut mmcss_task_idx: u32 = 0;
    let mmcss_handle = unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut mmcss_task_idx) }.ok();

    let device = match resolve_device(device_id.as_deref()) {
        Ok(d) => d,
        Err(e) => {
            let _ = init_tx.send(Err(e));
            if let Some(h) = mmcss_handle {
                let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
            }
            return;
        }
    };

    let dev_id = device.get_id().unwrap_or_default();
    let dev_name = device
        .get_friendlyname()
        .unwrap_or_else(|_| "Unknown WASAPI Device".to_string());

    let (audio_client, wave_fmt, encoding, active_mode, fallback_notice) = match requested_mode {
        WasapiMode::Exclusive => match try_init_exclusive(&device, preferred_sr) {
            Ok((client, fmt, enc)) => (client, fmt, enc, WasapiMode::Exclusive, None),
            Err(excl_err) => match try_init_shared(&device, preferred_sr) {
                Ok((client, fmt, enc)) => (
                    client,
                    fmt,
                    enc,
                    WasapiMode::Shared,
                    Some(format!(
                        "WASAPI Exclusive indisponível ({excl_err}); operando em WASAPI Shared."
                    )),
                ),
                Err(shared_err) => {
                    let _ = init_tx.send(Err(format!(
                        "Falha em Exclusive ({excl_err}) e Shared ({shared_err})"
                    )));
                    if let Some(h) = mmcss_handle {
                        let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
                    }
                    return;
                }
            },
        },
        WasapiMode::Shared => match try_init_shared(&device, preferred_sr) {
            Ok((client, fmt, enc)) => (client, fmt, enc, WasapiMode::Shared, None),
            Err(e) => {
                let _ = init_tx.send(Err(e));
                if let Some(h) = mmcss_handle {
                    let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
                }
                return;
            }
        },
    };

    let sample_rate = wave_fmt.get_samplespersec();
    let block_align = wave_fmt.get_blockalign() as usize;
    let bytes_per_sample = block_align / 2;
    let buffer_frames = audio_client.get_buffer_size().unwrap_or(256);

    let h_event = match audio_client.set_get_eventhandle() {
        Ok(h) => h,
        Err(e) => {
            let _ = init_tx.send(Err(format!("set_get_eventhandle failed: {e:?}")));
            if let Some(h) = mmcss_handle {
                let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
            }
            return;
        }
    };

    let render_client = match audio_client.get_audiorenderclient() {
        Ok(rc) => rc,
        Err(e) => {
            let _ = init_tx.send(Err(format!("get_audiorenderclient failed: {e:?}")));
            if let Some(h) = mmcss_handle {
                let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
            }
            return;
        }
    };

    // Pre-allocate scratch output buffer ONCE before starting stream (ZERO RT allocations!).
    let mut scratch_bytes = vec![0u8; buffer_frames as usize * block_align];

    // Prime initial buffer with silence so WASAPI starts cleanly with zero glitch.
    if let Ok(avail) = audio_client.get_available_space_in_frames() {
        let frames = (avail as usize).min(buffer_frames as usize);
        if frames > 0 {
            let byte_len = frames * block_align;
            scratch_bytes[..byte_len].fill(0);
            let _ = render_client.write_to_device(frames, &scratch_bytes[..byte_len], None);
        }
    }

    if let Err(e) = audio_client.start_stream() {
        let _ = init_tx.send(Err(format!("start_stream failed: {e:?}")));
        if let Some(h) = mmcss_handle {
            let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
        }
        return;
    }

    telemetry.sample_rate.store(sample_rate, Ordering::Relaxed);
    telemetry
        .buffer_frames
        .store(buffer_frames, Ordering::Relaxed);

    let format_desc = format!(
        "{} Hz, {}-bit {:?}",
        sample_rate,
        wave_fmt.get_bitspersample(),
        encoding
    );
    let _ = init_tx.send(Ok(ActiveStreamInfo {
        device_id: dev_id,
        device_name: dev_name,
        mode: active_mode,
        sample_rate,
        buffer_frames,
        format_desc,
        fallback_notice,
    }));

    // Real-time DSP & transport state (all stack/pre-allocated, zero heap ops inside loop).
    let mut dsp = SplitLrProcessor::new(sample_rate);
    let mut active_track: Option<Arc<DecodedTrack>> = None;
    let mut active_preroll: Option<Arc<Vec<f32>>> = None;
    let mut cursor_frame: usize = 0;
    let mut preroll_cursor: usize = 0;
    let mut trim_trailing_silence: bool = true;
    let mut auto_end_pending: bool = false;

    let mut meter_peak_l = 0.0f32;
    let mut meter_peak_r = 0.0f32;

    while !stop_flag.load(Ordering::Acquire) {
        if h_event.wait_for_event(250).is_err() {
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            // Timeout without stop flag can indicate stalled/disconnected device.
            telemetry.underrun_count.fetch_add(1, Ordering::Relaxed);
            continue;
        }

        let cb_start = Instant::now();

        // 1. Drain lock-free command queue.
        while let Ok(cmd) = cmd_rx.pop() {
            match cmd {
                AudioCommand::LoadActiveTrack {
                    track: new_track,
                    trim_l_linear,
                    trim_r_linear,
                    preroll_l,
                } => {
                    let total = new_track.effective_frame_count(trim_trailing_silence) as u64;
                    if let Some(old) = active_track.replace(new_track) {
                        // Defer drop off the RT thread via lock-free recycle queue!
                        let _ = recycle_tx.push(old);
                    }
                    if let Some(old_pre) = std::mem::replace(&mut active_preroll, preroll_l) {
                        let _ = recycle_preroll_tx.push(old_pre);
                    }
                    cursor_frame = 0;
                    preroll_cursor = 0;
                    auto_end_pending = false;
                    dsp.set_track_trim_l(trim_l_linear);
                    dsp.set_track_trim_r(trim_r_linear);
                    telemetry.position_frames.store(0, Ordering::Relaxed);
                    telemetry.total_frames.store(total, Ordering::Relaxed);
                }
                AudioCommand::LoadAndPlay {
                    track: new_track,
                    trim_l_linear,
                    trim_r_linear,
                    preroll_l,
                } => {
                    let was_playing = dsp.transport_state() != TransportState::Stopped;
                    let total = new_track.effective_frame_count(trim_trailing_silence) as u64;
                    if let Some(old) = active_track.replace(new_track) {
                        let _ = recycle_tx.push(old);
                    }
                    if let Some(old_pre) = std::mem::replace(&mut active_preroll, preroll_l) {
                        let _ = recycle_preroll_tx.push(old_pre);
                    }
                    cursor_frame = 0;
                    preroll_cursor = 0;
                    auto_end_pending = false;
                    dsp.set_track_trim_l(trim_l_linear);
                    dsp.set_track_trim_r(trim_r_linear);
                    telemetry.position_frames.store(0, Ordering::Relaxed);
                    telemetry.total_frames.store(total, Ordering::Relaxed);
                    if total > 0 {
                        dsp.start_play();
                        if was_playing {
                            dsp.trigger_seek_micro_fade();
                        }
                    }
                }
                AudioCommand::Play => {
                    if let Some(ref track) = active_track {
                        let effective_total = track.effective_frame_count(trim_trailing_silence);
                        if cursor_frame >= effective_total {
                            cursor_frame = 0;
                            preroll_cursor = 0;
                        }
                        auto_end_pending = false;
                        dsp.start_play();
                    }
                }
                AudioCommand::Seek(target_frame) => {
                    if let Some(ref track) = active_track {
                        let effective_total = track.effective_frame_count(trim_trailing_silence);
                        let max_frame = effective_total.saturating_sub(1);
                        cursor_frame = (target_frame as usize).min(max_frame);
                        // Seeking explicitly into the track bypasses the title preroll announcement.
                        preroll_cursor = active_preroll.as_ref().map(|p| p.len()).unwrap_or(0);
                        auto_end_pending = false;
                        telemetry
                            .position_frames
                            .store(cursor_frame as u64, Ordering::Relaxed);
                        dsp.trigger_seek_micro_fade();
                    }
                }
                AudioCommand::Stop => {
                    auto_end_pending = false;
                    dsp.trigger_stop();
                }
                AudioCommand::PanicStop => {
                    auto_end_pending = false;
                    dsp.trigger_panic_stop();
                }
                AudioCommand::SetGainL(g) => dsp.set_gain_l(g),
                AudioCommand::SetGainR(g) => dsp.set_gain_r(g),
                AudioCommand::SetMuteL(m) => dsp.set_mute_l(m),
                AudioCommand::SetMuteR(m) => dsp.set_mute_r(m),
                AudioCommand::SetTrackTrimL(t) => dsp.set_track_trim_l(t),
                AudioCommand::SetTrackTrimR(t) => dsp.set_track_trim_r(t),
                AudioCommand::SetTrimTrailingSilence(enabled) => {
                    trim_trailing_silence = enabled;
                    if let Some(ref track) = active_track {
                        let total = track.effective_frame_count(trim_trailing_silence) as u64;
                        telemetry.total_frames.store(total, Ordering::Relaxed);
                    }
                }
                AudioCommand::SetTestTone(ch) => dsp.set_test_tone(ch),
                AudioCommand::ResetTelemetry => telemetry.reset_sticky(),
            }
        }

        // 2. Query available frames in WASAPI render buffer.
        let frames_to_write = match active_mode {
            WasapiMode::Exclusive => buffer_frames as usize,
            WasapiMode::Shared => match audio_client.get_available_space_in_frames() {
                Ok(n) => (n as usize).min(buffer_frames as usize),
                Err(e) => {
                    if let Ok(mut guard) = stream_error.try_lock() {
                        *guard = Some(format!("Dispositivo de áudio desconectado/erro: {e:?}"));
                    }
                    break;
                }
            },
        };

        if frames_to_write == 0 {
            continue;
        }

        let byte_len = frames_to_write * block_align;
        let out_slice = &mut scratch_bytes[..byte_len];

        let mut block_peak_l = 0.0f32;
        let mut block_peak_r = 0.0f32;

        // 3. Render stereo frames with strict L/R separation.
        for f in 0..frames_to_write {
            let (in_l, in_r) = if dsp.transport_state() != TransportState::Stopped {
                if let Some(ref preroll) = active_preroll {
                    if preroll_cursor < preroll.len() {
                        let s_l = preroll[preroll_cursor];
                        preroll_cursor += 1;
                        // RN-01: Preroll announcement plays EXCLUSIVELY on L (Click); R (VS/PA) is 0.0!
                        (s_l, 0.0)
                    } else if let Some(ref track) = active_track {
                        let raw_total = track.frame_count();
                        let effective_total = track.effective_frame_count(trim_trailing_silence);
                        if cursor_frame < raw_total {
                            let s = (track.left[cursor_frame], track.right[cursor_frame]);
                            cursor_frame += 1;
                            if cursor_frame >= effective_total
                                && dsp.transport_state() == TransportState::Playing
                            {
                                // Reached effective end (full or trimmed R silence) — fade out click-free
                                // and fire track_finished_seq once the 15 ms cosine fade completes.
                                auto_end_pending = true;
                                dsp.trigger_stop();
                            }
                            s
                        } else {
                            if dsp.transport_state() == TransportState::Playing {
                                auto_end_pending = true;
                                dsp.trigger_stop();
                            }
                            (0.0, 0.0)
                        }
                    } else {
                        (0.0, 0.0)
                    }
                } else if let Some(ref track) = active_track {
                    let raw_total = track.frame_count();
                    let effective_total = track.effective_frame_count(trim_trailing_silence);
                    if cursor_frame < raw_total {
                        let s = (track.left[cursor_frame], track.right[cursor_frame]);
                        cursor_frame += 1;
                        if cursor_frame >= effective_total
                            && dsp.transport_state() == TransportState::Playing
                        {
                            auto_end_pending = true;
                            dsp.trigger_stop();
                        }
                        s
                    } else {
                        if dsp.transport_state() == TransportState::Playing {
                            auto_end_pending = true;
                            dsp.trigger_stop();
                        }
                        (0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0)
                }
            } else {
                (0.0, 0.0)
            };

            let (out_l, out_r, fade_done) = dsp.process_frame(in_l, in_r);
            if fade_done {
                cursor_frame = 0;
                preroll_cursor = 0;
                if auto_end_pending {
                    auto_end_pending = false;
                    // Publish Stopped state BEFORE Release-incrementing track_finished_seq
                    // so the UI never observes a stale FadingOut state alongside the finish event.
                    telemetry
                        .transport_state
                        .store(TransportState::Stopped as u8, Ordering::Relaxed);
                    telemetry.track_finished_seq.fetch_add(1, Ordering::Release);
                }
            }

            block_peak_l = block_peak_l.max(out_l.abs());
            block_peak_r = block_peak_r.max(out_r.abs());

            let frame_offset = f * block_align;
            encode_sample_le(
                out_l,
                encoding,
                &mut out_slice[frame_offset..frame_offset + bytes_per_sample],
            );
            encode_sample_le(
                out_r,
                encoding,
                &mut out_slice[frame_offset + bytes_per_sample..frame_offset + block_align],
            );
        }

        // 4. Write rendered block to WASAPI hardware buffer.
        if let Err(e) = render_client.write_to_device(frames_to_write, out_slice, None) {
            telemetry.underrun_count.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut guard) = stream_error.try_lock() {
                *guard = Some(format!("Erro de escrita WASAPI: {e:?}"));
            }
            break;
        }

        // 5. Update lock-free telemetry atomics.
        meter_peak_l = block_peak_l.max(meter_peak_l * 0.85);
        meter_peak_r = block_peak_r.max(meter_peak_r * 0.85);
        telemetry
            .peak_l_bits
            .store(meter_peak_l.to_bits(), Ordering::Relaxed);
        telemetry
            .peak_r_bits
            .store(meter_peak_r.to_bits(), Ordering::Relaxed);
        if block_peak_l >= CLIP_WARNING_THRESHOLD {
            telemetry.clip_l.store(true, Ordering::Relaxed);
        }
        if block_peak_r >= CLIP_WARNING_THRESHOLD {
            telemetry.clip_r.store(true, Ordering::Relaxed);
        }

        let display_pos = if let Some(ref track) = active_track {
            cursor_frame.min(track.effective_frame_count(trim_trailing_silence)) as u64
        } else {
            cursor_frame as u64
        };
        telemetry
            .position_frames
            .store(display_pos, Ordering::Relaxed);
        telemetry
            .transport_state
            .store(dsp.transport_state() as u8, Ordering::Relaxed);

        let elapsed_us = cb_start.elapsed().as_secs_f64() * 1_000_000.0;
        let budget_us = (frames_to_write as f64 / sample_rate as f64) * 1_000_000.0;
        let load_x100 = ((elapsed_us / budget_us.max(1.0)) * 10_000.0).min(100_000.0) as u32;
        telemetry
            .callback_load_x100
            .store(load_x100, Ordering::Relaxed);
        let prev_max = telemetry.max_callback_load_x100.load(Ordering::Relaxed);
        if load_x100 > prev_max {
            telemetry
                .max_callback_load_x100
                .store(load_x100, Ordering::Relaxed);
        }
    }

    let _ = audio_client.stop_stream();
    if let Some(old) = active_track.take() {
        let _ = recycle_tx.push(old);
    }
    if let Some(old_pre) = active_preroll.take() {
        let _ = recycle_preroll_tx.push(old_pre);
    }
    if let Some(h) = mmcss_handle {
        let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
    }
}
