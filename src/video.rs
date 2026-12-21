//! Native Windows Media Foundation (`MFSourceReader`) streaming video decoder for `.mp4`.
//!
//! Design guarantees for live shows:
//! - Audio is NEVER played by this module — 100% of audio flows through the WASAPI L/R engine.
//! - Master-clock synchronized: reads lock-free audio position (`audio_pos_us`) updated from
//!   WASAPI telemetry so video stays locked even across TTS preroll, Seek, and Pitch Shifting.
//! - Streaming on a dedicated low-priority thread (`liveaudio-video-worker`), holding at most
//!   1–2 frames in memory and freeing all decoder buffers immediately when closed (0 MB idle).
//! - Caps output resolution to 720p (`1280×720`) proportionally with crisp bilinear downscaling
//!   so lyrics stay sharp while keeping GPU upload & CPU lightweight on stage laptops.
//! - Automatic frame dropping if decoding lags behind audio, plus native `SetCurrentPosition`
//!   seek when the operator scrubs the progress bar.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Maximum video display resolution (720p cap for fast, crisp stage lyric playback).
pub const MAX_VIDEO_WIDTH: u32 = 1280;
pub const MAX_VIDEO_HEIGHT: u32 = 720;

/// Single decoded RGBA video frame ready for GPU texture upload.
pub struct VideoFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    #[allow(dead_code)]
    pub pts_us: u64,
}

enum VideoCommand {
    /// Open or seamlessly switch to a new `.mp4` video file without closing the window.
    Open(PathBuf),
    /// Close active video reader and release decoder/frame memory immediately.
    Close,
    Shutdown,
}

/// Handle to the background streaming video decoder worker.
pub struct VideoPlayer {
    cmd_tx: Sender<VideoCommand>,
    latest_frame: Arc<Mutex<Option<VideoFrame>>>,
    last_error: Arc<Mutex<Option<String>>>,
    audio_pos_us: Arc<AtomicU64>,
    audio_playing: Arc<AtomicBool>,
    active_path: Option<PathBuf>,
    thread: Option<JoinHandle<()>>,
}

impl VideoPlayer {
    pub fn new() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<VideoCommand>();
        let latest_frame = Arc::new(Mutex::new(None));
        let last_error = Arc::new(Mutex::new(None));
        let audio_pos_us = Arc::new(AtomicU64::new(0));
        let audio_playing = Arc::new(AtomicBool::new(false));

        let frame_w = Arc::clone(&latest_frame);
        let err_w = Arc::clone(&last_error);
        let pos_w = Arc::clone(&audio_pos_us);
        let play_w = Arc::clone(&audio_playing);

        let thread = thread::Builder::new()
            .name("liveaudio-video-worker".to_string())
            .spawn(move || {
                run_video_worker(cmd_rx, frame_w, err_w, pos_w, play_w);
            })
            .expect("Failed to spawn video worker thread");

        Self {
            cmd_tx,
            latest_frame,
            last_error,
            audio_pos_us,
            audio_playing,
            active_path: None,
            thread: Some(thread),
        }
    }

    /// Open a video file (or switch seamlessly to another `.mp4` if already open).
    pub fn open(&mut self, path: PathBuf) {
        if self.active_path.as_ref() == Some(&path) {
            return;
        }
        self.active_path = Some(path.clone());
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = None;
        }
        let _ = self.cmd_tx.send(VideoCommand::Open(path));
    }

    /// Close the active video decoder and free its memory immediately.
    pub fn close(&mut self) {
        if self.active_path.is_none() {
            return;
        }
        self.active_path = None;
        if let Ok(mut guard) = self.latest_frame.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = None;
        }
        let _ = self.cmd_tx.send(VideoCommand::Close);
    }

    pub fn active_path(&self) -> Option<&Path> {
        self.active_path.as_deref()
    }

    /// Publish the WASAPI master audio clock lock-free to the video worker.
    pub fn update_audio_clock(&self, pos_us: u64, playing: bool) {
        self.audio_pos_us.store(pos_us, Ordering::Relaxed);
        self.audio_playing.store(playing, Ordering::Relaxed);
    }

    /// Pop the newest decoded frame if one arrived since the last UI tick (non-blocking).
    pub fn take_latest_frame(&self) -> Option<VideoFrame> {
        self.latest_frame.try_lock().ok().and_then(|mut g| g.take())
    }

    /// Read any non-fatal video error (audio keeps playing regardless).
    pub fn last_error(&self) -> Option<String> {
        self.last_error.try_lock().ok().and_then(|g| g.clone())
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(VideoCommand::Shutdown);
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

/// Compute proportional output dimensions capped at `MAX_VIDEO_WIDTH x MAX_VIDEO_HEIGHT` (720p).
pub fn compute_target_video_size(src_w: u32, src_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (0, 0);
    }
    if src_w <= MAX_VIDEO_WIDTH && src_h <= MAX_VIDEO_HEIGHT {
        return (src_w, src_h);
    }
    let scale = (MAX_VIDEO_WIDTH as f64 / src_w as f64)
        .min(MAX_VIDEO_HEIGHT as f64 / src_h as f64);
    let dst_w = ((src_w as f64 * scale).round() as u32).clamp(2, MAX_VIDEO_WIDTH);
    let dst_h = ((src_h as f64 * scale).round() as u32).clamp(2, MAX_VIDEO_HEIGHT);
    (dst_w, dst_h)
}

/// Convert a Windows Media Foundation `RGB32` (BGRA, top-down or bottom-up stride) frame
/// into tightly packed `RGBA` scaled proportionally to `(dst_w, dst_h)` in a single pass,
/// cropping any H.264 macroblock padding (`vis_w <= buf_w`, `vis_h <= buf_h`).
fn bgra_to_rgba_scaled(
    src: &[u8],
    vis_w: usize,
    vis_h: usize,
    buf_h: usize,
    stride: i32,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    let abs_stride = stride.unsigned_abs() as usize;
    let bottom_up = stride < 0;
    let mut out = vec![0u8; dst_w * dst_h * 4];

    if vis_w == 0 || vis_h == 0 || abs_stride < vis_w * 4 {
        return out;
    }
    let actual_rows = (src.len() / abs_stride).min(buf_h.max(vis_h));
    if actual_rows < vis_h {
        return out;
    }

    // Fast path: 1:1 resolution (no scaling needed, just BGRA -> RGBA swizzle).
    if dst_w == vis_w && dst_h == vis_h {
        for y in 0..dst_h {
            let sy = if bottom_up { actual_rows - 1 - y } else { y };
            let src_row = &src[sy * abs_stride..sy * abs_stride + vis_w * 4];
            let dst_row = &mut out[y * dst_w * 4..(y + 1) * dst_w * 4];
            for (s_px, d_px) in src_row.chunks_exact(4).zip(dst_row.chunks_exact_mut(4)) {
                d_px[0] = s_px[2]; // R
                d_px[1] = s_px[1]; // G
                d_px[2] = s_px[0]; // B
                d_px[3] = 255;     // A
            }
        }
        return out;
    }

    // Crisp fixed-point bilinear downscale (16-bit fractional weights) for sharp lyrics at 720p.
    let mut x_idx0 = Vec::with_capacity(dst_w);
    let mut x_idx1 = Vec::with_capacity(dst_w);
    let mut x_frac = Vec::with_capacity(dst_w);
    let x_scale = (vis_w as f64) / (dst_w as f64);
    for dx in 0..dst_w {
        let fx = ((dx as f64 + 0.5) * x_scale - 0.5).clamp(0.0, (vis_w - 1) as f64);
        let x0 = fx.floor() as usize;
        let x1 = (x0 + 1).min(vis_w - 1);
        let w = ((fx - x0 as f64) * 256.0).round() as u32;
        x_idx0.push(x0 * 4);
        x_idx1.push(x1 * 4);
        x_frac.push(w);
    }

    let y_scale = (vis_h as f64) / (dst_h as f64);
    for dy in 0..dst_h {
        let fy = ((dy as f64 + 0.5) * y_scale - 0.5).clamp(0.0, (vis_h - 1) as f64);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(vis_h - 1);
        let wy = ((fy - y0 as f64) * 256.0).round() as u32;
        let wy_inv = 256 - wy;

        let sy0 = if bottom_up { actual_rows - 1 - y0 } else { y0 };
        let sy1 = if bottom_up { actual_rows - 1 - y1 } else { y1 };
        let row0 = &src[sy0 * abs_stride..sy0 * abs_stride + vis_w * 4];
        let row1 = &src[sy1 * abs_stride..sy1 * abs_stride + vis_w * 4];
        let dst_row = &mut out[dy * dst_w * 4..(dy + 1) * dst_w * 4];

        for dx in 0..dst_w {
            let o0 = x_idx0[dx];
            let o1 = x_idx1[dx];
            let wx = x_frac[dx];
            let wx_inv = 256 - wx;

            let w00 = wx_inv * wy_inv;
            let w10 = wx * wy_inv;
            let w01 = wx_inv * wy;
            let w11 = wx * wy;

            // BGRA indices: B=0, G=1, R=2
            let r = (row0[o0 + 2] as u32 * w00
                + row0[o1 + 2] as u32 * w10
                + row1[o0 + 2] as u32 * w01
                + row1[o1 + 2] as u32 * w11
                + 32768)
                >> 16;
            let g = (row0[o0 + 1] as u32 * w00
                + row0[o1 + 1] as u32 * w10
                + row1[o0 + 1] as u32 * w01
                + row1[o1 + 1] as u32 * w11
                + 32768)
                >> 16;
            let b = (row0[o0] as u32 * w00
                + row0[o1] as u32 * w10
                + row1[o0] as u32 * w01
                + row1[o1] as u32 * w11
                + 32768)
                >> 16;

            let d = dx * 4;
            dst_row[d] = r as u8;
            dst_row[d + 1] = g as u8;
            dst_row[d + 2] = b as u8;
            dst_row[d + 3] = 255;
        }
    }

    out
}

fn run_video_worker(
    cmd_rx: Receiver<VideoCommand>,
    latest_frame: Arc<Mutex<Option<VideoFrame>>>,
    last_error: Arc<Mutex<Option<String>>>,
    audio_pos_us: Arc<AtomicU64>,
    audio_playing: Arc<AtomicBool>,
) {
    #[cfg(windows)]
    {
        use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MF_VERSION, MFSTARTUP_NOSOCKET};
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

        let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        let mf_ok = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.is_ok();

        let mut reader: Option<MfVideoReader> = None;
        let mut pending_frame: Option<VideoFrame> = None;
        let mut last_shown_pts_us: u64 = 0;
        let mut reached_eof = false;

        'main: loop {
            // 1. If idle (no video open), block cleanly with 0% CPU until a command arrives.
            if reader.is_none() {
                match cmd_rx.recv() {
                    Ok(VideoCommand::Open(path)) => {
                        open_reader(
                            &path,
                            &mut reader,
                            &mut pending_frame,
                            &mut last_shown_pts_us,
                            &mut reached_eof,
                            &latest_frame,
                            &last_error,
                        );
                    }
                    Ok(VideoCommand::Close) => {}
                    Ok(VideoCommand::Shutdown) | Err(_) => break 'main,
                }
                continue;
            }

            // 2. Drain any pending commands (latest-wins for Open/Close/Shutdown).
            let mut latest_cmd: Option<VideoCommand> = None;
            while let Ok(cmd) = cmd_rx.try_recv() {
                let is_shutdown = matches!(cmd, VideoCommand::Shutdown);
                latest_cmd = Some(cmd);
                if is_shutdown {
                    break;
                }
            }
            if let Some(cmd) = latest_cmd {
                match cmd {
                    VideoCommand::Open(path) => {
                        open_reader(
                            &path,
                            &mut reader,
                            &mut pending_frame,
                            &mut last_shown_pts_us,
                            &mut reached_eof,
                            &latest_frame,
                            &last_error,
                        );
                        continue;
                    }
                    VideoCommand::Close => {
                        reader = None;
                        pending_frame = None;
                        reached_eof = false;
                        if let Ok(mut g) = latest_frame.lock() {
                            *g = None;
                        }
                        continue;
                    }
                    VideoCommand::Shutdown => break 'main,
                }
            }

            let target_us = audio_pos_us.load(Ordering::Relaxed);
            let playing = audio_playing.load(Ordering::Relaxed);

            // 3. Detect backward seek (> 450 ms) or large forward jump (> 1.2 s) and resync via MF.
            let needs_seek = (target_us + 450_000 < last_shown_pts_us)
                || (target_us > last_shown_pts_us + 1_200_000 && (reached_eof || playing));

            if needs_seek {
                if let Some(ref mut r) = reader {
                    if r.seek_to_us(target_us).is_ok() {
                        pending_frame = None;
                        reached_eof = false;
                        last_shown_pts_us = target_us;
                        // Immediately decode and show the frame at the new seek target.
                        if let Ok(Some(f)) = r.read_frame_at_or_after(target_us) {
                            last_shown_pts_us = f.pts_us;
                            if let Ok(mut g) = latest_frame.lock() {
                                *g = Some(f);
                            }
                        }
                    }
                }
                continue;
            }

            if !playing || reached_eof {
                thread::sleep(Duration::from_millis(12));
                continue;
            }

            // 4. Decode next frame if we don't already have one waiting for its presentation timestamp.
            if pending_frame.is_none() {
                if let Some(ref mut r) = reader {
                    match r.read_next_frame_dropping_late(target_us) {
                        Ok(Some(frame)) => {
                            pending_frame = Some(frame);
                        }
                        Ok(None) => {
                            reached_eof = true;
                            continue;
                        }
                        Err(e) => {
                            if let Ok(mut g) = last_error.lock() {
                                *g = Some(e);
                            }
                            reached_eof = true;
                            continue;
                        }
                    }
                }
            }

            // 5. Present frame when audio master clock reaches its PTS (8 ms lookahead window).
            if let Some(ref frame) = pending_frame {
                if target_us + 8_000 >= frame.pts_us {
                    let ready = pending_frame.take().unwrap();
                    last_shown_pts_us = ready.pts_us;
                    if let Ok(mut g) = latest_frame.lock() {
                        *g = Some(ready);
                    }
                } else {
                    let wait_us = frame.pts_us.saturating_sub(target_us + 4_000);
                    let sleep_ms = (wait_us / 1_000).clamp(2, 12);
                    thread::sleep(Duration::from_millis(sleep_ms));
                }
            }
        }

        drop(reader);
        if mf_ok {
            unsafe {
                let _ = MFShutdown();
            }
        }
        if com_ok {
            unsafe {
                CoUninitialize();
            }
        }
    }

    #[cfg(not(windows))]
    {
        let _ = (latest_frame, audio_pos_us, audio_playing);
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                VideoCommand::Open(_) => {
                    if let Ok(mut g) = last_error.lock() {
                        *g = Some("Reprodução de vídeo nativa disponível apenas no Windows.".into());
                    }
                }
                VideoCommand::Close => {}
                VideoCommand::Shutdown => break,
            }
        }
    }
}

#[cfg(windows)]
fn open_reader(
    path: &Path,
    reader_slot: &mut Option<MfVideoReader>,
    pending_frame: &mut Option<VideoFrame>,
    last_shown_pts_us: &mut u64,
    reached_eof: &mut bool,
    latest_frame: &Arc<Mutex<Option<VideoFrame>>>,
    last_error: &Arc<Mutex<Option<String>>>,
) {
    *reader_slot = None;
    *pending_frame = None;
    *last_shown_pts_us = 0;
    *reached_eof = false;

    match MfVideoReader::open(path) {
        Ok(mut r) => {
            if let Ok(mut g) = last_error.lock() {
                *g = None;
            }
            // Immediately show frame 0 so the window opens cleanly (even during TTS preroll).
            if let Ok(Some(first)) = r.read_next_frame_raw(false) {
                *last_shown_pts_us = first.pts_us;
                if let Ok(mut g) = latest_frame.lock() {
                    *g = Some(first);
                }
            }
            *reader_slot = Some(r);
        }
        Err(err) => {
            if let Ok(mut g) = last_error.lock() {
                *g = Some(err);
            }
        }
    }
}

#[cfg(windows)]
struct MfVideoReader {
    reader: windows::Win32::Media::MediaFoundation::IMFSourceReader,
    stream_idx: u32,
    vis_w: u32,
    vis_h: u32,
    buf_h: u32,
    stride: i32,
    dst_w: u32,
    dst_h: u32,
}

#[cfg(windows)]
impl MfVideoReader {
    fn open(path: &Path) -> Result<Self, String> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Media::MediaFoundation::{
            MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video,
            MFVideoFormat_RGB32, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ALL_STREAMS,
            MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        };

        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)
                .map_err(|e| format!("MFCreateAttributes (vídeo) falhou: {e}"))?;
            let attrs = attrs.ok_or_else(|| "IMFAttributes nulo para vídeo.".to_string())?;
            attrs
                .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
                .map_err(|e| format!("Falha ao ativar processamento de vídeo MF: {e}"))?;

            let wide_path: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            let reader = MFCreateSourceReaderFromURL(PCWSTR(wide_path.as_ptr()), Some(&attrs))
                .map_err(|e| format!("Media Foundation não abriu o vídeo '{}': {e}", path.display()))?;

            let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
            reader
                .SetStreamSelection(stream_idx, true)
                .map_err(|e| format!("Nenhuma trilha de vídeo encontrada no arquivo: {e}"))?;

            let partial_type = MFCreateMediaType()
                .map_err(|e| format!("MFCreateMediaType (vídeo) falhou: {e}"))?;
            partial_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("SetGUID Video major type falhou: {e}"))?;
            partial_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| format!("SetGUID RGB32 subtype falhou: {e}"))?;

            reader
                .SetCurrentMediaType(stream_idx, None, &partial_type)
                .map_err(|e| format!("Codec de vídeo não suportado pelo Windows Media Foundation: {e}"))?;

            let mut inst = Self {
                reader,
                stream_idx,
                vis_w: 0,
                vis_h: 0,
                buf_h: 0,
                stride: 0,
                dst_w: 0,
                dst_h: 0,
            };
            inst.refresh_format()?;
            Ok(inst)
        }
    }

    fn refresh_format(&mut self) -> Result<(), String> {
        use windows::Win32::Media::MediaFoundation::{
            MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_GEOMETRIC_APERTURE,
            MF_MT_MINIMUM_DISPLAY_APERTURE,
        };

        unsafe {
            let media_type = self
                .reader
                .GetCurrentMediaType(self.stream_idx)
                .map_err(|e| format!("GetCurrentMediaType (vídeo) falhou: {e}"))?;
            let packed = media_type
                .GetUINT64(&MF_MT_FRAME_SIZE)
                .map_err(|e| format!("MF_MT_FRAME_SIZE ausente: {e}"))?;
            let buf_w = (packed >> 32) as u32;
            let buf_h = (packed & 0xFFFF_FFFF) as u32;
            if buf_w == 0 || buf_h == 0 {
                return Err("Dimensões de vídeo inválidas (0x0).".to_string());
            }

            // Respect H.264 display aperture crop (e.g. 1920x1088 coded -> 1920x1080 visible).
            let mut vis_w = buf_w;
            let mut vis_h = buf_h;
            let mut blob = [0u8; 16];
            let has_aperture = media_type
                .GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut blob, None)
                .is_ok()
                || media_type
                    .GetBlob(&MF_MT_GEOMETRIC_APERTURE, &mut blob, None)
                    .is_ok();
            if has_aperture {
                let cx = i32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
                let cy = i32::from_le_bytes([blob[12], blob[13], blob[14], blob[15]]);
                if cx > 0 && cy > 0 {
                    vis_w = (cx as u32).min(buf_w);
                    vis_h = (cy as u32).min(buf_h);
                }
            }

            let stride = media_type
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .map(|v| v as i32)
                .unwrap_or((buf_w * 4) as i32);

            let (dst_w, dst_h) = compute_target_video_size(vis_w, vis_h);
            self.vis_w = vis_w;
            self.vis_h = vis_h;
            self.buf_h = buf_h;
            self.stride = stride;
            self.dst_w = dst_w;
            self.dst_h = dst_h;
            Ok(())
        }
    }

    fn seek_to_us(&mut self, pos_us: u64) -> Result<(), String> {
        use windows::core::GUID;
        use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

        let pos_100ns = (pos_us.saturating_mul(10)) as i64;
        let prop = PROPVARIANT::from(pos_100ns);
        let guid_null = GUID::zeroed();
        unsafe {
            self.reader
                .SetCurrentPosition(&guid_null, &prop)
                .map_err(|e| format!("Seek de vídeo falhou: {e}"))
        }
    }

    /// Read frames until reaching `target_us` (used right after seek), converting only the landed frame.
    fn read_frame_at_or_after(&mut self, target_us: u64) -> Result<Option<VideoFrame>, String> {
        // Limit skip loop to ~120 frames (~4 s of GOP) so we never stall on huge keyframe intervals.
        for _ in 0..120 {
            let Some((pts_us, sample)) = self.read_raw_sample()? else {
                return Ok(None);
            };
            if pts_us + 40_000 >= target_us {
                return self.decode_sample_to_frame(sample, pts_us).map(Some);
            }
        }
        self.read_next_frame_raw(false)
    }

    /// Read the next frame, skipping BGRA->RGBA conversion for frames already > 80 ms late.
    fn read_next_frame_dropping_late(&mut self, target_us: u64) -> Result<Option<VideoFrame>, String> {
        let mut dropped = 0u32;
        loop {
            let Some((pts_us, sample)) = self.read_raw_sample()? else {
                return Ok(None);
            };
            // Drop up to 6 consecutive late frames without wasting CPU on RGB conversion.
            if pts_us + 80_000 < target_us && dropped < 6 {
                dropped += 1;
                continue;
            }
            return self.decode_sample_to_frame(sample, pts_us).map(Some);
        }
    }

    fn read_next_frame_raw(&mut self, _skip_convert: bool) -> Result<Option<VideoFrame>, String> {
        let Some((pts_us, sample)) = self.read_raw_sample()? else {
            return Ok(None);
        };
        self.decode_sample_to_frame(sample, pts_us).map(Some)
    }

    fn read_raw_sample(
        &mut self,
    ) -> Result<Option<(u64, windows::Win32::Media::MediaFoundation::IMFSample)>, String> {
        use windows::Win32::Media::MediaFoundation::{
            MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
        };

        loop {
            let mut stream_flags: u32 = 0;
            let mut timestamp_100ns: i64 = 0;
            let mut sample = None;

            unsafe {
                self.reader
                    .ReadSample(
                        self.stream_idx,
                        0,
                        None,
                        Some(&mut stream_flags),
                        Some(&mut timestamp_100ns),
                        Some(&mut sample),
                    )
                    .map_err(|e| format!("ReadSample (vídeo) falhou: {e}"))?;
            }

            if (stream_flags & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32)) != 0 {
                self.refresh_format()?;
            }
            if (stream_flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
                return Ok(None);
            }
            if let Some(mf_sample) = sample {
                let pts_us = (timestamp_100ns.max(0) as u64) / 10;
                return Ok(Some((pts_us, mf_sample)));
            }
        }
    }

    fn decode_sample_to_frame(
        &self,
        mf_sample: windows::Win32::Media::MediaFoundation::IMFSample,
        pts_us: u64,
    ) -> Result<VideoFrame, String> {
        unsafe {
            let buffer = mf_sample
                .ConvertToContiguousBuffer()
                .map_err(|e| format!("ConvertToContiguousBuffer (vídeo) falhou: {e}"))?;

            let mut ptr = std::ptr::null_mut();
            let mut current_len: u32 = 0;
            buffer
                .Lock(&mut ptr, None, Some(&mut current_len))
                .map_err(|e| format!("IMFMediaBuffer::Lock (vídeo) falhou: {e}"))?;

            let rgba = if !ptr.is_null() && current_len > 0 {
                let bytes = std::slice::from_raw_parts(ptr, current_len as usize);
                bgra_to_rgba_scaled(
                    bytes,
                    self.vis_w as usize,
                    self.vis_h as usize,
                    self.buf_h as usize,
                    self.stride,
                    self.dst_w as usize,
                    self.dst_h as usize,
                )
            } else {
                vec![0u8; (self.dst_w * self.dst_h * 4) as usize]
            };

            let _ = buffer.Unlock();

            Ok(VideoFrame {
                width: self.dst_w as usize,
                height: self.dst_h as usize,
                rgba,
                pts_us,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_target_video_size_caps_at_720p_preserving_aspect() {
        assert_eq!(compute_target_video_size(1280, 720), (1280, 720));
        assert_eq!(compute_target_video_size(640, 360), (640, 360));
        assert_eq!(compute_target_video_size(1920, 1080), (1280, 720));
        assert_eq!(compute_target_video_size(3840, 2160), (1280, 720));
        // Portrait 1080x1920 -> fits height 720 -> width 405
        assert_eq!(compute_target_video_size(1080, 1920), (405, 720));
    }

    #[cfg(windows)]
    #[test]
    fn test_media_foundation_decodes_1080p_mp4_capped_at_720p_and_benchmark() {
        use std::process::Command;

        if !Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return;
        }

        let path = std::env::temp_dir().join("liveaudio_test_video_1080p.mp4");
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=1920x1080:rate=30:duration=1",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&path)
            .status()
            .expect("failed to run ffmpeg");
        assert!(status.success(), "ffmpeg failed generating 1080p mp4");

        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_MULTITHREADED,
            );
            let _ = windows::Win32::Media::MediaFoundation::MFStartup(
                windows::Win32::Media::MediaFoundation::MF_VERSION,
                windows::Win32::Media::MediaFoundation::MFSTARTUP_NOSOCKET,
            );
        }

        let mut reader = MfVideoReader::open(&path).expect("MfVideoReader should open 1080p mp4");
        let mut frame_count = 0usize;
        let start = std::time::Instant::now();
        let mut last_dims = (0, 0);
        let mut non_zero_pixels = false;

        while let Some(frame) = reader
            .read_next_frame_raw(false)
            .expect("frame decode should succeed")
        {
            last_dims = (frame.width, frame.height);
            if frame
                .rgba
                .chunks_exact(4)
                .step_by(64)
                .any(|px| px[0] > 10 || px[1] > 10 || px[2] > 10)
            {
                non_zero_pixels = true;
            }
            frame_count += 1;
            if frame_count >= 15 {
                break;
            }
        }

        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        let ms_per_frame = elapsed_ms / frame_count.max(1) as f64;
        drop(reader);
        let _ = std::fs::remove_file(&path);

        assert!(frame_count >= 10, "expected >= 10 decoded frames, got {frame_count}");
        assert_eq!(last_dims, (1280, 720), "1080p source must be capped to 1280x720");
        assert!(non_zero_pixels, "expected real RGB image content");

        eprintln!(
            "[VIDEO BENCH] 1080p->720p H.264 decode+bilinear+RGBA: {frame_count} frames in {elapsed_ms:.1} ms ({ms_per_frame:.2} ms/frame | {:.1} MB/frame)",
            (1280 * 720 * 4) as f64 / (1024.0 * 1024.0)
        );
    }
}
