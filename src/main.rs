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
mod ipc;
mod setlist;
mod ui_widgets;

use crate::audio::engine::{list_output_devices, set_show_awake_guard, AudioEngine};
use crate::audio::{
    db_to_linear, AudioCommand, DecodedTrack, OutputDeviceInfo, TestToneChannel, TransportState,
    WasapiMode,
};
use crate::config::AppConfig;
use crate::ipc::{InstanceRole, IpcEvent, SingleInstanceGuard};
use crate::setlist::{EndBehavior, QueueAction, ShowQueue};
use crate::ui_widgets::{
    draw_seek_scrubber, draw_vu_meter, generate_app_icon, paint_icon, vector_icon_button,
    vector_text_button, IconKind,
};
use eframe::egui::{self, Color32, RichText, Vec2};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_DECODED_CACHE: usize = 4;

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

struct LiveAudioApp {
    _single_instance_guard: SingleInstanceGuard,
    ipc_rx: Receiver<IpcEvent>,

    devices: Vec<OutputDeviceInfo>,
    selected_device_id: Option<String>,
    selected_mode: WasapiMode,
    engine: Option<AudioEngine>,
    engine_status_msg: String,
    show_soundcheck_panel: bool,
    stage_locked: bool,

    queue: ShowQueue,
    setlist_search: String,
    focus_search_requested: bool,
    last_setlist_path: Option<PathBuf>,
    decoded_cache: HashMap<PathBuf, Arc<DecodedTrack>>,
    cache_order: VecDeque<PathBuf>,
    decoding_entry_ids: Vec<u64>,
    last_finished_seq: u64,
    scrub_preview: Option<f32>,

    decode_tx: Sender<DecodeRequest>,
    decode_rx: Receiver<DecodeResponse>,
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
            stage_locked: false,
            queue,
            setlist_search: String::new(),
            focus_search_requested: false,
            last_setlist_path: saved_cfg.last_setlist_path,
            decoded_cache: HashMap::new(),
            cache_order: VecDeque::new(),
            decoding_entry_ids: Vec::new(),
            last_finished_seq: 0,
            scrub_preview: None,
            decode_tx,
            decode_rx,
            last_error: None,
            gain_l_db: saved_cfg.gain_l_db,
            gain_r_db: saved_cfg.gain_r_db,
            mute_l: false,
            mute_r: false,
            test_tone: TestToneChannel::Off,
            last_trigger_at: Instant::now() - Duration::from_secs(1),
        };

        app.restart_engine();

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
                }

                if let Some(cur_idx) = self.queue.current_index {
                    self.execute_queue_action(QueueAction::LoadArmed(cur_idx));
                }
            }
            Err(err) => {
                self.engine_status_msg = "Engine de áudio inativa".to_string();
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
                    "Pare a música atual antes de substituir o setlist completo.".to_string(),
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
                self.scrub_preview = None;
                self.dispatch_entry_load(idx, DecodePurpose::PlayNow);
                self.preload_upcoming_after(idx);
            }
            QueueAction::LoadArmed(idx) => {
                self.scrub_preview = None;
                self.dispatch_entry_load(idx, DecodePurpose::ArmOnly);
                self.preload_upcoming_after(idx);
            }
            QueueAction::PreloadNext(idx) => {
                self.dispatch_entry_load(idx, DecodePurpose::PreloadOnly);
            }
        }
    }

    fn preload_upcoming_after(&mut self, idx: usize) {
        let next_idx = idx + 1;
        if next_idx < self.queue.entries.len() {
            self.dispatch_entry_load(next_idx, DecodePurpose::PreloadOnly);
        }
    }

    fn dispatch_entry_load(&mut self, idx: usize, purpose: DecodePurpose) {
        let Some(entry) = self.queue.entries.get(idx) else {
            return;
        };
        let entry_id = entry.id;
        let path = entry.path.clone();
        let trim_r_linear = db_to_linear(entry.trim_r_db);

        // Fast path: already pre-decoded in RAM cache (< 1 ms instant trigger!).
        if let Some(cached) = self.decoded_cache.get(&path).cloned() {
            if let Some(e) = self.queue.entries.get_mut(idx) {
                e.metadata = Some(cached.metadata.clone());
                e.missing_on_disk = false;
            }
            match purpose {
                DecodePurpose::PlayNow => {
                    self.test_tone = TestToneChannel::Off;
                    if let Some(eng) = &mut self.engine {
                        eng.send(AudioCommand::LoadAndPlay {
                            track: cached,
                            trim_r_linear,
                        });
                    }
                }
                DecodePurpose::ArmOnly => {
                    if let Some(eng) = &mut self.engine {
                        eng.send(AudioCommand::LoadActiveTrack {
                            track: cached,
                            trim_r_linear,
                        });
                    }
                }
                DecodePurpose::PreloadOnly => {}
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
                    let mut is_still_current = false;

                    for (i, entry) in self.queue.entries.iter_mut().enumerate() {
                        if entry.id == resp.entry_id || entry.path == resp.path {
                            entry.metadata = Some(meta.clone());
                            entry.missing_on_disk = false;
                            if self.queue.current_index == Some(i) {
                                is_still_current = true;
                                matched_trim_db = entry.trim_r_db;
                            }
                        }
                    }

                    self.store_in_cache(resp.path.clone(), Arc::clone(&track));

                    if is_still_current {
                        let trim_r_linear = db_to_linear(matched_trim_db);
                        match resp.purpose {
                            DecodePurpose::PlayNow => {
                                self.test_tone = TestToneChannel::Off;
                                if let Some(eng) = &mut self.engine {
                                    eng.send(AudioCommand::LoadAndPlay {
                                        track,
                                        trim_r_linear,
                                    });
                                }
                            }
                            DecodePurpose::ArmOnly => {
                                if let Some(eng) = &mut self.engine {
                                    eng.send(AudioCommand::LoadActiveTrack {
                                        track,
                                        trim_r_linear,
                                    });
                                }
                            }
                            DecodePurpose::PreloadOnly => {}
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
            self.queue.waiting_for_resume = false;
            if let Some(eng) = &mut self.engine {
                // If user already scrubbed to a specific position on the armed track, play from there!
                let snap = eng.telemetry();
                if snap.total_frames > 0 && snap.position_frames > 0 && snap.position_frames < snap.total_frames {
                    self.test_tone = TestToneChannel::Off;
                    eng.send(AudioCommand::Play);
                    return;
                }
            }
            if let Some(cur_idx) = self.queue.current_index {
                self.execute_queue_action(QueueAction::LoadAndPlay(cur_idx));
            }
        } else if let Some(eng) = &mut self.engine {
            eng.send(AudioCommand::Stop);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, state: TransportState) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut play_stop = false;
        let mut panic = false;
        let mut toggle_hold = false;
        let mut next = false;
        let mut prev = false;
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
            } else if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowDown) {
                next = true;
            } else if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowUp) {
                prev = true;
            } else if i.key_pressed(egui::Key::M) {
                if i.modifiers.shift {
                    toggle_mute_r = true;
                } else {
                    toggle_mute_l = true;
                }
            }
        });

        let is_playing = state != TransportState::Stopped;

        if panic {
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
            let action = self.queue.step_next(is_playing);
            self.execute_queue_action(action);
        } else if prev && self.debounce_ok() {
            let action = self.queue.step_prev(is_playing);
            self.execute_queue_action(action);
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
        snap: Option<crate::audio::TelemetrySnapshot>,
        transport_state: TransportState,
        is_playing: bool,
    ) {
        // 1. Header + Stage Lock + Telemetry
        ui.horizontal_wrapped(|ui| {
            ui.heading(RichText::new("LIVEAUDIO").strong().color(Color32::WHITE));

            let lock_btn = vector_text_button(
                ui,
                if self.stage_locked {
                    IconKind::Lock
                } else {
                    IconKind::Unlock
                },
                if self.stage_locked { "Palco Travado" } else { "Travar Palco" },
                Vec2::new(118.0, 30.0),
                if self.stage_locked {
                    Color32::from_rgb(175, 115, 28)
                } else {
                    Color32::from_rgb(46, 50, 60)
                },
                Color32::WHITE,
                true,
            );
            if lock_btn.clicked() {
                self.stage_locked = !self.stage_locked;
            }

            if ui
                .add(
                    egui::Button::new(if self.show_soundcheck_panel {
                        "Ocultar Saída"
                    } else {
                        "Saída / Soundcheck"
                    })
                    .min_size(Vec2::new(105.0, 30.0)),
                )
                .clicked()
            {
                self.show_soundcheck_panel = !self.show_soundcheck_panel;
                self.persist_config();
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(&self.engine_status_msg)
                    .size(11.5)
                    .color(Color32::from_gray(170)),
            );
            if let Some(s) = snap {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Reset").clicked() {
                        if let Some(eng) = &self.engine {
                            eng.reset_telemetry();
                        }
                    }
                    let xrun_color = if s.underrun_count == 0 {
                        Color32::from_rgb(70, 210, 120)
                    } else {
                        Color32::from_rgb(245, 70, 70)
                    };
                    ui.label(
                        RichText::new(format!("XRUN: {}", s.underrun_count))
                            .strong()
                            .size(12.0)
                            .color(xrun_color),
                    );
                    ui.label(
                        RichText::new(format!(
                            "CPU: {:.1}% (pico {:.1}%)",
                            s.callback_load_pct, s.max_callback_load_pct
                        ))
                        .monospace()
                        .size(12.0),
                    );
                });
            }
        });

        if let Some(err) = &self.last_error {
            egui::Frame::NONE
                .fill(Color32::from_rgb(90, 32, 32))
                .corner_radius(6.0)
                .inner_margin(6.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(err)
                            .size(12.5)
                            .color(Color32::from_rgb(255, 215, 215)),
                    );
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
                        .unwrap_or_else(|| "Dispositivo Padrão".to_string());

                    ui.add_enabled_ui(!self.stage_locked, |ui| {
                        egui::ComboBox::from_id_salt("output_device_combo")
                            .width(230.0)
                            .selected_text(&current_name)
                            .show_ui(ui, |ui| {
                                for dev in &self.devices {
                                    let label = if dev.is_default {
                                        format!("{} (Padrão)", dev.name)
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
                            .add(egui::Button::new("Aplicar").min_size(Vec2::new(68.0, 28.0)))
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

                    let btn_l = egui::Button::new(
                        RichText::new(if l_active {
                            "PARAR L (CLICK)"
                        } else {
                            "TESTAR L (CLICK)"
                        })
                        .strong(),
                    )
                    .min_size(Vec2::new(half_w, 36.0))
                    .fill(if l_active {
                        Color32::from_rgb(35, 130, 210)
                    } else {
                        Color32::from_rgb(42, 48, 58)
                    });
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

                    let btn_r = egui::Button::new(
                        RichText::new(if r_active {
                            "PARAR R (VS)"
                        } else {
                            "TESTAR R (VS)"
                        })
                        .strong(),
                    )
                    .min_size(Vec2::new(half_w, 36.0))
                    .fill(if r_active {
                        Color32::from_rgb(40, 165, 95)
                    } else {
                        Color32::from_rgb(42, 48, 58)
                    });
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
                .unwrap_or_else(|| "Nenhuma música na lista".to_string());
            let next_title = self
                .queue
                .next_entry()
                .map(|e| e.title.clone())
                .unwrap_or_else(|| "Fim do setlist".to_string());

            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let status_badge = if self.queue.waiting_for_resume && !is_playing {
                        ("⏸ AGUARDANDO FALA", Color32::from_rgb(245, 190, 55))
                    } else {
                        match transport_state {
                            TransportState::Playing => ("▶ TOCANDO", Color32::from_rgb(65, 220, 125)),
                            TransportState::FadingOut => ("↘ FADE OUT", Color32::from_rgb(245, 165, 50)),
                            TransportState::Stopped => ("■ PARADO", Color32::from_gray(165)),
                        }
                    };
                    ui.label(
                        RichText::new(status_badge.0)
                            .strong()
                            .size(14.0)
                            .color(status_badge.1),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let rem_color = if total > 0.0
                            && remaining <= 15.0
                            && transport_state == TransportState::Playing
                        {
                            Color32::from_rgb(245, 185, 50)
                        } else {
                            Color32::WHITE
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
                                .color(Color32::from_gray(180)),
                        );
                    });
                });

                ui.label(
                    RichText::new(&cur_title)
                        .strong()
                        .size(22.0)
                        .color(Color32::WHITE),
                );

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("⏭ PRÓXIMA: {next_title}"))
                            .strong()
                            .size(14.0)
                            .color(Color32::from_rgb(120, 195, 255)),
                    );
                    if self.queue.hold_auto_advance {
                        let hold_txt = if self.queue.waiting_for_resume {
                            "  [EM ESPERA — clique em RETOMAR ▶ para disparar]"
                        } else {
                            "  [ESPERA ARMADA — vai pausar ao fim desta faixa]"
                        };
                        ui.label(
                            RichText::new(hold_txt)
                                .strong()
                                .size(12.5)
                                .color(Color32::from_rgb(250, 195, 65)),
                        );
                    }
                    if !self.decoding_entry_ids.is_empty() {
                        ui.label(
                            RichText::new("  ⏳ Decodificando...")
                                .italics()
                                .size(12.5)
                                .color(Color32::from_rgb(245, 200, 90)),
                        );
                    }
                });

                ui.add_space(4.0);

                // M3 #1: Clickable & draggable seek scrubber!
                let can_seek = s.total_frames > 0;
                if let Some(norm) =
                    draw_seek_scrubber(ui, progress, can_seek, &mut self.scrub_preview)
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
                            egui::Button::new(RichText::new("⏮ ANT").strong().size(15.0))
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
                                RichText::new("▶ PLAY")
                                    .strong()
                                    .size(17.0)
                                    .color(Color32::WHITE),
                            )
                            .min_size(Vec2::new(w1, 52.0))
                            .fill(Color32::from_rgb(32, 148, 78)),
                        )
                        .clicked()
                    {
                        self.trigger_play_or_stop(transport_state);
                    }

                    let w2 = cols[2].available_width();
                    if cols[2]
                        .add_enabled(
                            is_playing,
                            egui::Button::new(RichText::new("■ STOP").strong().size(17.0))
                                .min_size(Vec2::new(w2, 52.0))
                                .fill(Color32::from_rgb(70, 76, 90)),
                        )
                        .clicked()
                        && self.debounce_ok()
                    {
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::Stop);
                        }
                    }

                    let can_next = self.queue.next_index().is_some();
                    let w3 = cols[3].available_width();
                    if cols[3]
                        .add_enabled(
                            can_next,
                            egui::Button::new(RichText::new("⏭ PRÓX").strong().size(15.0))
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
                        RichText::new("⚠ PANIC STOP [Esc]")
                            .strong()
                            .size(16.0)
                            .color(Color32::WHITE),
                    )
                    .min_size(Vec2::new(w0, 54.0))
                    .fill(Color32::from_rgb(195, 35, 35));
                    if cols[0].add(panic_btn).clicked() {
                        self.test_tone = TestToneChannel::Off;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::PanicStop);
                        }
                    }

                    // M3 #2: ESPERAR / ▶ RETOMAR (pauses auto-advance for singer talk, then resumes!)
                    let w1 = cols[1].available_width();
                    let (hold_icon, hold_label, hold_fill) = if self.queue.waiting_for_resume
                        && !is_playing
                    {
                        (
                            IconKind::ResumePlay,
                            "RETOMAR FILA [H]",
                            Color32::from_rgb(35, 165, 90),
                        )
                    } else if self.queue.hold_auto_advance {
                        (
                            IconKind::HoldPause,
                            "ESPERANDO FIM [H]",
                            Color32::from_rgb(205, 130, 22),
                        )
                    } else {
                        (
                            IconKind::HoldPause,
                            "ESPERAR / ▶ [H]",
                            Color32::from_rgb(56, 66, 84),
                        )
                    };

                    if vector_text_button(
                        &mut cols[1],
                        hold_icon,
                        hold_label,
                        Vec2::new(w1, 54.0),
                        hold_fill,
                        Color32::WHITE,
                        true,
                    )
                    .on_hover_text(
                        "Pausa o disparo automático ao fim da faixa atual (para o cantor falar). Clique novamente para retomar a sequência.",
                    )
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
                    "CANAL L — CLICK / GUIA (IEM)",
                    s.peak_l,
                    s.clip_l,
                    Color32::from_rgb(55, 165, 245),
                );
                ui.horizontal(|ui| {
                    let mute_btn = egui::Button::new(
                        RichText::new(if self.mute_l { "MUTADO [M]" } else { "MUTE L [M]" })
                            .strong(),
                    )
                    .min_size(Vec2::new(125.0, 40.0))
                    .fill(if self.mute_l {
                        Color32::from_rgb(200, 55, 55)
                    } else {
                        Color32::from_rgb(48, 54, 66)
                    });
                    if ui.add(mute_btn).clicked() {
                        self.mute_l = !self.mute_l;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetMuteL(self.mute_l));
                        }
                    }
                    let slider = ui.add(
                        egui::Slider::new(&mut self.gain_l_db, -36.0..=6.0)
                            .suffix(" dB")
                            .text("Vol L"),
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
                    "CANAL R — VS MONO (PA / Limiter -1dB)",
                    s.peak_r,
                    s.clip_r,
                    Color32::from_rgb(55, 200, 115),
                );
                ui.horizontal(|ui| {
                    let mute_btn = egui::Button::new(
                        RichText::new(if self.mute_r {
                            "MUTADO [Shift+M]"
                        } else {
                            "MUTE R [Shift+M]"
                        })
                        .strong(),
                    )
                    .min_size(Vec2::new(140.0, 40.0))
                    .fill(if self.mute_r {
                        Color32::from_rgb(200, 55, 55)
                    } else {
                        Color32::from_rgb(48, 54, 66)
                    });
                    if ui.add(mute_btn).clicked() {
                        self.mute_r = !self.mute_r;
                        if let Some(eng) = &mut self.engine {
                            eng.send(AudioCommand::SetMuteR(self.mute_r));
                        }
                    }
                    let slider = ui.add(
                        egui::Slider::new(&mut self.gain_r_db, -36.0..=6.0)
                            .suffix(" dB")
                            .text("Vol R"),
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
            });
        }
    }

    /// Right Half (50%): Execution List / Setlist Panel with crisp vector icons (M3 #4).
    fn render_right_setlist_column(&mut self, ui: &mut egui::Ui, is_playing: bool) {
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
                let heading_text = if is_filtered {
                    format!(
                        "Lista de Execução ({matching_count} de {} música(s))",
                        self.queue.entries.len()
                    )
                } else {
                    format!(
                        "Lista de Execução ({} música(s))",
                        self.queue.entries.len()
                    )
                };
                ui.heading(
                    RichText::new(heading_text)
                        .strong()
                        .size(18.0)
                        .color(Color32::WHITE),
                );
            });

            // Toolbar with crisp Painter-drawn vector icons!
            ui.horizontal_wrapped(|ui| {
                if vector_text_button(
                    ui,
                    IconKind::Plus,
                    "Adicionar",
                    Vec2::new(112.0, 38.0),
                    Color32::from_rgb(38, 108, 180),
                    Color32::WHITE,
                    true,
                )
                .clicked()
                {
                    if let Some(files) = rfd::FileDialog::new()
                        .add_filter("Áudio VS", &["wav", "flac", "mp3", "wma", "m4a", "ogg"])
                        .pick_files()
                    {
                        self.handle_incoming_files(files);
                    }
                }

                if vector_text_button(
                    ui,
                    IconKind::FolderOpen,
                    "Abrir Setlist",
                    Vec2::new(124.0, 38.0),
                    Color32::from_rgb(52, 58, 70),
                    Color32::WHITE,
                    !self.stage_locked && !is_playing,
                )
                .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Setlist LiveAudio", &["json"])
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
                    IconKind::Save,
                    "Salvar",
                    Vec2::new(94.0, 38.0),
                    Color32::from_rgb(52, 58, 70),
                    Color32::WHITE,
                    !self.queue.entries.is_empty(),
                )
                .clicked()
                {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("setlist_show.json")
                        .add_filter("Setlist LiveAudio", &["json"])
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

            // Global End-Behavior Toggle
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Padrão ao fim:").size(12.5).color(Color32::from_gray(180)));
                let prev_behavior = self.queue.default_end_behavior;
                ui.selectable_value(
                    &mut self.queue.default_end_behavior,
                    EndBehavior::StopAtEnd,
                    "Pausar (Stop at End)",
                );
                ui.selectable_value(
                    &mut self.queue.default_end_behavior,
                    EndBehavior::Segue,
                    "Auto-Próxima (Segue)",
                );
                if self.queue.default_end_behavior != prev_behavior {
                    self.persist_config();
                }
            });

            ui.label(
                RichText::new(
                    "Parado: clicar já toca | Tocando: clicar coloca como PRÓXIMA sem interromper.",
                )
                .size(11.5)
                .color(Color32::from_gray(145)),
            );

            // Textual search bar (accent-insensitive, case-insensitive, multi-token, Ctrl+F)
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::new(22.0, 32.0), egui::Sense::hover());
                paint_icon(
                    ui.painter(),
                    icon_rect.shrink(3.0),
                    IconKind::Search,
                    if is_filtered {
                        Color32::from_rgb(75, 190, 255)
                    } else {
                        Color32::from_gray(160)
                    },
                );

                let clear_reserved = if self.setlist_search.is_empty() { 8.0 } else { 44.0 };
                let input_w = (ui.available_width() - clear_reserved).max(120.0);
                let search_resp = ui.add_sized(
                    Vec2::new(input_w, 32.0),
                    egui::TextEdit::singleline(&mut self.setlist_search)
                        .hint_text("Buscar música no setlist... [Ctrl+F]"),
                );

                if self.focus_search_requested {
                    search_resp.request_focus();
                    self.focus_search_requested = false;
                }
                if search_resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.setlist_search.clear();
                    search_resp.surrender_focus();
                }

                if !self.setlist_search.is_empty()
                    && vector_icon_button(
                        ui,
                        IconKind::TrashX,
                        Vec2::new(32.0, 32.0),
                        Color32::from_rgb(70, 56, 62),
                        Color32::WHITE,
                        true,
                        "Limpar busca [Esc]",
                    )
                    .clicked()
                {
                    self.setlist_search.clear();
                }
            });

            ui.separator();

            let mut clicked_row: Option<usize> = None;
            let mut cycle_behavior_idx: Option<usize> = None;
            let mut move_up_idx: Option<usize> = None;
            let mut move_down_idx: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let mut updated_active_trim_db: Option<f32> = None;

            let current_idx = self.queue.current_index;
            let next_idx = self.queue.next_index();
            let total_rows = self.queue.entries.len();
            let default_end = self.queue.default_end_behavior;

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.queue.entries.is_empty() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("Lista vazia")
                                    .strong()
                                    .size(18.0)
                                    .color(Color32::from_gray(160)),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(
                                    "Clique em '+ Adicionar', arraste arquivos WAV/FLAC/MP3/WMA aqui\nou dê duplo clique em um arquivo no Explorer.",
                                )
                                .size(13.5)
                                .color(Color32::from_gray(135)),
                            );
                        });
                        return;
                    }

                    if is_filtered && matching_count == 0 {
                        ui.add_space(32.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Nenhuma música encontrada para \"{}\"",
                                    self.setlist_search.trim()
                                ))
                                .strong()
                                .size(15.5)
                                .color(Color32::from_gray(175)),
                            );
                            ui.add_space(8.0);
                            if ui
                                .add(
                                    egui::Button::new("Limpar busca")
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
                        let is_loading = self.decoding_entry_ids.contains(&entry.id);
                        let is_cached = self.decoded_cache.contains_key(&entry.path);

                        let row_fill = if is_cur && is_playing {
                            Color32::from_rgb(24, 72, 44)
                        } else if is_cur {
                            Color32::from_rgb(38, 54, 76)
                        } else if is_next {
                            Color32::from_rgb(34, 44, 60)
                        } else {
                            Color32::from_rgb(28, 30, 36)
                        };

                        egui::Frame::NONE
                            .fill(row_fill)
                            .corner_radius(6.0)
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                // Top line of song card: Play/Select title button + vector action buttons
                                ui.horizontal(|ui| {
                                    let badge = if entry.missing_on_disk {
                                        ("AUSENTE", Color32::from_rgb(245, 85, 85))
                                    } else if is_loading {
                                        ("LENDO...", Color32::from_rgb(245, 200, 80))
                                    } else if is_cur && is_playing {
                                        ("TOCANDO", Color32::from_rgb(75, 230, 135))
                                    } else if is_cur {
                                        ("ARMADA", Color32::from_rgb(130, 200, 255))
                                    } else if is_next {
                                        ("PRÓXIMA", Color32::from_rgb(245, 195, 70))
                                    } else {
                                        ("FILA", Color32::from_gray(140))
                                    };

                                    let title_btn = egui::Button::new(
                                        RichText::new(format!("{:02}. {}", idx + 1, entry.title))
                                            .strong()
                                            .size(15.5)
                                            .color(Color32::WHITE),
                                    )
                                    .frame(false)
                                    .min_size(Vec2::new(140.0, 34.0));

                                    if ui
                                        .add(title_btn)
                                        .on_hover_text(if is_playing {
                                            "Clique para colocar como PRÓXIMA na fila (sem interromper)"
                                        } else {
                                            "Clique para tocar imediatamente"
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
                                                IconKind::TrashX,
                                                Vec2::new(32.0, 32.0),
                                                Color32::from_rgb(115, 42, 42),
                                                Color32::WHITE,
                                                can_remove,
                                                "Remover da lista",
                                            )
                                            .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }

                                            if vector_icon_button(
                                                ui,
                                                IconKind::ArrowDown,
                                                Vec2::new(32.0, 32.0),
                                                Color32::from_rgb(50, 56, 68),
                                                Color32::WHITE,
                                                can_edit && !is_filtered && idx + 1 < total_rows,
                                                if is_filtered {
                                                    "Limpe a busca para reordenar"
                                                } else {
                                                    "Descer na lista"
                                                },
                                            )
                                            .clicked()
                                            {
                                                move_down_idx = Some(idx);
                                            }

                                            if vector_icon_button(
                                                ui,
                                                IconKind::ArrowUp,
                                                Vec2::new(32.0, 32.0),
                                                Color32::from_rgb(50, 56, 68),
                                                Color32::WHITE,
                                                can_edit && !is_filtered && idx > 0,
                                                if is_filtered {
                                                    "Limpe a busca para reordenar"
                                                } else {
                                                    "Subir na lista"
                                                },
                                            )
                                            .clicked()
                                            {
                                                move_up_idx = Some(idx);
                                            }

                                            // Per-song Stop vs Segue vector icon toggle!
                                            let eff = entry.end_behavior.unwrap_or(default_end);
                                            let is_override = entry.end_behavior.is_some();
                                            let (beh_icon, beh_fill, beh_tip) = match eff {
                                                EndBehavior::Segue => (
                                                    IconKind::SegueLoop,
                                                    if is_override {
                                                        Color32::from_rgb(35, 130, 88)
                                                    } else {
                                                        Color32::from_rgb(42, 74, 62)
                                                    },
                                                    "Fim da faixa: Auto-Próxima (clique para alternar)",
                                                ),
                                                EndBehavior::StopAtEnd => (
                                                    IconKind::StopEnd,
                                                    if is_override {
                                                        Color32::from_rgb(135, 92, 34)
                                                    } else {
                                                        Color32::from_rgb(50, 56, 68)
                                                    },
                                                    "Fim da faixa: Pausar ao Fim (clique para alternar)",
                                                ),
                                            };
                                            if vector_icon_button(
                                                ui,
                                                beh_icon,
                                                Vec2::new(32.0, 32.0),
                                                beh_fill,
                                                Color32::WHITE,
                                                can_edit,
                                                beh_tip,
                                            )
                                            .clicked()
                                            {
                                                cycle_behavior_idx = Some(idx);
                                            }
                                        },
                                    );
                                });

                                // Second compact line: metadata badge + per-song VS (R) trim
                                ui.horizontal(|ui| {
                                    if let Some(meta) = &entry.metadata {
                                        let dur = format_mm_ss(meta.duration_sec);
                                        let tag = if meta.is_mono_warning {
                                            format!("{dur} | MONO (só R)")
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
                                            Color32::from_rgb(245, 100, 90)
                                        } else if meta.is_lossy {
                                            Color32::from_rgb(235, 195, 85)
                                        } else {
                                            Color32::from_rgb(130, 215, 155)
                                        };
                                        ui.label(RichText::new(tag).size(11.5).color(tag_color));
                                    } else if is_cached {
                                        ui.label(
                                            RichText::new("RAM OK")
                                                .size(11.0)
                                                .color(Color32::from_rgb(120, 210, 140)),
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
                                        },
                                    );
                                });
                            });
                    }
                });

            if let Some(trim_db) = updated_active_trim_db {
                if let Some(eng) = &mut self.engine {
                    eng.send(AudioCommand::SetTrackTrimR(db_to_linear(trim_db)));
                }
            }
            if let Some(idx) = clicked_row {
                if self.debounce_ok() {
                    let action = self.queue.select_or_queue_existing(idx, is_playing);
                    self.execute_queue_action(action);
                }
            }
            if let Some(idx) = cycle_behavior_idx {
                self.queue.cycle_entry_end_behavior(idx);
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
}

impl Drop for LiveAudioApp {
    fn drop(&mut self) {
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

        // Keep 60 FPS meter & clock refresh while audio engine is alive.
        ctx.request_repaint_after(Duration::from_millis(16));

        let snap = self.engine.as_ref().map(|e| e.telemetry());
        if let Some(eng) = &mut self.engine {
            eng.drain_recycled();
            if let Some(err) = eng.last_stream_error() {
                self.last_error = Some(err);
            }
        }

        // Detect natural end-of-track event for StopAtEnd / Segue / ESPERAR Hold.
        if let Some(s) = snap {
            if s.track_finished_seq != self.last_finished_seq {
                self.last_finished_seq = s.track_finished_seq;
                let action = self.queue.on_track_finished();
                self.execute_queue_action(action);
            }
        }

        let transport_state = snap
            .map(|s| s.transport_state)
            .unwrap_or(TransportState::Stopped);
        let is_playing = transport_state != TransportState::Stopped;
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

        // M3 #3 & #4: Clean 50/50 2-column stage grid (Left = Execution, Right = Setlist)!
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            ui.columns(2, |cols| {
                self.render_left_execution_column(&mut cols[0], snap, transport_state, is_playing);
                self.render_right_setlist_column(&mut cols[1], is_playing);
            });
        });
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

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LiveAudio — Player de VS (L = Click | R = VS)")
            .with_inner_size([1240.0, 680.0])
            .with_min_inner_size([980.0, 560.0])
            .with_icon(Arc::new(generate_app_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "LiveAudio",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            let ctx_for_ipc = cc.egui_ctx.clone();
            let _ = wakeup_tx.send(Box::new(move || {
                ctx_for_ipc.request_repaint();
            }));
            Ok(Box::new(LiveAudioApp::new(guard, ipc_rx, cli_files)))
        }),
    )
}
