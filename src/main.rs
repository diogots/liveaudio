#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! LiveAudio — Hard-Real-Time Desktop VS Player (L = Click/Guide, R = VS Mono).
//!
//! Milestone M3 Stage Interface + Full M1/M2 Engine:
//! - 50/50 2-column stage grid: Left = Execution/Soundcheck/Mixer, Right = Setlist/Queue.
//! - Interactive click/drag seek scrubber with click-free RT micro-fade.
//! - "ESPERAR / ▶ RETOMAR" button to hold auto-advance while the singer talks, then resume with 1 tap.
//! - Crisp vector icons on all setlist controls + per-song Stop/Segue toggle + Stage Lock.
//! - Windows Single-Instance (Singleton) + Explorer IPC + native WAV/FLAC/MP3/M4A/WMA decoding.
//! - Persistent preferences in `%LOCALAPPDATA%\LiveAudio\config.json`.

mod audio;
mod config;
mod decoder;
mod i18n;
mod ipc;
mod setlist;
mod theme;
mod tts;
mod ui_widgets;
mod video;

use crate::audio::engine::{list_output_devices, set_show_awake_guard, AudioEngine};
use crate::audio::pitch::{
    spawn_pitch_worker, PitchPurpose, PitchRequest, PitchResponse, MAX_PITCH_SEMITONES,
    MIN_PITCH_SEMITONES,
};
use crate::audio::{
    db_to_linear, AudioCommand, DecodedTrack, OutputDeviceInfo, TestToneChannel, TransportState,
    WasapiMode,
};
use crate::config::AppConfig;
use crate::i18n::{strings, AppLanguage};
use crate::ipc::{InstanceRole, IpcEvent, SingleInstanceGuard};
use crate::setlist::{EndBehavior, QueueAction, ShowQueue};
use crate::theme::{AppTheme, StagePalette};
use crate::tts::{clean_title_for_speech, spawn_tts_worker, TtsRequest, TtsResponse};
use crate::ui_widgets::{
    draw_seek_scrubber, draw_vu_meter, generate_app_icon, paint_icon, vector_icon_button,
    vector_text_button, IconKind,
};
use crate::video::VideoPlayer;
use eframe::egui::{self, Color32, RichText, Vec2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_DECODED_CACHE: usize = 4;
const MAX_PITCHED_CACHE: usize = 4;
const MAX_TTS_CACHE: usize = 64;
const TTS_PLAY_WAIT_FAILSAFE_MS: u64 = 750;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecodePurpose {
    PlayNow,
    ArmOnly,
    PreloadOnly,
}

struct DecodeRequest {
    entry_id: u64,
    path: PathBuf,
    target_sample_rate: u32,
    purpose: DecodePurpose,
}

struct DecodeResponse {
    entry_id: u64,
    path: PathBuf,
    purpose: DecodePurpose,
    result: Result<Arc<DecodedTrack>, String>,
}

struct PendingTtsPlay {
    entry_id: u64,
    tts_key: String,
    language: AppLanguage,
    track: Arc<DecodedTrack>,
    trim_r_linear: f32,
    requested_at: Instant,
}

struct PendingSegueGap {
    entry_id: u64,
    fire_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SetlistScrollRequest {
    /// Pin row to the TOP of the setlist viewport (e.g. when active song advances).
    PinTop(usize),
    /// Scroll minimally so the keyboard-highlighted row stays comfortably visible.
    Reveal(usize),
    /// Scroll to the bottom of the playlist to show the last song (End shortcut).
    PinBottom(usize),
}

struct LiveAudioApp {
    _single_instance_guard: SingleInstanceGuard,
    ipc_rx: Receiver<IpcEvent>,

    devices: Vec<OutputDeviceInfo>,
    selected_device_id: Option<String>,
    selected_mode: WasapiMode,
    engine: Option<AudioEngine>,
    engine_status_msg: String,
    show_soundcheck_panel: bool,
    show_settings_dialog: bool,
    theme: AppTheme,
    language: AppLanguage,
    stage_locked: bool,
    trim_trailing_silence: bool,
    tts_preroll_enabled: bool,
    inter_song_gap_sec: f32,
    show_video_window: bool,
    video_window_pos: Option<[f32; 2]>,
    video_window_size: Option<[f32; 2]>,
    video_window_fullscreen: bool,
    video_player: VideoPlayer,
    video_texture: Option<egui::TextureHandle>,
    video_window_open: bool,
    video_dismissed_entry_id: Option<u64>,
    video_segue_keep_alive_until: Option<Instant>,

    queue: ShowQueue,
    setlist_search: String,
    focus_search_requested: bool,
    selected_list_index: Option<usize>,
    scroll_request: Option<SetlistScrollRequest>,
    last_tracked_current_id: Option<u64>,
    last_setlist_path: Option<PathBuf>,
    decoded_cache: HashMap<PathBuf, Arc<DecodedTrack>>,
    cache_order: VecDeque<PathBuf>,
    pitched_cache: HashMap<(PathBuf, i8), Arc<DecodedTrack>>,
    pitched_cache_order: VecDeque<(PathBuf, i8)>,
    decoding_entry_ids: Vec<u64>,
    pitching_entry_ids: HashMap<u64, i8>,
    last_finished_seq: u64,
    scrub_preview: Option<f32>,

    decode_tx: Sender<DecodeRequest>,
    decode_rx: Receiver<DecodeResponse>,
    pitch_tx: Sender<PitchRequest>,
    pitch_rx: Receiver<PitchResponse>,
    tts_tx: Sender<TtsRequest>,
    tts_rx: Receiver<TtsResponse>,
    tts_cache: HashMap<(String, u32, AppLanguage), Arc<Vec<f32>>>,
    tts_cache_order: VecDeque<(String, u32, AppLanguage)>,
    tts_in_flight: HashSet<(String, u32, AppLanguage)>,
    pending_tts_play: Option<PendingTtsPlay>,
    pending_segue_gap: Option<PendingSegueGap>,
    last_error: Option<String>,

    gain_l_db: f32,
    gain_r_db: f32,
    mute_l: bool,
    mute_r: bool,
    test_tone: TestToneChannel,
    last_trigger_at: Instant,
}

impl LiveAudioApp {
    fn new(
        guard: SingleInstanceGuard,
        ipc_rx: Receiver<IpcEvent>,
        initial_cli_files: Vec<PathBuf>,
    ) -> Self {
        set_show_awake_guard(true);

        let saved_cfg = AppConfig::load();
        let devices = list_output_devices().unwrap_or_default();

        // Restore previously saved device if still connected; otherwise use system default.
        let selected_device_id = saved_cfg
            .selected_device_id
            .filter(|id| devices.iter().any(|d| &d.id == id))
            .or_else(|| {
                devices
                    .iter()
                    .find(|d| d.is_default)
                    .or_else(|| devices.first())
                    .map(|d| d.id.clone())
            });

        let (decode_tx, worker_rx) = mpsc::channel::<DecodeRequest>();
        let (worker_tx, decode_rx) = mpsc::channel::<DecodeResponse>();
        let (pitch_tx, pitch_rx) = spawn_pitch_worker();
        let (tts_tx, tts_rx) = spawn_tts_worker();

        thread::Builder::new()
            .name("liveaudio-decoder-worker".to_string())
            .spawn(move || {
                while let Ok(req) = worker_rx.recv() {
                    let result = decoder::decode_audio_file(&req.path, req.target_sample_rate)
                        .map(Arc::new);
                    let resp = DecodeResponse {
                        entry_id: req.entry_id,
                        path: req.path,
                        purpose: req.purpose,
                        result,
                    };
                    if worker_tx.send(resp).is_err() {
                        break;
                    }
                }
            })
            .expect("Failed to spawn decoder worker thread");

        let mut queue = ShowQueue::default();
        queue.default_end_behavior = saved_cfg.default_end_behavior;

        let mut app = Self {
            _single_instance_guard: guard,
            ipc_rx,
            devices,
            selected_device_id,
            selected_mode: saved_cfg.wasapi_mode,
            engine: None,
            engine_status_msg: String::new(),
            show_soundcheck_panel: saved_cfg.show_soundcheck_panel,
            show_settings_dialog: false,
            theme: saved_cfg.theme,
            language: saved_cfg.language,
            stage_locked: false,
            trim_trailing_silence: saved_cfg.trim_trailing_silence,
            tts_preroll_enabled: saved_cfg.tts_preroll_enabled,
            inter_song_gap_sec: saved_cfg.inter_song_gap_sec.clamp(0.0, 30.0),
            show_video_window: saved_cfg.show_video_window,
            video_window_pos: saved_cfg.video_window_pos,
            video_window_size: saved_cfg.video_window_size,
            video_window_fullscreen: saved_cfg.video_window_fullscreen,
            video_player: VideoPlayer::new(),
            video_texture: None,
            video_window_open: false,
            video_dismissed_entry_id: None,
            video_segue_keep_alive_until: None,
            queue,
            setlist_search: String::new(),
            focus_search_requested: false,
            selected_list_index: None,
            scroll_request: None,
            last_tracked_current_id: None,
            last_setlist_path: saved_cfg.last_setlist_path,
            decoded_cache: HashMap::new(),
            cache_order: VecDeque::new(),
            pitched_cache: HashMap::new(),
            pitched_cache_order: VecDeque::new(),
            decoding_entry_ids: Vec::new(),
            pitching_entry_ids: HashMap::new(),
            last_finished_seq: 0,
            scrub_preview: None,
            decode_tx,
            decode_rx,
            pitch_tx,
            pitch_rx,
            tts_tx,
            tts_rx,
            tts_cache: HashMap::new(),
            tts_cache_order: VecDeque::new(),
            tts_in_flight: HashSet::new(),
            pending_tts_play: None,
            pending_segue_gap: None,
            last_error: None,
            gain_l_db: saved_cfg.gain_l_db,
            gain_r_db: saved_cfg.gain_r_db,
            mute_l: false,
            mute_r: false,
            test_tone: TestToneChannel::Off,
            last_trigger_at: Instant::now() - Duration::from_secs(1),
        };

        app.restart_engine();

        // Silently warm up WinRT TTS off the UI thread if enabled so the 1st song hits ~45 ms instead of ~800 ms cold-start.
        if app.tts_preroll_enabled {
            let _ = app.tts_tx.send(TtsRequest {
                cache_key: String::new(),
                speech_text: String::new(),
                target_sample_rate: app.current_sample_rate(),
                language: app.language,
            });
        }

        // If launched with files from Explorer ("Open with"), handle them immediately;
        // otherwise, restore the last saved setlist in STOPPED state if present.
        if !initial_cli_files.is_empty() {
            app.handle_incoming_files(initial_cli_files);
        } else if let Some(ref setlist_path) = app.last_setlist_path.clone() {
            if setlist_path.is_file() {
                if let Ok(action) = app.queue.load_from_file(setlist_path) {
                    app.execute_queue_action(action);
                }
            }
        }

        app
    }

    fn persist_config(&self) {
        AppConfig {
            selected_device_id: self.selected_device_id.clone(),
            wasapi_mode: self.selected_mode,
            gain_l_db: self.gain_l_db,
            gain_r_db: self.gain_r_db,
            default_end_behavior: self.queue.default_end_behavior,
            show_soundcheck_panel: self.show_soundcheck_panel,
            last_setlist_path: self.last_setlist_path.clone(),
            trim_trailing_silence: self.trim_trailing_silence,
            tts_preroll_enabled: self.tts_preroll_enabled,
            inter_song_gap_sec: self.inter_song_gap_sec.clamp(0.0, 30.0),
            show_video_window: self.show_video_window,
            video_window_pos: self.video_window_pos,
            video_window_size: self.video_window_size,
            video_window_fullscreen: self.video_window_fullscreen,
            theme: self.theme,
            language: self.language,
        }
        .save();
    }

    fn current_sample_rate(&self) -> u32 {
        self.engine
            .as_ref()
            .map(|e| e.stream_info.sample_rate)
            .unwrap_or(48_000)
    }

    fn is_actively_playing(&self) -> bool {
        self.engine
            .as_ref()
            .map(|e| e.telemetry().transport_state != TransportState::Stopped)
            .unwrap_or(false)
    }

    fn restart_engine(&mut self) {
        let prev_sr = self.current_sample_rate();
        self.engine = None;
        self.test_tone = TestToneChannel::Off;

        match AudioEngine::start(self.selected_device_id.clone(), self.selected_mode, 48_000) {
            Ok(mut eng) => {
                eng.send(AudioCommand::SetGainL(db_to_linear(self.gain_l_db)));
                eng.send(AudioCommand::SetGainR(db_to_linear(self.gain_r_db)));
                eng.send(AudioCommand::SetMuteL(self.mute_l));
                eng.send(AudioCommand::SetMuteR(self.mute_r));
                eng.send(AudioCommand::SetTrimTrailingSilence(
                    self.trim_trailing_silence,
                ));
                self.last_finished_seq = eng.telemetry().track_finished_seq;

                let info = &eng.stream_info;
                let new_sr = info.sample_rate;
                self.engine_status_msg = format!(
                    "{} | {} | {} ({} frames)",
                    info.device_name,
                    info.mode.label(),
                    info.format_desc,
                    info.buffer_frames
                );
                self.last_error = info.fallback_notice.clone();
                self.engine = Some(eng);

                if new_sr != prev_sr {
                    self.decoded_cache.clear();
                    self.cache_order.clear();
                    self.pitched_cache.clear();
                    self.pitched_cache_order.clear();
                    self.pitching_entry_ids.clear();
                    self.tts_cache.clear();
                    self.tts_cache_order.clear();
                    self.tts_in_flight.clear();
                    self.pending_tts_play = None;
                }
                self.pending_segue_gap = None;

                if let Some(cur_idx) = self.queue.current_index {
                    self.execute_queue_action(QueueAction::LoadArmed(cur_idx));
                }
            }
            Err(err) => {
                self.engine_status_msg = strings(self.language).engine_inactive.to_string();
                self.last_error = Some(err);
            }
        }
    }

    fn handle_incoming_files(&mut self, paths: Vec<PathBuf>) {
        let mut setlist_paths = Vec::new();
        let mut audio_paths = Vec::new();

        for p in paths {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "json" {
                setlist_paths.push(p);
            } else {
                audio_paths.push(p);
            }
        }

        if let Some(setlist_path) = setlist_paths.first() {
            if !self.is_actively_playing() {
                match self.queue.load_from_file(setlist_path) {
                    Ok(action) => {
                        self.last_setlist_path = Some(setlist_path.clone());
                        self.persist_config();
                        self.last_error = None;
                        self.execute_queue_action(action);
                    }
                    Err(e) => self.last_error = Some(e),
                }
            } else {
                self.last_error = Some(
                    strings(self.language)
                        .err_stop_before_replace_setlist
                        .to_string(),
                );
            }
        }

        if !audio_paths.is_empty() {
            let playing = self.is_actively_playing();
            let action = self.queue.add_files(audio_paths, playing);
            self.execute_queue_action(action);
        }
    }

    fn execute_queue_action(&mut self, action: QueueAction) {
        match action {
            QueueAction::None => {}
            QueueAction::LoadAndPlay(idx) => {
                self.pending_segue_gap = None;
                self.scrub_preview = None;
                self.dispatch_entry_load(idx, DecodePurpose::PlayNow);
                self.preload_upcoming_after(idx);
            }
            QueueAction::LoadArmed(idx) => {
                self.pending_segue_gap = None;
                self.scrub_preview = None;
                self.dispatch_entry_load(idx, DecodePurpose::ArmOnly);
                self.preload_upcoming_after(idx);
            }
            QueueAction::PreloadNext(idx) => {
                self.dispatch_entry_load(idx, DecodePurpose::PreloadOnly);
            }
        }
    }

    fn poll_segue_gap(&mut self, is_playing: bool) {
        let Some(gap) = self.pending_segue_gap.as_ref() else {
            return;
        };
        if is_playing {
            self.pending_segue_gap = None;
            return;
        }
        if self.queue.hold_auto_advance {
            // Operator activated ESPERAR during the inter-song gap: hold on armed next track.
            self.pending_segue_gap = None;
            self.queue.waiting_for_resume = true;
            return;
        }
        let still_current_idx = self
            .queue
            .current_index
            .filter(|&i| self.queue.entries.get(i).is_some_and(|e| e.id == gap.entry_id));
        let Some(cur_idx) = still_current_idx else {
            self.pending_segue_gap = None;
            return;
        };
        if Instant::now() >= gap.fire_at {
            self.pending_segue_gap = None;
            self.execute_queue_action(QueueAction::LoadAndPlay(cur_idx));
        }
    }

    fn preload_upcoming_after(&mut self, idx: usize) {
        let next_idx = idx + 1;
        if next_idx < self.queue.entries.len() {
            self.dispatch_entry_load(next_idx, DecodePurpose::PreloadOnly);
        }
    }

    fn request_tts_for_title(&mut self, title: &str) -> Option<String> {
        if !self.tts_preroll_enabled {
            return None;
        }
        let speech = clean_title_for_speech(title);
        if speech.is_empty() {
            return None;
        }
        let sr = self.current_sample_rate();
        let lang = self.language;
        let key = (speech.clone(), sr, lang);
        if !self.tts_cache.contains_key(&key) && !self.tts_in_flight.contains(&key) {
            self.tts_in_flight.insert(key);
            let _ = self.tts_tx.send(TtsRequest {
                cache_key: speech.clone(),
                speech_text: speech.clone(),
                target_sample_rate: sr,
                language: lang,
            });
        }
        Some(speech)
    }

    fn cached_preroll_for_title(&self, title: &str) -> Option<Arc<Vec<f32>>> {
        if !self.tts_preroll_enabled {
            return None;
        }
        let speech = clean_title_for_speech(title);
        if speech.is_empty() {
            return None;
        }
        self.tts_cache
            .get(&(speech, self.current_sample_rate(), self.language))
            .cloned()
    }

    fn store_tts_in_cache(&mut self, key: (String, u32, AppLanguage), buf: Arc<Vec<f32>>) {
        if !self.tts_cache.contains_key(&key) {
            self.tts_cache_order.push_back(key.clone());
        }
        self.tts_cache.insert(key, buf);
        while self.tts_cache.len() > MAX_TTS_CACHE {
            if let Some(oldest) = self.tts_cache_order.pop_front() {
                self.tts_cache.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn fire_load_and_play_or_wait_tts(
        &mut self,
        entry_id: u64,
        title: &str,
        track: Arc<DecodedTrack>,
        trim_r_linear: f32,
    ) {
        self.pending_tts_play = None;
        self.test_tone = TestToneChannel::Off;

        if !self.tts_preroll_enabled {
            if let Some(eng) = &mut self.engine {
                eng.send(AudioCommand::LoadAndPlay {
                    track,
                    trim_r_linear,
                    preroll_l: None,
                });
            }
            return;
        }

        if let Some(pre) = self.cached_preroll_for_title(title) {
            if let Some(eng) = &mut self.engine {
                eng.send(AudioCommand::LoadAndPlay {
                    track,
                    trim_r_linear,
                    preroll_l: Some(pre),
                });
            }
            return;
        }

        if let Some(tts_key) = self.request_tts_for_title(title) {
            self.pending_tts_play = Some(PendingTtsPlay {
                entry_id,
                tts_key,
                language: self.language,
                track,
                trim_r_linear,
                requested_at: Instant::now(),
            });
        } else if let Some(eng) = &mut self.engine {
            eng.send(AudioCommand::LoadAndPlay {
                track,
                trim_r_linear,
                preroll_l: None,
            });
        }
    }

    fn preload_tts_for_active_and_next(&mut self) {
        if !self.tts_preroll_enabled {
            return;
        }
        if let Some(cur_title) = self.queue.current_entry().map(|e| e.title.clone()) {
            let _ = self.request_tts_for_title(&cur_title);
        }
        if let Some(next_title) = self.queue.next_entry().map(|e| e.title.clone()) {
            let _ = self.request_tts_for_title(&next_title);
        }
    }

    fn poll_tts(&mut self) {
        let cur_sr = self.current_sample_rate();
        while let Ok(resp) = self.tts_rx.try_recv() {
            let key = (resp.cache_key.clone(), resp.target_sample_rate, resp.language);
            self.tts_in_flight.remove(&key);

            match resp.result {
                Ok(buf) => {
                    self.store_tts_in_cache(key, Arc::clone(&buf));

                    let should_fire = self.pending_tts_play.as_ref().is_some_and(|p| {
                        p.tts_key == resp.cache_key
                            && p.language == resp.language
                            && resp.target_sample_rate == cur_sr
                    });
                    if should_fire {
                        if let Some(pending) = self.pending_tts_play.take() {
                            let still_current = self
                                .queue
                                .current_entry()
                                .is_some_and(|e| e.id == pending.entry_id);
                            if still_current {
                                if let Some(eng) = &mut self.engine {
                                    eng.send(AudioCommand::LoadAndPlay {
                                        track: pending.track,
                                        trim_r_linear: pending.trim_r_linear,
                                        preroll_l: Some(buf),
                                    });
                                }
                            }
                        }
                    }
                }
                Err(_) => {
                    // Fail-safe: if TTS fails (e.g. stripped OS without voices), play immediately without preroll.
                    let should_fallback = self
                        .pending_tts_play
                        .as_ref()
                        .is_some_and(|p| p.tts_key == resp.cache_key && p.language == resp.language);
                    if should_fallback {
                        if let Some(pending) = self.pending_tts_play.take() {
                            let still_current = self
                                .queue
                                .current_entry()
                                .is_some_and(|e| e.id == pending.entry_id);
                            if still_current {
                                if let Some(eng) = &mut self.engine {
                                    eng.send(AudioCommand::LoadAndPlay {
                                        track: pending.track,
                                        trim_r_linear: pending.trim_r_linear,
                                        preroll_l: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Non-blocking fail-safe timeout: never delay a stage start longer than TTS_PLAY_WAIT_FAILSAFE_MS.
        if self
            .pending_tts_play
            .as_ref()
            .is_some_and(|p| p.requested_at.elapsed() >= Duration::from_millis(TTS_PLAY_WAIT_FAILSAFE_MS))
        {
            if let Some(pending) = self.pending_tts_play.take() {
                let still_current = self
                    .queue
                    .current_entry()
                    .is_some_and(|e| e.id == pending.entry_id);
                if still_current {
                    let preroll_l = self
                        .tts_cache
                        .get(&(pending.tts_key, cur_sr, pending.language))
                        .cloned();
                    if let Some(eng) = &mut self.engine {
                        eng.send(AudioCommand::LoadAndPlay {
                            track: pending.track,
                            trim_r_linear: pending.trim_r_linear,
                            preroll_l,
                        });
                    }
                }
            }
        }
    }

    fn decode_purpose_to_pitch(p: DecodePurpose) -> PitchPurpose {
        match p {
            DecodePurpose::PlayNow => PitchPurpose::PlayNow,
            DecodePurpose::ArmOnly => PitchPurpose::ArmOnly,
            DecodePurpose::PreloadOnly => PitchPurpose::PreloadOnly,
        }
    }

    fn deliver_ready_track(
        &mut self,
        entry_id: u64,
        title: &str,
        track: Arc<DecodedTrack>,
        trim_r_linear: f32,
        purpose: DecodePurpose,
    ) {
        match purpose {
            DecodePurpose::PlayNow => {
                self.fire_load_and_play_or_wait_tts(entry_id, title, track, trim_r_linear);
            }
            DecodePurpose::ArmOnly => {
                let preroll_l = self.cached_preroll_for_title(title);
                if let Some(eng) = &mut self.engine {
                    eng.send(AudioCommand::LoadActiveTrack {
                        track,
                        trim_r_linear,
                        preroll_l,
                    });
                }
            }
            DecodePurpose::PreloadOnly => {}
        }
    }

    fn request_pitch_shift(
        &mut self,
        entry_id: u64,
        path: PathBuf,
        source: Arc<DecodedTrack>,
        semitones: i8,
        purpose: DecodePurpose,
    ) {
        let clamped = semitones.clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
        self.pitching_entry_ids.insert(entry_id, clamped);
        let _ = self.pitch_tx.send(PitchRequest {
            entry_id,
            path,
            source,
            semitones: clamped,
            purpose: Self::decode_purpose_to_pitch(purpose),
        });
    }

    fn store_pitched_in_cache(&mut self, key: (PathBuf, i8), track: Arc<DecodedTrack>) {
        if !self.pitched_cache.contains_key(&key) {
            self.pitched_cache_order.push_back(key.clone());
        }
        self.pitched_cache.insert(key, track);

        let keep_cur = self
            .queue
            .current_entry()
            .map(|e| (e.path.clone(), e.pitch_semitones));
        let keep_next = self
            .queue
            .next_entry()
            .map(|e| (e.path.clone(), e.pitch_semitones));

        while self.pitched_cache.len() > MAX_PITCHED_CACHE {
            if let Some(oldest) = self.pitched_cache_order.pop_front() {
                if keep_cur.as_ref() == Some(&oldest) || keep_next.as_ref() == Some(&oldest) {
                    self.pitched_cache_order.push_back(oldest);
                    break;
                }
                self.pitched_cache.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn dispatch_entry_load(&mut self, idx: usize, purpose: DecodePurpose) {
        let Some(entry) = self.queue.entries.get(idx) else {
            return;
        };
        let entry_id = entry.id;
        let path = entry.path.clone();
        let title = entry.title.clone();
        let trim_r_linear = db_to_linear(entry.trim_r_db);
        let pitch_st = entry
            .pitch_semitones
            .clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);

        // Kick off TTS synthesis in parallel with audio decode/cache lookup so preroll is instant.
        let _ = self.request_tts_for_title(&title);

        if purpose != DecodePurpose::PreloadOnly {
            self.pending_tts_play = None;
        }

        // Fast path 1: pitched variant already ready in RAM cache (< 1 ms instant trigger!).
        if pitch_st != 0 {
            if let Some(pitched) = self.pitched_cache.get(&(path.clone(), pitch_st)).cloned() {
                self.pitching_entry_ids.remove(&entry_id);
                if let Some(e) = self.queue.entries.get_mut(idx) {
                    e.metadata = Some(pitched.metadata.clone());
                    e.missing_on_disk = false;
                }
                self.deliver_ready_track(entry_id, &title, pitched, trim_r_linear, purpose);
                return;
            }
        }

        // Fast path 2: base 0 st track already in RAM cache!
        if let Some(base) = self.decoded_cache.get(&path).cloned() {
            if let Some(e) = self.queue.entries.get_mut(idx) {
                e.metadata = Some(base.metadata.clone());
                e.missing_on_disk = false;
            }
            if pitch_st == 0 {
                self.pitching_entry_ids.remove(&entry_id);
                self.deliver_ready_track(entry_id, &title, base, trim_r_linear, purpose);
            } else {
                // Zero disk I/O: pitch shift directly from base RAM buffer in background worker.
                self.request_pitch_shift(entry_id, path, base, pitch_st, purpose);
            }
            return;
        }

        if !self.decoding_entry_ids.contains(&entry_id) {
            self.decoding_entry_ids.push(entry_id);
        }
        let target_sr = self.current_sample_rate();
        let _ = self.decode_tx.send(DecodeRequest {
            entry_id,
            path,
            target_sample_rate: target_sr,
            purpose,
        });
    }

    fn poll_pitch(&mut self) {
        while let Ok(resp) = self.pitch_rx.try_recv() {
            if self.pitching_entry_ids.get(&resp.entry_id) == Some(&resp.semitones) {
                self.pitching_entry_ids.remove(&resp.entry_id);
            }

            match resp.result {
                Ok(track) => {
                    self.last_error = None;
                    self.store_pitched_in_cache(
                        (resp.path.clone(), resp.semitones),
                        Arc::clone(&track),
                    );

                    let mut matched_trim_db = 0.0f32;
                    let mut matched_title = track.metadata.title.clone();
                    let mut matched_entry_id = resp.entry_id;
                    let mut is_still_current_same_pitch = false;

                    for (i, entry) in self.queue.entries.iter_mut().enumerate() {
                        if (entry.id == resp.entry_id || entry.path == resp.path)
                            && entry.pitch_semitones == resp.semitones
                        {
                            entry.metadata = Some(track.metadata.clone());
                            entry.missing_on_disk = false;
                            if self.queue.current_index == Some(i) {
                                is_still_current_same_pitch = true;
                                matched_trim_db = entry.trim_r_db;
                                matched_title = entry.title.clone();
                                matched_entry_id = entry.id;
                            }
                        }
                    }

                    if is_still_current_same_pitch {
                        let trim_r_linear = db_to_linear(matched_trim_db);
                        match resp.purpose {
                            PitchPurpose::PlayNow => {
                                self.fire_load_and_play_or_wait_tts(
                                    matched_entry_id,
                                    &matched_title,
                                    track,
                                    trim_r_linear,
                                );
                            }
                            PitchPurpose::ArmOnly => {
                                if !self.is_actively_playing() {
                                    let preroll_l = self.cached_preroll_for_title(&matched_title);
                                    if let Some(eng) = &mut self.engine {
                                        eng.send(AudioCommand::LoadActiveTrack {
                                            track,
                                            trim_r_linear,
                                            preroll_l,
                                        });
                                    }
                                }
                            }
                            PitchPurpose::PreloadOnly => {}
                        }
                    }
                }
                Err(err) => {
                    self.last_error = Some(err);
                }
            }
        }
    }

    fn store_in_cache(&mut self, path: PathBuf, track: Arc<DecodedTrack>) {
        if !self.decoded_cache.contains_key(&path) {
            self.cache_order.push_back(path.clone());
        }
        self.decoded_cache.insert(path, track);

        let keep_cur = self.queue.current_entry().map(|e| e.path.clone());
        let keep_next = self.queue.next_entry().map(|e| e.path.clone());

        while self.decoded_cache.len() > MAX_DECODED_CACHE {
            if let Some(oldest) = self.cache_order.pop_front() {
                if keep_cur.as_ref() == Some(&oldest) || keep_next.as_ref() == Some(&oldest) {
                    self.cache_order.push_back(oldest);
                    break;
                }
                self.decoded_cache.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn poll_ipc(&mut self, ctx: &egui::Context) {
        while let Ok(evt) = self.ipc_rx.try_recv() {
            match evt {
                IpcEvent::Focus => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                IpcEvent::OpenFiles(files) => {
                    self.handle_incoming_files(files);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            }
        }
    }

    fn poll_decoder(&mut self) {
        while let Ok(resp) = self.decode_rx.try_recv() {
            self.decoding_entry_ids.retain(|&id| id != resp.entry_id);

            match resp.result {
                Ok(track) => {
                    self.last_error = None;
                    let meta = track.metadata.clone();
                    let mut matched_trim_db = 0.0f32;
                    let mut matched_title = meta.title.clone();
                    let mut matched_entry_id = resp.entry_id;
                    let mut matched_pitch_st = 0i8;
                    let mut is_still_current = false;
                    let mut preload_pitch_targets: Vec<(u64, i8)> = Vec::new();

                    for (i, entry) in self.queue.entries.iter_mut().enumerate() {
                        if entry.id == resp.entry_id || entry.path == resp.path {
                            entry.metadata = Some(meta.clone());
                            entry.missing_on_disk = false;
                            if self.queue.current_index == Some(i) {
                                is_still_current = true;
                                matched_trim_db = entry.trim_r_db;
                                matched_title = entry.title.clone();
                                matched_entry_id = entry.id;
                                matched_pitch_st = entry
                                    .pitch_semitones
                                    .clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
                            } else if entry.id == resp.entry_id && entry.pitch_semitones != 0 {
                                preload_pitch_targets.push((
                                    entry.id,
                                    entry
                                        .pitch_semitones
                                        .clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES),
                                ));
                            }
                        }
                    }

                    self.store_in_cache(resp.path.clone(), Arc::clone(&track));

                    if is_still_current {
                        let trim_r_linear = db_to_linear(matched_trim_db);
                        if matched_pitch_st == 0 {
                            self.deliver_ready_track(
                                matched_entry_id,
                                &matched_title,
                                track,
                                trim_r_linear,
                                resp.purpose,
                            );
                        } else if let Some(pitched) = self
                            .pitched_cache
                            .get(&(resp.path.clone(), matched_pitch_st))
                            .cloned()
                        {
                            self.deliver_ready_track(
                                matched_entry_id,
                                &matched_title,
                                pitched,
                                trim_r_linear,
                                resp.purpose,
                            );
                        } else {
                            self.request_pitch_shift(
                                matched_entry_id,
                                resp.path.clone(),
                                track,
                                matched_pitch_st,
                                resp.purpose,
                            );
                        }
                    } else {
                        // Preload path: if the upcoming track has a non-zero pitch saved,
                        // kick off background pitch shifting now so trigger is < 1 ms!
                        for (eid, st) in preload_pitch_targets {
                            if !self.pitched_cache.contains_key(&(resp.path.clone(), st)) {
                                self.request_pitch_shift(
                                    eid,
                                    resp.path.clone(),
                                    Arc::clone(&track),
                                    st,
                                    DecodePurpose::PreloadOnly,
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    for entry in &mut self.queue.entries {
                        if entry.id == resp.entry_id {
                            entry.missing_on_disk = !entry.path.is_file();
                        }
                    }
                    self.last_error = Some(err);
                }
            }
        }
    }

    fn debounce_ok(&mut self) -> bool {
        if self.last_trigger_at.elapsed() >= Duration::from_millis(300) {
            self.last_trigger_at = Instant::now();
            true
        } else {
            false
        }
    }

    fn trigger_play_or_stop(&mut self, state: TransportState) {
        if !self.debounce_ok() {
            return;
        }
        if state == TransportState::Stopped {
            self.pending_segue_gap = None;
            self.queue.waiting_for_resume = false;
            let cur_pitching = self
                .queue
                .current_entry()
                .is_some_and(|e| self.pitching_entry_ids.contains_key(&e.id));
            if !cur_pitching {
                if let Some(eng) = &mut self.engine {
                    // If user already scrubbed to a specific position on the armed track, play from there!
                    let snap = eng.telemetry();
                    if snap.total_frames > 0
                        && snap.position_frames > 0
                        && snap.position_frames < snap.total_frames
                    {
                        self.test_tone = TestToneChannel::Off;
                        eng.send(AudioCommand::Play);
                        return;
                    }
                }
            }
            if let Some(cur_idx) = self.queue.current_index {
                self.execute_queue_action(QueueAction::LoadAndPlay(cur_idx));
            }
        } else if let Some(eng) = &mut self.engine {
            self.video_segue_keep_alive_until = None;
            self.pending_tts_play = None;
            eng.send(AudioCommand::Stop);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, state: TransportState) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let is_playing = state != TransportState::Stopped;

        // While the Settings dialog is open, only allow emergency Panic Stop (F12 always,
        // Esc when playing) or closing the dialog with Esc when stopped.
        if self.show_settings_dialog {
            let (esc, f12) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::F12),
                )
            });
            if f12 || (esc && is_playing) {
                self.video_segue_keep_alive_until = None;
                self.pending_segue_gap = None;
                self.pending_tts_play = None;
                self.test_tone = TestToneChannel::Off;
                if let Some(eng) = &mut self.engine {
                    eng.send(AudioCommand::PanicStop);
                }
            } else if esc {
                self.show_settings_dialog = false;
            }
            return;
        }

        let mut play_stop = false;
        let mut panic = false;
        let mut toggle_hold = false;
        let mut next = false;
        let mut prev = false;
        let mut nav_delta: isize = 0;
        let mut nav_end = false;
        let mut nav_home = false;
        let mut nav_enter = false;
        let mut toggle_mute_l = false;
        let mut toggle_mute_r = false;

        ctx.input(|i| {
            if i.modifiers.ctrl && i.key_pressed(egui::Key::F) {
                self.focus_search_requested = true;
            } else if i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::F12) {
                panic = true;
            } else if i.key_pressed(egui::Key::Space) {
                play_stop = true;
            } else if i.key_pressed(egui::Key::H) || i.key_pressed(egui::Key::P) {
                toggle_hold = true;
            } else if i.key_pressed(egui::Key::ArrowRight) {
                next = true;
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                prev = true;
            } else if i.key_pressed(egui::Key::ArrowDown) {
                nav_delta = 1;
            } else if i.key_pressed(egui::Key::ArrowUp) {
                nav_delta = -1;
            } else if i.key_pressed(egui::Key::PageDown) {
                nav_delta = 5;
            } else if i.key_pressed(egui::Key::PageUp) {
                nav_delta = -5;
            } else if i.key_pressed(egui::Key::End) {
                nav_end = true;
            } else if i.key_pressed(egui::Key::Home) {
                nav_home = true;
            } else if i.key_pressed(egui::Key::Enter) {
                nav_enter = true;
            } else if i.key_pressed(egui::Key::M) {
                if i.modifiers.shift {
                    toggle_mute_r = true;
                } else {
                    toggle_mute_l = true;
                }
            }
        });

        if panic {
            self.video_segue_keep_alive_until = None;
            self.pending_segue_gap = None;
            self.pending_tts_play = None;
            self.test_tone = TestToneChannel::Off;
            if let Some(eng) = &mut self.engine {
                eng.send(AudioCommand::PanicStop);
            }
        } else if toggle_hold && self.debounce_ok() {
            let action = self.queue.toggle_hold_or_resume(is_playing);
            self.execute_queue_action(action);
        } else if play_stop {
            self.trigger_play_or_stop(state);
        } else if next && self.debounce_ok() {
            self.selected_list_index = None;
            let action = self.queue.step_next(is_playing);
            self.execute_queue_action(action);
        } else if prev && self.debounce_ok() {
            self.selected_list_index = None;
            let action = self.queue.step_prev(is_playing);
            self.execute_queue_action(action);
        } else if nav_delta != 0 {
            if let Some(target) =
                self.queue
                    .step_visible(self.selected_list_index, &self.setlist_search, nav_delta)
            {
                self.selected_list_index = Some(target);
                self.scroll_request = Some(SetlistScrollRequest::Reveal(target));
            }
        } else if nav_end {
            if let Some(last_idx) = self.queue.last_visible_index(&self.setlist_search) {
                self.selected_list_index = Some(last_idx);
                self.scroll_request = Some(SetlistScrollRequest::PinBottom(last_idx));
            }
        } else if nav_home {
            // Snap back to the active song at the top; pressing Home again jumps to the 1st song.
            let target = match self.queue.current_index {
                Some(cur) if self.selected_list_index != Some(cur) && self.setlist_search.trim().is_empty() => {
                    Some(cur)
                }
                _ => self.queue.first_visible_index(&self.setlist_search),
            };
            if let Some(idx) = target {
                self.selected_list_index = Some(idx);
                self.scroll_request = Some(SetlistScrollRequest::PinTop(idx));
            }
        } else if nav_enter && self.debounce_ok() {
            if let Some(sel_idx) = self.selected_list_index {
                let action = self.queue.select_or_queue_existing(sel_idx, is_playing);
                self.execute_queue_action(action);
                if is_playing {
                    // After queueing as PRÓXIMA while playing, re-pin current song to top.
                    if let Some(cur) = self.queue.current_index {
                        self.scroll_request = Some(SetlistScrollRequest::PinTop(cur));
                    }
                }
                self.selected_list_index = None;
            }
        } else if toggle_mute_l {
            self.mute_l = !self.mute_l;
            if let Some(eng) = &mut self.engine {
                eng.send(AudioCommand::SetMuteL(self.mute_l));
            }
        } else if toggle_mute_r {
            self.mute_r = !self.mute_r;
            if let Some(eng) = &mut self.engine {
                eng.send(AudioCommand::SetMuteR(self.mute_r));
            }
        }
    }

    /// Left Half (50%): Execution, Soundcheck, Seek Scrubber, Transport + ESPERAR, and Mixer L/R.
    fn render_left_execution_column(
        &mut self,
        ui: &mut egui::Ui,
        palette: &StagePalette,
        snap: Option<crate::audio::TelemetrySnapshot>,
        transport_state: TransportState,
        is_playing: bool,
    ) {
        let t = strings(self.language);

        // 1. Header + Stage Lock + Soundcheck + Settings + Telemetry
        ui.horizontal_wrapped(|ui| {
            ui.heading(RichText::new("LIVEAUDIO").strong().color(palette.text_primary));

            let lock_btn = vector_text_button(
                ui,
                palette,
                if self.stage_locked {
                    IconKind::Lock
                } else {
                    IconKind::Unlock
                },
                if self.stage_locked {
                    t.stage_locked
                } else {
                    t.lock_stage
                },
                Vec2::new(118.0, 30.0),
                if self.stage_locked {
                    palette.btn_lock_active
                } else {
                    palette.btn_neutral
                },
                true,
            );
            if lock_btn.clicked() {
                self.stage_locked = !self.stage_locked;
            }

            if ui
                .add(
                    egui::Button::new(
                        RichText::new(if self.show_soundcheck_panel {
                            t.hide_output
                        } else {
                            t.output_soundcheck
                        })
                        .color(palette.btn_neutral.fg),
                    )
                    .fill(palette.btn_neutral.fill)
                    .min_size(Vec2::new(105.0, 30.0)),
                )
                .clicked()
            {
                self.show_soundcheck_panel = !self.show_soundcheck_panel;
                self.persist_config();
            }

            if vector_text_button(
                ui,
                palette,
                IconKind::Settings,
                t.settings_btn,
                Vec2::new(112.0, 30.0),
                palette.btn_neutral,
                true,
            )
            .on_hover_text(t.settings_tooltip)
            .clicked()
            {
                self.show_settings_dialog = true;
            }
        });

        ui.horizontal_wrapped(|ui| {
            let status_text = if self.engine.is_none() {
                t.engine_inactive
            } else {
                &self.engine_status_msg
            };
            ui.label(
                RichText::new(status_text)
                    .size(11.5)
                    .color(palette.text_secondary),
            );
            if let Some(s) = snap {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(t.reset_btn).clicked() {
                        if let Some(eng) = &self.engine {
                            eng.reset_telemetry();
                        }
                    }
                    let xrun_color = if s.underrun_count == 0 {
                        palette.status_playing
                    } else {
                        palette.status_danger
                    };
                    ui.label(
                        RichText::new(format!("XRUN: {}", s.underrun_count))
                            .strong()
                            .size(12.0)
                            .color(xrun_color),
                    );
                    ui.label(
                        RichText::new(t.format_cpu(s.callback_load_pct, s.max_callback_load_pct))
                            .monospace()
                            .size(12.0)
                            .color(palette.text_secondary),
                    );
                });
            }
        });

        if let Some(err) = &self.last_error {
            egui::Frame::NONE
                .fill(palette.error_bg)
                .stroke(egui::Stroke::new(1.0_f32, palette.error_border))
                .corner_radius(6.0)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(err).size(12.5).color(palette.error_fg));
                });
        }

        // 2. Collapsible Output Device & Soundcheck Panel (RF-13, RF-14)
        if self.show_soundcheck_panel {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let current_name = self
                        .devices
                        .iter()
                        .find(|d| Some(&d.id) == self.selected_device_id.as_ref())
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| t.default_device.to_string());

                    ui.add_enabled_ui(!self.stage_locked, |ui| {
                        egui::ComboBox::from_id_salt("output_device_combo")
                            .width(230.0)
                            .selected_text(&current_name)
                            .show_ui(ui, |ui| {
                                for dev in &self.devices {
                                    let label = if dev.is_default {
                                        format!("{} {}", dev.name, t.default_suffix)
                                    } else {
                                        dev.name.clone()
                                    };
                                    ui.selectable_value(
                                        &mut self.selected_device_id,
                                        Some(dev.id.clone()),
                                        label,
                                    );
                                }
                            });

                        ui.selectable_value(
                            &mut self.selected_mode,
                            WasapiMode::Exclusive,
                            "Exclusive",
                        );
                        ui.selectable_value(
                            &mut self.selected_mode,
                            WasapiMode::Shared,
                            "Shared",
                        );

                        if ui
                            .add(egui::Button::new(t.apply_btn).min_size(Vec2::new(68.0, 28.0)))
                            .clicked()
                        {
                            self.devices = list_output_devices().unwrap_or_default();
                            self.restart_engine();
                            self.persist_config();
                        }
                    });
                });

                ui.add_space(4.0);
                let is_stopped = !is_playing;
                ui.horizontal(|ui| {
                    let l_active = self.test_tone == TestToneChannel::LeftClick;
                    let r_active = self.test_tone == TestToneChannel::RightVs;
                    let half_w = ((ui.available_width() - 8.0) * 0.5).max(120.0);

                    let l_colors = if l_active {
                        palette.btn_test_l_active
                    } else {
                        palette.btn_neutral
                    };
                    let btn_l = egui::Button::new(
                        RichText::new(if l_active { t.stop_test_l } else { t.test_l })
                            .strong()
                            .color(l_colors.fg),
                    )
                    .min_size(Vec2::new(half_w, 36.0))
                    .fill(l_colors.fill);
                    if ui.add_enabled(is_stopped, btn_l).clicked() {
                        self.test_tone = if l_active {
                            TestToneChannel::Off
                        } else {
                            TestToneChannel::LeftClick
                        };
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetTestTone(self.test_tone));
                        }
                    }

                    let r_colors = if r_active {
                        palette.btn_test_r_active
                    } else {
                        palette.btn_neutral
                    };
                    let btn_r = egui::Button::new(
                        RichText::new(if r_active { t.stop_test_r } else { t.test_r })
                            .strong()
                            .color(r_colors.fg),
                    )
                    .min_size(Vec2::new(half_w, 36.0))
                    .fill(r_colors.fill);
                    if ui.add_enabled(is_stopped, btn_r).clicked() {
                        self.test_tone = if r_active {
                            TestToneChannel::Off
                        } else {
                            TestToneChannel::RightVs
                        };
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetTestTone(self.test_tone));
                        }
                    }
                });
            });
        }

        // 3. NOW PLAYING + UP NEXT + Interactive Seek Scrubber + Transport & ESPERAR
        if let Some(s) = snap {
            let sr = s.sample_rate.max(1) as f64;
            let total = s.total_frames as f64 / sr;
            let progress = if s.total_frames > 0 {
                (s.position_frames as f32 / s.total_frames as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };

            // Show live preview timestamp while dragging the cursor!
            let effective_progress = self.scrub_preview.unwrap_or(progress);
            let elapsed = total * effective_progress as f64;
            let remaining = (total - elapsed).max(0.0);

            let cur_title = self
                .queue
                .current_entry()
                .map(|e| e.title.clone())
                .unwrap_or_else(|| t.no_song_in_list.to_string());
            let next_title = self
                .queue
                .next_entry()
                .map(|e| e.title.clone())
                .unwrap_or_else(|| t.end_of_setlist.to_string());

            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (badge_text, badge_color) = if self.queue.waiting_for_resume && !is_playing
                    {
                        (t.status_waiting_speech.to_string(), palette.status_hold)
                    } else if !is_playing {
                        if let Some(gap) = &self.pending_segue_gap {
                            let rem = gap
                                .fire_at
                                .saturating_duration_since(Instant::now())
                                .as_secs_f32();
                            (t.format_next_in(rem), palette.status_info)
                        } else {
                            (t.status_stopped.to_string(), palette.status_stopped)
                        }
                    } else {
                        match transport_state {
                            TransportState::Playing => {
                                (t.status_playing.to_string(), palette.status_playing)
                            }
                            TransportState::FadingOut => {
                                (t.status_fade_out.to_string(), palette.status_warning)
                            }
                            TransportState::Stopped => {
                                (t.status_stopped.to_string(), palette.status_stopped)
                            }
                        }
                    };
                    ui.label(
                        RichText::new(badge_text)
                            .strong()
                            .size(14.0)
                            .color(badge_color),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let rem_color = if total > 0.0
                            && remaining <= 15.0
                            && transport_state == TransportState::Playing
                        {
                            palette.status_warning
                        } else {
                            palette.text_primary
                        };
                        ui.label(
                            RichText::new(format!("-{}", format_mm_ss(remaining)))
                                .monospace()
                                .strong()
                                .size(24.0)
                                .color(rem_color),
                        );
                        ui.label(
                            RichText::new(format!("{} /", format_mm_ss(elapsed)))
                                .monospace()
                                .size(16.0)
                                .color(palette.text_secondary),
                        );
                    });
                });

                ui.label(
                    RichText::new(&cur_title)
                        .strong()
                        .size(22.0)
                        .color(palette.text_primary),
                );

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(t.format_up_next(&next_title))
                            .strong()
                            .size(14.0)
                            .color(palette.status_info),
                    );
                    if self.queue.hold_auto_advance {
                        let hold_txt = if self.queue.waiting_for_resume {
                            t.hold_waiting_banner
                        } else {
                            t.hold_armed_banner
                        };
                        ui.label(
                            RichText::new(hold_txt)
                                .strong()
                                .size(12.5)
                                .color(palette.status_hold),
                        );
                    }
                    if !self.decoding_entry_ids.is_empty() {
                        ui.label(
                            RichText::new(t.decoding_status)
                                .italics()
                                .size(12.5)
                                .color(palette.status_warning),
                        );
                    }
                    if !self.pitching_entry_ids.is_empty() {
                        ui.label(
                            RichText::new(t.pitching_status)
                                .italics()
                                .size(12.5)
                                .color(palette.status_info),
                        );
                    }
                });

                ui.add_space(4.0);

                // M3 #1: Clickable & draggable seek scrubber!
                let can_seek = s.total_frames > 0;
                if let Some(norm) =
                    draw_seek_scrubber(ui, palette, progress, can_seek, &mut self.scrub_preview)
                {
                    let target_frame = ((norm as f64) * (s.total_frames as f64)).round() as u64;
                    if let Some(eng) = &mut self.engine {
                        eng.send(AudioCommand::Seek(target_frame));
                    }
                }

                ui.add_space(6.0);

                // Row 1 of large touchscreen transport: ANT | PLAY | STOP | PRÓX
                ui.columns(4, |cols| {
                    let can_prev = self.queue.current_index.map(|i| i > 0).unwrap_or(false);
                    let w0 = cols[0].available_width();
                    if cols[0]
                        .add_enabled(
                            can_prev,
                            egui::Button::new(
                                RichText::new(t.btn_prev)
                                    .strong()
                                    .size(15.0)
                                    .color(palette.btn_neutral.fg),
                            )
                            .fill(palette.btn_neutral.fill)
                            .min_size(Vec2::new(w0, 52.0)),
                        )
                        .clicked()
                        && self.debounce_ok()
                    {
                        let action = self.queue.step_prev(is_playing);
                        self.execute_queue_action(action);
                    }

                    let can_play = self.queue.current_index.is_some() && !is_playing;
                    let w1 = cols[1].available_width();
                    if cols[1]
                        .add_enabled(
                            can_play,
                            egui::Button::new(
                                RichText::new(t.btn_play)
                                    .strong()
                                    .size(17.0)
                                    .color(palette.btn_play.fg),
                            )
                            .min_size(Vec2::new(w1, 52.0))
                            .fill(palette.btn_play.fill),
                        )
                        .clicked()
                    {
                        self.trigger_play_or_stop(transport_state);
                    }

                    let w2 = cols[2].available_width();
                    if cols[2]
                        .add_enabled(
                            is_playing || self.pending_segue_gap.is_some(),
                            egui::Button::new(
                                RichText::new(t.btn_stop)
                                    .strong()
                                    .size(17.0)
                                    .color(palette.btn_stop.fg),
                            )
                            .min_size(Vec2::new(w2, 52.0))
                            .fill(palette.btn_stop.fill),
                        )
                        .clicked()
                        && self.debounce_ok()
                    {
                        self.video_segue_keep_alive_until = None;
                        self.pending_segue_gap = None;
                        self.pending_tts_play = None;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::Stop);
                        }
                    }

                    let can_next = self.queue.next_index().is_some();
                    let w3 = cols[3].available_width();
                    if cols[3]
                        .add_enabled(
                            can_next,
                            egui::Button::new(
                                RichText::new(t.btn_next)
                                    .strong()
                                    .size(15.0)
                                    .color(palette.btn_neutral.fg),
                            )
                            .fill(palette.btn_neutral.fill)
                            .min_size(Vec2::new(w3, 52.0)),
                        )
                        .clicked()
                        && self.debounce_ok()
                    {
                        let action = self.queue.step_next(is_playing);
                        self.execute_queue_action(action);
                    }
                });

                ui.add_space(4.0);

                // Row 2 of transport: PANIC STOP | ESPERAR / ▶ RETOMAR (M3 #2!)
                ui.columns(2, |cols| {
                    let w0 = cols[0].available_width();
                    let panic_btn = egui::Button::new(
                        RichText::new(t.btn_panic_stop)
                            .strong()
                            .size(16.0)
                            .color(palette.btn_panic.fg),
                    )
                    .min_size(Vec2::new(w0, 54.0))
                    .fill(palette.btn_panic.fill);
                    if cols[0].add(panic_btn).clicked() {
                        self.video_segue_keep_alive_until = None;
                        self.pending_segue_gap = None;
                        self.pending_tts_play = None;
                        self.test_tone = TestToneChannel::Off;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::PanicStop);
                        }
                    }

                    // M3 #2: ESPERAR / ▶ RETOMAR (pauses auto-advance for singer talk, then resumes!)
                    let w1 = cols[1].available_width();
                    let (hold_icon, hold_label, hold_colors) = if self.queue.waiting_for_resume
                        && !is_playing
                    {
                        (
                            IconKind::ResumePlay,
                            t.btn_resume_queue,
                            palette.btn_hold_resume,
                        )
                    } else if self.queue.hold_auto_advance {
                        (
                            IconKind::HoldPause,
                            t.btn_holding_end,
                            palette.btn_hold_armed,
                        )
                    } else {
                        (
                            IconKind::HoldPause,
                            t.btn_hold_idle,
                            palette.btn_hold_idle,
                        )
                    };

                    if vector_text_button(
                        &mut cols[1],
                        palette,
                        hold_icon,
                        hold_label,
                        Vec2::new(w1, 54.0),
                        hold_colors,
                        true,
                    )
                    .on_hover_text(t.hold_tooltip)
                    .clicked()
                        && self.debounce_ok()
                    {
                        let action = self.queue.toggle_hold_or_resume(is_playing);
                        self.execute_queue_action(action);
                    }
                });
            });

            // 4. Independent L (Click) & R (VS) Mixer + VU Meters (RF-11, RF-12)
            egui::Frame::group(ui.style()).show(ui, |ui| {
                draw_vu_meter(
                    ui,
                    palette,
                    t.channel_l_label,
                    s.peak_l,
                    s.clip_l,
                    palette.vu_bar_l,
                );
                ui.horizontal(|ui| {
                    let mute_l_colors = if self.mute_l {
                        palette.btn_mute_active
                    } else {
                        palette.btn_neutral
                    };
                    let mute_btn = egui::Button::new(
                        RichText::new(if self.mute_l {
                            t.muted_l_btn
                        } else {
                            t.mute_l_btn
                        })
                        .strong()
                        .color(mute_l_colors.fg),
                    )
                    .min_size(Vec2::new(125.0, 40.0))
                    .fill(mute_l_colors.fill);
                    if ui.add(mute_btn).clicked() {
                        self.mute_l = !self.mute_l;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetMuteL(self.mute_l));
                        }
                    }
                    let slider = ui.add(
                        egui::Slider::new(&mut self.gain_l_db, -36.0..=6.0)
                            .suffix(" dB")
                            .text(t.vol_l_label),
                    );
                    if slider.changed() {
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetGainL(db_to_linear(self.gain_l_db)));
                        }
                    }
                    if slider.drag_stopped() {
                        self.persist_config();
                    }
                });

                ui.separator();

                draw_vu_meter(
                    ui,
                    palette,
                    t.channel_r_label,
                    s.peak_r,
                    s.clip_r,
                    palette.vu_bar_r,
                );
                ui.horizontal(|ui| {
                    let mute_r_colors = if self.mute_r {
                        palette.btn_mute_active
                    } else {
                        palette.btn_neutral
                    };
                    let mute_btn = egui::Button::new(
                        RichText::new(if self.mute_r {
                            t.muted_r_btn
                        } else {
                            t.mute_r_btn
                        })
                        .strong()
                        .color(mute_r_colors.fg),
                    )
                    .min_size(Vec2::new(140.0, 40.0))
                    .fill(mute_r_colors.fill);
                    if ui.add(mute_btn).clicked() {
                        self.mute_r = !self.mute_r;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetMuteR(self.mute_r));
                        }
                    }
                    let slider = ui.add(
                        egui::Slider::new(&mut self.gain_r_db, -36.0..=6.0)
                            .suffix(" dB")
                            .text(t.vol_r_label),
                    );
                    if slider.changed() {
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetGainR(db_to_linear(self.gain_r_db)));
                        }
                    }
                    if slider.drag_stopped() {
                        self.persist_config();
                    }
                });

                // Quick Pitch Control for active song's R (VS) channel (adjusted before PLAY).
                if let Some(cur_idx) = self.queue.current_index {
                    let cur_pitch = self
                        .queue
                        .entries
                        .get(cur_idx)
                        .map(|e| e.pitch_semitones)
                        .unwrap_or(0);
                    let can_edit_pitch = !self.stage_locked && !is_playing;
                    let mut new_pitch = cur_pitch;

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(t.pitch_vs_label)
                                .size(12.5)
                                .color(palette.text_secondary),
                        );
                        ui.add_enabled_ui(can_edit_pitch, |ui| {
                            if ui
                                .add_enabled(
                                    cur_pitch > MIN_PITCH_SEMITONES,
                                    egui::Button::new(RichText::new("-1").strong())
                                        .min_size(Vec2::new(36.0, 28.0)),
                                )
                                .on_hover_text(t.pitch_down_tooltip)
                                .clicked()
                            {
                                new_pitch = (cur_pitch - 1).clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
                            }

                            let pitch_label = if cur_pitch > 0 {
                                format!("+{cur_pitch} st")
                            } else {
                                format!("{cur_pitch} st")
                            };
                            let pitch_color = if cur_pitch == 0 {
                                palette.text_primary
                            } else {
                                palette.status_info
                            };
                            ui.label(
                                RichText::new(pitch_label)
                                    .monospace()
                                    .strong()
                                    .size(14.0)
                                    .color(pitch_color),
                            );

                            if ui
                                .add_enabled(
                                    cur_pitch < MAX_PITCH_SEMITONES,
                                    egui::Button::new(RichText::new("+1").strong())
                                        .min_size(Vec2::new(36.0, 28.0)),
                                )
                                .on_hover_text(t.pitch_up_tooltip)
                                .clicked()
                            {
                                new_pitch = (cur_pitch + 1).clamp(MIN_PITCH_SEMITONES, MAX_PITCH_SEMITONES);
                            }

                            if cur_pitch != 0
                                && ui
                                    .add(
                                        egui::Button::new("0 st")
                                            .min_size(Vec2::new(42.0, 28.0)),
                                    )
                                    .on_hover_text(t.pitch_reset_tooltip)
                                    .clicked()
                            {
                                new_pitch = 0;
                            }
                        });

                        if is_playing {
                            ui.label(
                                RichText::new(t.pitch_stop_to_edit)
                                    .size(11.0)
                                    .color(palette.text_muted),
                            );
                        }
                    });

                    if new_pitch != cur_pitch {
                        if let Some(entry) = self.queue.entries.get_mut(cur_idx) {
                            entry.pitch_semitones = new_pitch;
                        }
                        self.dispatch_entry_load(cur_idx, DecodePurpose::ArmOnly);
                    }
                }
            });
        }
    }

    /// Right Half (50%): Execution List / Setlist Panel with crisp vector icons (M3 #4).
    fn render_right_setlist_column(
        &mut self,
        ui: &mut egui::Ui,
        palette: &StagePalette,
        is_playing: bool,
    ) {
        let t = strings(self.language);

        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_height(ui.available_height());

            let is_filtered = !self.setlist_search.trim().is_empty();
            let matching_count = if is_filtered {
                self.queue
                    .entries
                    .iter()
                    .filter(|e| e.matches_query(&self.setlist_search))
                    .count()
            } else {
                self.queue.entries.len()
            };

            ui.horizontal(|ui| {
                let heading_text =
                    t.format_setlist_heading(self.queue.entries.len(), matching_count, is_filtered);
                ui.heading(
                    RichText::new(heading_text)
                        .strong()
                        .size(18.0)
                        .color(palette.text_primary),
                );
            });

            // Toolbar with crisp Painter-drawn vector icons!
            ui.horizontal_wrapped(|ui| {
                if vector_text_button(
                    ui,
                    palette,
                    IconKind::Plus,
                    t.add_btn,
                    Vec2::new(112.0, 38.0),
                    palette.btn_primary,
                    true,
                )
                .clicked()
                {
                    if let Some(files) = rfd::FileDialog::new()
                        .add_filter(
                            t.dialog_audio_video_filter,
                            &["wav", "flac", "mp3", "wma", "m4a", "ogg", "mp4", "m4v"],
                        )
                        .pick_files()
                    {
                        self.handle_incoming_files(files);
                    }
                }

                if vector_text_button(
                    ui,
                    palette,
                    IconKind::FolderOpen,
                    t.open_setlist_btn,
                    Vec2::new(124.0, 38.0),
                    palette.btn_neutral,
                    !self.stage_locked && !is_playing,
                )
                .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter(t.dialog_setlist_filter, &["json"])
                        .pick_file()
                    {
                        match self.queue.load_from_file(&path) {
                            Ok(action) => {
                                self.last_setlist_path = Some(path);
                                self.persist_config();
                                self.last_error = None;
                                self.execute_queue_action(action);
                            }
                            Err(e) => self.last_error = Some(e),
                        }
                    }
                }

                if vector_text_button(
                    ui,
                    palette,
                    IconKind::Save,
                    t.save_btn,
                    Vec2::new(94.0, 38.0),
                    palette.btn_neutral,
                    !self.queue.entries.is_empty(),
                )
                .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("setlist_show.json")
                        .add_filter(t.dialog_setlist_filter, &["json"])
                        .save_file()
                    {
                        if let Err(e) = self.queue.save_to_file(&path) {
                            self.last_error = Some(e);
                        } else {
                            self.last_setlist_path = Some(path);
                            self.persist_config();
                            self.last_error = None;
                        }
                    }
                }
            });

            // Global End-Behavior Toggle + Inter-Song Gap (Segue)
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(t.default_end_label)
                        .size(12.5)
                        .color(palette.text_secondary),
                );
                let prev_behavior = self.queue.default_end_behavior;
                ui.selectable_value(
                    &mut self.queue.default_end_behavior,
                    EndBehavior::StopAtEnd,
                    t.end_behavior_stop,
                );
                ui.selectable_value(
                    &mut self.queue.default_end_behavior,
                    EndBehavior::Segue,
                    t.end_behavior_segue,
                );
                if self.queue.default_end_behavior != prev_behavior {
                    self.persist_config();
                }

                ui.separator();
                ui.add_enabled_ui(!self.stage_locked, |ui| {
                    let gap_resp = ui
                        .add(
                            egui::DragValue::new(&mut self.inter_song_gap_sec)
                                .range(0.0..=30.0)
                                .speed(0.1)
                                .fixed_decimals(1)
                                .prefix(t.interval_prefix)
                                .suffix(" s"),
                        )
                        .on_hover_text(t.interval_tooltip);
                    if gap_resp.drag_stopped() || (gap_resp.changed() && !gap_resp.dragged()) {
                        self.inter_song_gap_sec = self.inter_song_gap_sec.clamp(0.0, 30.0);
                        self.persist_config();
                    }
                });
            });

            // Stage automation options (trailing silence trim on R/VS + L-only TTS preroll)
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(!self.stage_locked, |ui| {
                    let prev_trim = self.trim_trailing_silence;
                    ui.checkbox(&mut self.trim_trailing_silence, t.trim_silence_checkbox)
                        .on_hover_text(t.trim_silence_tooltip);
                    if self.trim_trailing_silence != prev_trim {
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetTrimTrailingSilence(
                                self.trim_trailing_silence,
                            ));
                        }
                        self.persist_config();
                    }

                    let prev_tts = self.tts_preroll_enabled;
                    ui.checkbox(&mut self.tts_preroll_enabled, t.tts_preroll_checkbox)
                        .on_hover_text(t.tts_preroll_tooltip);
                    if self.tts_preroll_enabled != prev_tts {
                        if !self.tts_preroll_enabled {
                            self.pending_tts_play = None;
                        } else {
                            self.preload_tts_for_active_and_next();
                        }
                        self.persist_config();
                    }

                    let prev_vid = self.show_video_window;
                    ui.checkbox(&mut self.show_video_window, t.show_video_checkbox)
                        .on_hover_text(t.show_video_tooltip);
                    if self.show_video_window != prev_vid {
                        self.persist_config();
                    }
                });
            });

            ui.label(
                RichText::new(t.keyboard_hints)
                    .size(11.5)
                    .color(palette.text_muted),
            );

            // Textual search bar (accent-insensitive, case-insensitive, multi-token, Ctrl+F)
            let mut search_enter_idx: Option<usize> = None;
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::new(22.0, 32.0), egui::Sense::hover());
                paint_icon(
                    ui.painter(),
                    icon_rect.shrink(3.0),
                    IconKind::Search,
                    if is_filtered {
                        palette.search_icon_active
                    } else {
                        palette.search_icon_idle
                    },
                );

                let clear_reserved = if self.setlist_search.is_empty() { 8.0 } else { 44.0 };
                let input_w = (ui.available_width() - clear_reserved).max(120.0);
                let search_resp = ui.add_sized(
                    Vec2::new(input_w, 32.0),
                    egui::TextEdit::singleline(&mut self.setlist_search)
                        .hint_text(t.search_placeholder),
                );

                if self.focus_search_requested {
                    search_resp.request_focus();
                    self.focus_search_requested = false;
                }
                if search_resp.has_focus() {
                    let (esc, down, up, end_key, enter) = ui.input(|i| {
                        (
                            i.key_pressed(egui::Key::Escape),
                            i.key_pressed(egui::Key::ArrowDown),
                            i.key_pressed(egui::Key::ArrowUp),
                            i.key_pressed(egui::Key::End),
                            i.key_pressed(egui::Key::Enter),
                        )
                    });
                    if esc {
                        self.setlist_search.clear();
                        self.selected_list_index = None;
                        if let Some(cur) = self.queue.current_index {
                            self.scroll_request = Some(SetlistScrollRequest::PinTop(cur));
                        }
                        search_resp.surrender_focus();
                    } else if down {
                        if let Some(t_idx) = self.queue.step_visible(
                            self.selected_list_index,
                            &self.setlist_search,
                            1,
                        ) {
                            self.selected_list_index = Some(t_idx);
                            self.scroll_request = Some(SetlistScrollRequest::Reveal(t_idx));
                        }
                    } else if up {
                        if let Some(t_idx) = self.queue.step_visible(
                            self.selected_list_index,
                            &self.setlist_search,
                            -1,
                        ) {
                            self.selected_list_index = Some(t_idx);
                            self.scroll_request = Some(SetlistScrollRequest::Reveal(t_idx));
                        }
                    } else if end_key {
                        if let Some(last_idx) = self.queue.last_visible_index(&self.setlist_search)
                        {
                            self.selected_list_index = Some(last_idx);
                            self.scroll_request = Some(SetlistScrollRequest::PinBottom(last_idx));
                        }
                    } else if enter {
                        let visible = self.queue.visible_indices(&self.setlist_search);
                        let chosen = self
                            .selected_list_index
                            .filter(|idx| visible.contains(idx))
                            .or_else(|| visible.first().copied());
                        if let Some(idx) = chosen {
                            search_enter_idx = Some(idx);
                            self.setlist_search.clear();
                            self.selected_list_index = None;
                            search_resp.surrender_focus();
                        }
                    }
                }

                if !self.setlist_search.is_empty()
                    && vector_icon_button(
                        ui,
                        palette,
                        IconKind::TrashX,
                        Vec2::new(32.0, 32.0),
                        palette.btn_search_clear,
                        true,
                        t.clear_search_tooltip,
                    )
                    .clicked()
                {
                    self.setlist_search.clear();
                }
            });

            if let Some(idx) = search_enter_idx {
                if self.debounce_ok() {
                    let action = self.queue.select_or_queue_existing(idx, is_playing);
                    self.execute_queue_action(action);
                    if let Some(cur) = self.queue.current_index {
                        self.scroll_request = Some(SetlistScrollRequest::PinTop(cur));
                    }
                }
            }

            ui.separator();

            let mut clicked_row: Option<usize> = None;
            let mut cycle_behavior_idx: Option<usize> = None;
            let mut cycle_video_idx: Option<usize> = None;
            let mut move_up_idx: Option<usize> = None;
            let mut move_down_idx: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let mut updated_active_trim_db: Option<f32> = None;
            let mut updated_pitch_idx: Option<usize> = None;

            let current_idx = self.queue.current_index;
            let next_idx = self.queue.next_index();
            let selected_idx = self.selected_list_index;
            let total_rows = self.queue.entries.len();
            let default_end = self.queue.default_end_behavior;
            let active_scroll_req = self.scroll_request.take();
            let scroll_viewport_h = ui.available_height();

            egui::ScrollArea::vertical()
                .id_salt("setlist_scroll_area")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.queue.entries.is_empty() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(t.empty_list_title)
                                    .strong()
                                    .size(18.0)
                                    .color(palette.text_secondary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(t.empty_list_subtitle)
                                    .size(13.5)
                                    .color(palette.text_muted),
                            );
                        });
                        return;
                    }

                    if is_filtered && matching_count == 0 {
                        ui.add_space(32.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(t.format_no_match(self.setlist_search.trim()))
                                    .strong()
                                    .size(15.5)
                                    .color(palette.text_secondary),
                            );
                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new(t.clear_search_btn)
                                        .min_size(Vec2::new(130.0, 36.0)),
                                )
                                .clicked()
                            {
                                self.setlist_search.clear();
                            }
                        });
                        return;
                    }

                    let search_query = self.setlist_search.clone();
                    for (idx, entry) in self.queue.entries.iter_mut().enumerate() {
                        if is_filtered && !entry.matches_query(&search_query) {
                            continue;
                        }
                        let is_cur = current_idx == Some(idx);
                        let is_next = next_idx == Some(idx);
                        let is_selected = selected_idx == Some(idx);
                        let is_loading = self.decoding_entry_ids.contains(&entry.id);
                        let is_cached = self.decoded_cache.contains_key(&entry.path);

                        let (row_fill, row_border) = if is_cur && is_playing {
                            (palette.row_playing_bg, palette.row_playing_border)
                        } else if is_cur {
                            (palette.row_armed_bg, palette.row_armed_border)
                        } else if is_next {
                            (palette.row_next_bg, palette.row_next_border)
                        } else {
                            (palette.row_default_bg, palette.row_default_border)
                        };
                        let row_stroke = if is_selected {
                            egui::Stroke::new(2.0_f32, palette.row_selected_stroke)
                        } else {
                            egui::Stroke::new(1.0_f32, row_border)
                        };

                        let card_resp = egui::Frame::NONE
                            .fill(row_fill)
                            .stroke(row_stroke)
                            .corner_radius(6.0)
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                // Top line of song card: Play/Select title button + vector action buttons
                                ui.horizontal(|ui| {
                                    let badge = if entry.missing_on_disk {
                                        (t.badge_missing, palette.status_danger)
                                    } else if is_loading {
                                        (t.badge_loading, palette.status_warning)
                                    } else if is_cur && is_playing {
                                        (t.badge_playing, palette.status_playing)
                                    } else if is_cur {
                                        (t.badge_armed, palette.status_armed)
                                    } else if is_next {
                                        (t.badge_next, palette.status_next)
                                    } else {
                                        (t.badge_queue, palette.status_stopped)
                                    };

                                    let title_btn = egui::Button::new(
                                        RichText::new(format!("{:02}. {}", idx + 1, entry.title))
                                            .strong()
                                            .size(15.5)
                                            .color(palette.text_primary),
                                    )
                                    .frame(false)
                                    .min_size(Vec2::new(140.0, 34.0));

                                    if ui
                                        .add(title_btn)
                                        .on_hover_text(if is_playing {
                                            t.row_click_playing_tooltip
                                        } else {
                                            t.row_click_stopped_tooltip
                                        })
                                        .clicked()
                                    {
                                        clicked_row = Some(idx);
                                    }

                                    ui.label(
                                        RichText::new(format!("[{}]", badge.0))
                                            .strong()
                                            .size(11.5)
                                            .color(badge.1),
                                    );

                                    // Right-aligned crisp vector icon buttons!
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let can_edit = !self.stage_locked;
                                            let can_remove = can_edit && !(is_playing && is_cur);

                                            if vector_icon_button(
                                                ui,
                                                palette,
                                                IconKind::TrashX,
                                                Vec2::new(32.0, 32.0),
                                                palette.btn_trash,
                                                can_remove,
                                                t.remove_from_list_tooltip,
                                            )
                                            .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }

                                            if vector_icon_button(
                                                ui,
                                                palette,
                                                IconKind::ArrowDown,
                                                Vec2::new(32.0, 32.0),
                                                palette.btn_neutral,
                                                can_edit && !is_filtered && idx + 1 < total_rows,
                                                if is_filtered {
                                                    t.clear_search_to_reorder_tooltip
                                                } else {
                                                    t.move_down_tooltip
                                                },
                                            )
                                            .clicked()
                                            {
                                                move_down_idx = Some(idx);
                                            }

                                            if vector_icon_button(
                                                ui,
                                                palette,
                                                IconKind::ArrowUp,
                                                Vec2::new(32.0, 32.0),
                                                palette.btn_neutral,
                                                can_edit && !is_filtered && idx > 0,
                                                if is_filtered {
                                                    t.clear_search_to_reorder_tooltip
                                                } else {
                                                    t.move_up_tooltip
                                                },
                                            )
                                            .clicked()
                                            {
                                                move_up_idx = Some(idx);
                                            }

                                            // Per-song Stop vs Segue vector icon toggle!
                                            let eff = entry.end_behavior.unwrap_or(default_end);
                                            let is_override = entry.end_behavior.is_some();
                                            let (beh_icon, beh_colors, beh_tip) = match eff {
                                                EndBehavior::Segue => (
                                                    IconKind::SegueLoop,
                                                    if is_override {
                                                        palette.btn_segue_override
                                                    } else {
                                                        palette.btn_segue_default
                                                    },
                                                    t.row_end_segue_tooltip,
                                                ),
                                                EndBehavior::StopAtEnd => (
                                                    IconKind::StopEnd,
                                                    if is_override {
                                                        palette.btn_stop_end_override
                                                    } else {
                                                        palette.btn_neutral
                                                    },
                                                    t.row_end_stop_tooltip,
                                                ),
                                            };
                                            if vector_icon_button(
                                                ui,
                                                palette,
                                                beh_icon,
                                                Vec2::new(32.0, 32.0),
                                                beh_colors,
                                                can_edit,
                                                beh_tip,
                                            )
                                            .clicked()
                                            {
                                                cycle_behavior_idx = Some(idx);
                                            }

                                            // Per-song MP4 video window override toggle (only shown on .mp4/.m4v entries).
                                            if entry.is_video_file() {
                                                let eff_vid = entry
                                                    .effective_video_window(self.show_video_window);
                                                let vid_override = entry.video_window.is_some();
                                                let (vid_lbl, vid_colors, vid_tip) = if eff_vid {
                                                    (
                                                        t.vid_on_label,
                                                        if vid_override {
                                                            palette.btn_video_override_on
                                                        } else {
                                                            palette.btn_video_default_on
                                                        },
                                                        if vid_override {
                                                            t.vid_force_on_tooltip
                                                        } else {
                                                            t.vid_default_on_tooltip
                                                        },
                                                    )
                                                } else {
                                                    (
                                                        t.vid_off_label,
                                                        if vid_override {
                                                            palette.btn_video_override_off
                                                        } else {
                                                            palette.btn_neutral
                                                        },
                                                        if vid_override {
                                                            t.vid_force_off_tooltip
                                                        } else {
                                                            t.vid_default_off_tooltip
                                                        },
                                                    )
                                                };
                                                let vid_btn = egui::Button::new(
                                                    RichText::new(vid_lbl)
                                                        .strong()
                                                        .size(10.5)
                                                        .color(vid_colors.fg),
                                                )
                                                .fill(vid_colors.fill)
                                                .min_size(Vec2::new(48.0, 32.0));
                                                if ui
                                                    .add_enabled(can_edit, vid_btn)
                                                    .on_hover_text(vid_tip)
                                                    .clicked()
                                                {
                                                    cycle_video_idx = Some(idx);
                                                }
                                            }
                                        },
                                    );
                                });

                                // Second compact line: metadata badge + per-song VS (R) trim
                                ui.horizontal(|ui| {
                                    if let Some(meta) = &entry.metadata {
                                        let saved_sec =
                                            (meta.duration_sec - meta.trimmed_duration_sec).max(0.0);
                                        let dur = if self.trim_trailing_silence
                                            && meta.trimmed_duration_sec > 0.0
                                            && saved_sec >= 1.0
                                        {
                                            format!(
                                                "{} (-{}s)",
                                                format_mm_ss(meta.trimmed_duration_sec),
                                                saved_sec.round() as u64
                                            )
                                        } else {
                                            format_mm_ss(meta.duration_sec)
                                        };
                                        let tag = if meta.is_mono_warning {
                                            format!("{dur} | {}", t.mono_only_r_tag)
                                        } else if meta.is_lossy {
                                            format!("{dur} | {} (Lossy)", meta.codec)
                                        } else {
                                            format!(
                                                "{dur} | {} {}k",
                                                meta.codec,
                                                meta.original_sample_rate / 1000
                                            )
                                        };
                                        let tag_color = if meta.is_mono_warning {
                                            palette.meta_mono
                                        } else if meta.is_lossy {
                                            palette.meta_lossy
                                        } else {
                                            palette.meta_ok
                                        };
                                        ui.label(RichText::new(tag).size(11.5).color(tag_color));
                                    } else if is_cached {
                                        ui.label(
                                            RichText::new("RAM OK")
                                                .size(11.0)
                                                .color(palette.meta_ok),
                                        );
                                    }

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.stage_locked,
                                                    egui::DragValue::new(&mut entry.trim_r_db)
                                                        .range(-12.0..=6.0)
                                                        .speed(0.1)
                                                        .prefix("VS ")
                                                        .suffix(" dB"),
                                                )
                                                .changed()
                                                && is_cur
                                            {
                                                updated_active_trim_db = Some(entry.trim_r_db);
                                            }

                                            let pitch_enabled =
                                                !self.stage_locked && !(is_cur && is_playing);
                                            if ui
                                                .add_enabled(
                                                    pitch_enabled,
                                                    egui::DragValue::new(&mut entry.pitch_semitones)
                                                        .range(
                                                            MIN_PITCH_SEMITONES
                                                                ..=MAX_PITCH_SEMITONES,
                                                        )
                                                        .speed(0.15)
                                                        .prefix(t.pitch_drag_prefix)
                                                        .suffix(" st"),
                                                )
                                                .on_hover_text(t.pitch_drag_tooltip)
                                                .changed()
                                            {
                                                updated_pitch_idx = Some(idx);
                                            }
                                        },
                                    );
                                });
                            });

                        match active_scroll_req {
                            Some(SetlistScrollRequest::PinTop(t_idx)) if t_idx == idx => {
                                card_resp.response.scroll_to_me(Some(egui::Align::TOP));
                            }
                            Some(SetlistScrollRequest::Reveal(t_idx)) if t_idx == idx => {
                                card_resp.response.scroll_to_me(None);
                            }
                            Some(SetlistScrollRequest::PinBottom(t_idx)) if t_idx == idx => {
                                card_resp.response.scroll_to_me(Some(egui::Align::BOTTOM));
                            }
                            _ => {}
                        }
                    }

                    if !is_filtered && total_rows > 1 {
                        // Trailing scroll runway so even songs near the end of the setlist
                        // can advance cleanly to the TOP of the viewport when active.
                        ui.add_space((scroll_viewport_h - 86.0).max(0.0));
                    }
                });

            if let Some(trim_db) = updated_active_trim_db {
                if let Some(eng) = &mut self.engine {
                    eng.send(AudioCommand::SetTrackTrimR(db_to_linear(trim_db)));
                }
            }
            if let Some(idx) = updated_pitch_idx {
                if self.queue.current_index == Some(idx) && !is_playing {
                    self.dispatch_entry_load(idx, DecodePurpose::ArmOnly);
                } else if self.queue.next_index() == Some(idx) {
                    self.dispatch_entry_load(idx, DecodePurpose::PreloadOnly);
                }
            }
            if let Some(idx) = clicked_row {
                if self.debounce_ok() {
                    self.selected_list_index = None;
                    let action = self.queue.select_or_queue_existing(idx, is_playing);
                    self.execute_queue_action(action);
                }
            }
            if let Some(idx) = cycle_behavior_idx {
                self.queue.cycle_entry_end_behavior(idx);
            }
            if let Some(idx) = cycle_video_idx {
                self.queue.cycle_entry_video_window(idx);
            }
            if let Some(idx) = move_up_idx {
                self.queue.move_up(idx);
                if let Some(next_i) = self.queue.next_index() {
                    self.execute_queue_action(QueueAction::PreloadNext(next_i));
                }
            }
            if let Some(idx) = move_down_idx {
                self.queue.move_down(idx);
                if let Some(next_i) = self.queue.next_index() {
                    self.execute_queue_action(QueueAction::PreloadNext(next_i));
                }
            }
            if let Some(idx) = remove_idx {
                let removed = self.queue.remove(idx, is_playing);
                if removed && !is_playing {
                    if let Some(cur_i) = self.queue.current_index {
                        self.execute_queue_action(QueueAction::LoadArmed(cur_i));
                    }
                }
            }
        });
    }

    /// Modal Settings dialog for Theme (System / Dark / Light) and Language (PT-BR / EN / ES).
    fn render_settings_dialog(&mut self, ctx: &egui::Context, palette: &StagePalette) {
        if !self.show_settings_dialog {
            return;
        }
        let t = strings(self.language);

        // Backdrop scrim to visually focus the modal and allow click-outside dismissal.
        let screen_rect = ctx.screen_rect();
        egui::Area::new(egui::Id::new("settings_modal_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen_rect.min)
            .show(ctx, |ui| {
                let resp = ui.allocate_response(screen_rect.size(), egui::Sense::click());
                ui.painter().rect_filled(screen_rect, 0.0, palette.modal_scrim);
                if resp.clicked() {
                    self.show_settings_dialog = false;
                }
            });

        let mut open = self.show_settings_dialog;
        let mut theme_changed = false;
        let mut language_changed = false;

        egui::Window::new(t.settings_dialog_title)
            .id(egui::Id::new("liveaudio_settings_window"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(460.0, 0.0))
            .open(&mut open)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(palette.panel_bg)
                    .stroke(egui::Stroke::new(1.2_f32, palette.border_strong))
                    .inner_margin(egui::Margin::same(16))
                    .corner_radius(10.0),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 10.0);

                // Theme Section
                ui.label(
                    RichText::new(t.settings_theme_section)
                        .strong()
                        .size(15.5)
                        .color(palette.text_primary),
                );
                ui.label(
                    RichText::new(t.settings_theme_desc)
                        .size(12.5)
                        .color(palette.text_secondary),
                );

                ui.columns(3, |cols| {
                    let theme_options = [
                        (AppTheme::System, t.theme_system_label),
                        (AppTheme::Dark, t.theme_dark_label),
                        (AppTheme::Light, t.theme_light_label),
                    ];
                    for (idx, (mode, label)) in theme_options.into_iter().enumerate() {
                        let selected = self.theme == mode;
                        let colors = if selected {
                            palette.btn_primary
                        } else {
                            palette.btn_neutral
                        };
                        let w = cols[idx].available_width();
                        let btn = egui::Button::new(
                            RichText::new(label).strong().size(13.5).color(colors.fg),
                        )
                        .fill(colors.fill)
                        .min_size(Vec2::new(w, 38.0));
                        if cols[idx].add(btn).clicked() && !selected {
                            self.theme = mode;
                            theme_changed = true;
                        }
                    }
                });

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(2.0);

                // Language Section
                ui.label(
                    RichText::new(t.settings_language_section)
                        .strong()
                        .size(15.5)
                        .color(palette.text_primary),
                );
                ui.label(
                    RichText::new(t.settings_language_desc)
                        .size(12.5)
                        .color(palette.text_secondary),
                );

                ui.columns(3, |cols| {
                    for (idx, lang) in AppLanguage::ALL.into_iter().enumerate() {
                        let selected = self.language == lang;
                        let colors = if selected {
                            palette.btn_primary
                        } else {
                            palette.btn_neutral
                        };
                        let w = cols[idx].available_width();
                        let btn = egui::Button::new(
                            RichText::new(lang.native_name())
                                .strong()
                                .size(13.0)
                                .color(colors.fg),
                        )
                        .fill(colors.fill)
                        .min_size(Vec2::new(w, 38.0));
                        if cols[idx].add(btn).clicked() && !selected {
                            self.language = lang;
                            language_changed = true;
                        }
                    }
                });

                ui.add_space(6.0);
                ui.separator();

                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t.settings_saved_note)
                            .size(11.5)
                            .color(palette.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_btn = egui::Button::new(
                            RichText::new(t.close_btn)
                                .strong()
                                .size(13.5)
                                .color(palette.btn_primary.fg),
                        )
                        .fill(palette.btn_primary.fill)
                        .min_size(Vec2::new(92.0, 34.0));
                        if ui.add(close_btn).clicked() {
                            self.show_settings_dialog = false;
                        }
                    });
                });
            });

        if !open {
            self.show_settings_dialog = false;
        }
        if theme_changed {
            theme::apply_theme(ctx, self.theme);
            self.persist_config();
        }
        if language_changed {
            let new_t = strings(self.language);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(
                new_t.app_window_title.to_string(),
            ));
            if self.tts_preroll_enabled {
                let _ = self.tts_tx.send(TtsRequest {
                    cache_key: String::new(),
                    speech_text: String::new(),
                    target_sample_rate: self.current_sample_rate(),
                    language: self.language,
                });
                self.preload_tts_for_active_and_next();
            }
            self.persist_config();
        }
    }
    /// Manage the secondary overlay video window (`eframe` Multi-Viewport) synchronized
    /// to the WASAPI audio master clock:
    /// - Opens automatically (AlwaysOnTop) when an `.mp4` with video enabled starts playing.
    /// - Seamlessly swaps streams between two consecutive `.mp4` tracks in Segue (zero flicker).
    /// - Closes automatically on Stop, PanicStop, StopAtEnd, Hold, Inter-Song Gap, or non-video track.
    /// - Manual `X` close dismisses only the video for the current play without stopping PA audio.
    /// - Stage shortcuts (`Space`, `Esc`/`F12`, `H`/`P`, `M`, `←`/`→`, plus `F11` fullscreen) work
    ///   even while the overlay video window has focus.
    fn update_and_render_video_window(
        &mut self,
        ctx: &egui::Context,
        snap: Option<crate::audio::TelemetrySnapshot>,
        transport_state: TransportState,
        is_playing: bool,
    ) {
        let video_vp_id = egui::ViewportId::from_hash_of("liveaudio_video_window");

        // Clear Segue keep-alive once the next song is actively playing or timeout elapsed.
        if is_playing {
            self.video_segue_keep_alive_until = None;
        } else if self
            .video_segue_keep_alive_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.video_segue_keep_alive_until = None;
        }
        let keep_alive = self.video_segue_keep_alive_until.is_some();

        // Reset manual video dismissal once playback stops cleanly or active track changes.
        let cur_entry_info = self.queue.current_entry().map(|e| {
            (
                e.id,
                e.path.clone(),
                e.title.clone(),
                e.effective_video_window(self.show_video_window),
            )
        });
        if !is_playing && self.pending_tts_play.is_none() && !keep_alive {
            self.video_dismissed_entry_id = None;
        } else if let Some((eid, _, _, _)) = &cur_entry_info {
            if self.video_dismissed_entry_id.is_some_and(|d| d != *eid) {
                self.video_dismissed_entry_id = None;
            }
        }

        let active_video_target = cur_entry_info.and_then(|(eid, path, title, vid_enabled)| {
            let active_transport = is_playing || self.pending_tts_play.is_some() || keep_alive;
            if vid_enabled
                && active_transport
                && self.pending_segue_gap.is_none()
                && self.video_dismissed_entry_id != Some(eid)
            {
                Some((eid, path, title))
            } else {
                None
            }
        });

        let Some((cur_eid, video_path, video_title)) = active_video_target else {
            if self.video_window_open {
                ctx.send_viewport_cmd_to(video_vp_id, egui::ViewportCommand::Close);
                self.video_window_open = false;
                self.video_texture = None;
                self.video_player.close();
                self.persist_config();
            } else if self.video_player.active_path().is_some() {
                self.video_player.close();
            }
            return;
        };

        // Publish WASAPI master clock lock-free to the background video worker.
        if let Some(s) = snap {
            let sr = s.sample_rate.max(1) as u64;
            let pos_us = s.position_frames.saturating_mul(1_000_000) / sr;
            self.video_player.update_audio_clock(pos_us, is_playing);
        } else {
            self.video_player.update_audio_clock(0, false);
        }

        // Open (or seamlessly switch to) the target MP4 without closing the OS window.
        self.video_player.open(video_path);

        // Upload newest decoded frame (24–30 Hz only when a new frame arrives) to shared GPU texture.
        if let Some(frame) = self.video_player.take_latest_frame() {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width, frame.height],
                &frame.rgba,
            );
            if let Some(tex) = &mut self.video_texture {
                tex.set(img, egui::TextureOptions::LINEAR);
            } else {
                self.video_texture = Some(ctx.load_texture(
                    "liveaudio_video_frame",
                    img,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }

        let t = strings(self.language);
        let mut builder = egui::ViewportBuilder::default()
            .with_title(format!("{} {video_title}", t.video_window_title_prefix))
            .with_always_on_top()
            .with_inner_size(self.video_window_size.unwrap_or([960.0, 540.0]))
            .with_min_inner_size([480.0, 270.0])
            .with_icon(Arc::new(generate_app_icon()));
        if let Some([px, py]) = self.video_window_pos {
            builder = builder.with_position([px, py]);
        }
        if self.video_window_fullscreen {
            builder = builder.with_fullscreen(true);
        }

        let mut manually_closed = false;
        let mut toggled_fullscreen = false;
        let mut geom_changed = false;

        self.video_window_open = true;
        ctx.show_viewport_immediate(video_vp_id, builder, |video_ctx, _class| {
            // Forward all stage shortcuts (Space, Esc/F12 Panic, H Hold, M Mute, Left/Right)
            // even while the overlay video window has focus!
            self.handle_shortcuts(video_ctx, transport_state);

            let (close_req, f11_pressed, outer_rect, inner_rect, is_fs) = video_ctx.input(|i| {
                (
                    i.viewport().close_requested(),
                    i.key_pressed(egui::Key::F11),
                    i.viewport().outer_rect,
                    i.viewport().inner_rect,
                    i.viewport().fullscreen.unwrap_or(self.video_window_fullscreen),
                )
            });

            if close_req {
                manually_closed = true;
            }
            if f11_pressed {
                self.video_window_fullscreen = !is_fs;
                toggled_fullscreen = true;
                video_ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                    self.video_window_fullscreen,
                ));
            }
            if !is_fs {
                if let Some(or) = outer_rect {
                    let pos = [or.min.x, or.min.y];
                    if self.video_window_pos != Some(pos) {
                        self.video_window_pos = Some(pos);
                        geom_changed = true;
                    }
                }
                if let Some(ir) = inner_rect {
                    let sz = [ir.width().max(480.0), ir.height().max(270.0)];
                    if self.video_window_size != Some(sz) {
                        self.video_window_size = Some(sz);
                        geom_changed = true;
                    }
                }
            }

            let vid_err = self.video_player.last_error();

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(Color32::BLACK))
                .show(video_ctx, |ui| {
                    let avail = ui.available_size();
                    if let Some(tex) = &self.video_texture {
                        let tex_size = tex.size_vec2();
                        let aspect = (tex_size.x / tex_size.y.max(1.0)).max(0.1);
                        let fit_w = avail.x.min(avail.y * aspect);
                        let fit_h = fit_w / aspect;
                        let draw_size = Vec2::new(fit_w.max(1.0), fit_h.max(1.0));
                        let rect = egui::Rect::from_center_size(
                            ui.max_rect().center(),
                            draw_size,
                        );
                        ui.put(
                            rect,
                            egui::Image::from_texture((tex.id(), draw_size)),
                        );
                    } else if let Some(err) = vid_err {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}\n{err}",
                                    t.video_unavailable_prefix
                                ))
                                .size(15.0)
                                .color(Color32::from_rgb(245, 190, 90)),
                            );
                        });
                    } else {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new(&video_title)
                                    .strong()
                                    .size(22.0)
                                    .color(Color32::from_gray(200)),
                            );
                        });
                    }

                    // Subtle bottom hint bar visible only when pointer hovers over the video window.
                    if ui.rect_contains_pointer(ui.max_rect()) {
                        let bar_h = 26.0;
                        let bar_rect = egui::Rect::from_min_max(
                            egui::pos2(ui.max_rect().min.x, ui.max_rect().max.y - bar_h),
                            ui.max_rect().max,
                        );
                        ui.painter().rect_filled(
                            bar_rect,
                            0.0,
                            Color32::from_rgba_unmultiplied(0, 0, 0, 175),
                        );
                        ui.painter().text(
                            bar_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            t.video_hover_hint,
                            egui::FontId::proportional(12.0),
                            Color32::from_gray(215),
                        );
                    }
                });
        });

        if toggled_fullscreen {
            self.persist_config();
        }
        if manually_closed {
            // Closing the video window manually NEVER stops the audio in the PA!
            self.video_dismissed_entry_id = Some(cur_eid);
            self.video_window_open = false;
            self.video_texture = None;
            self.video_player.close();
            if geom_changed {
                self.persist_config();
            }
        }
    }
}

impl Drop for LiveAudioApp {
    fn drop(&mut self) {
        self.video_player.close();
        self.persist_config();
        set_show_awake_guard(false);
    }
}

fn format_mm_ss(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins:02}:{secs:02}")
}

impl eframe::App for LiveAudioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_ipc(ctx);
        self.poll_decoder();
        self.poll_pitch();
        self.poll_tts();

        // Keep 60 FPS meter & clock refresh while audio engine is alive.
        ctx.request_repaint_after(Duration::from_millis(16));

        let snap = self.engine.as_ref().map(|e| e.telemetry());
        if let Some(eng) = &mut self.engine {
            eng.drain_recycled();
            if let Some(err) = eng.last_stream_error() {
                self.last_error = Some(err);
            }
        }

        let transport_state = snap
            .map(|s| s.transport_state)
            .unwrap_or(TransportState::Stopped);
        let is_playing = transport_state != TransportState::Stopped;
        self.poll_segue_gap(is_playing);

        // Detect natural end-of-track event for StopAtEnd / Segue / Inter-Song Gap / ESPERAR Hold.
        if let Some(s) = snap {
            if s.track_finished_seq != self.last_finished_seq {
                self.last_finished_seq = s.track_finished_seq;
                let action = self.queue.on_track_finished();
                match action {
                    QueueAction::LoadAndPlay(next_idx) if self.inter_song_gap_sec > 0.01 => {
                        let entry_id = self.queue.entries.get(next_idx).map(|e| e.id);
                        self.execute_queue_action(QueueAction::LoadArmed(next_idx));
                        if let Some(eid) = entry_id {
                            self.pending_segue_gap = Some(PendingSegueGap {
                                entry_id: eid,
                                fire_at: Instant::now()
                                    + Duration::from_secs_f32(
                                        self.inter_song_gap_sec.clamp(0.0, 30.0),
                                    ),
                            });
                        }
                    }
                    QueueAction::LoadAndPlay(next_idx) => {
                        // If transitioning immediately between two MP4s with video enabled,
                        // keep the video window alive across the 1-frame handoff (zero flicker!).
                        let next_has_video = self
                            .queue
                            .entries
                            .get(next_idx)
                            .is_some_and(|e| e.effective_video_window(self.show_video_window));
                        if next_has_video && self.video_window_open {
                            self.video_segue_keep_alive_until =
                                Some(Instant::now() + Duration::from_millis(700));
                        }
                        self.execute_queue_action(QueueAction::LoadAndPlay(next_idx));
                    }
                    other => self.execute_queue_action(other),
                }
            }
        }

        self.handle_shortcuts(ctx, transport_state);

        // Drag & drop of 1 or more files anywhere on the window (RF-01 + RN-02).
        let dropped_paths: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped_paths.is_empty() {
            self.handle_incoming_files(dropped_paths);
        }

        // Auto-advance setlist scroll to keep the currently executing/armed song at the TOP
        // of the viewport whenever the active song changes (without removing played tracks).
        let cur_entry_id = self.queue.current_entry().map(|e| e.id);
        if cur_entry_id != self.last_tracked_current_id {
            self.last_tracked_current_id = cur_entry_id;
            if let Some(cur_idx) = self.queue.current_index {
                self.scroll_request = Some(SetlistScrollRequest::PinTop(cur_idx));
                if self.selected_list_index == Some(cur_idx) {
                    self.selected_list_index = None;
                }
            }
        }

        // Resolve active theme palette (automatically reacts to Windows Light/Dark changes in System mode).
        let palette = StagePalette::for_theme(ctx.theme());

        // M3 #3 & #4: Clean 50/50 2-column stage grid (Left = Execution, Right = Setlist)!
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(palette.window_bg)
                    .inner_margin(egui::Margin::same(10)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                ui.columns(2, |cols| {
                    self.render_left_execution_column(
                        &mut cols[0],
                        &palette,
                        snap,
                        transport_state,
                        is_playing,
                    );
                    self.render_right_setlist_column(&mut cols[1], &palette, is_playing);
                });
            });

        // Settings modal dialog (Theme & Language).
        self.render_settings_dialog(ctx, &palette);

        // Secondary overlay video window for .mp4 lyric playback (synced to WASAPI master clock).
        self.update_and_render_video_window(ctx, snap, transport_state, is_playing);
    }
}

fn main() -> eframe::Result<()> {
    let cli_files = ipc::collect_cli_file_args();

    // Enforce Single-Instance (Singleton) before creating any window or audio device.
    let (guard, ipc_rx, wakeup_tx) = match ipc::acquire_or_forward(&cli_files) {
        InstanceRole::ForwardedToExisting => return Ok(()),
        InstanceRole::Primary {
            guard,
            rx,
            wakeup_tx,
        } => (guard, rx, wakeup_tx),
    };

    let initial_cfg = AppConfig::load();
    let initial_title = strings(initial_cfg.language).app_window_title;

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(initial_title)
            .with_inner_size([1240.0, 680.0])
            .with_min_inner_size([980.0, 560.0])
            .with_icon(Arc::new(generate_app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "LiveAudio",
        options,
        Box::new(move |cc| {
            theme::install_visuals(&cc.egui_ctx);
            let app = LiveAudioApp::new(guard, ipc_rx, cli_files);
            theme::apply_theme(&cc.egui_ctx, app.theme);
            let ctx_for_ipc = cc.egui_ctx.clone();
            let _ = wakeup_tx.send(Box::new(move || {
                ctx_for_ipc.request_repaint();
            }));
            Ok(Box::new(app))
        }),
    )
}
