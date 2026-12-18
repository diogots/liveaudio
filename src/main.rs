#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! LiveAudio — Hard-Real-Time Desktop VS Player (L = Click/Guide, R = VS Mono).
//!
//! Features implemented (M1 + M2):
//! - Windows Single-Instance (Singleton) with local IPC forwarding from Explorer ("Open with").
//! - Execution Queue / Setlist obeying RN-02:
//!     * If STOPPED: opening/adding/clicking a song starts playback immediately.
//!     * If PLAYING: never interrupts current track — queues as Up Next and preloads in RAM.
//! - Native decoding of WAV, FLAC, MP3, M4A, OGG (symphonia) + WMA (Windows Media Foundation).
//! - Hard-real-time WASAPI Exclusive / Shared engine with strict L/R isolation, click-free ramps,
//!   PA safety limiter on R (-1.0 dBFS), Soundcheck Testar L/R, and atomic JSON setlist save/load.

mod audio;
mod decoder;
mod ipc;
mod setlist;

use crate::audio::engine::{list_output_devices, set_show_awake_guard, AudioEngine};
use crate::audio::{
    db_to_linear, linear_to_dbfs, AudioCommand, DecodedTrack, OutputDeviceInfo, TestToneChannel,
    TransportState, WasapiMode,
};
use crate::ipc::{InstanceRole, IpcEvent, SingleInstanceGuard};
use crate::setlist::{EndBehavior, QueueAction, ShowQueue};
use eframe::egui::{self, Color32, RichText, Stroke, Vec2};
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

    queue: ShowQueue,
    decoded_cache: HashMap<PathBuf, Arc<DecodedTrack>>,
    cache_order: VecDeque<PathBuf>,
    decoding_entry_ids: Vec<u64>,
    last_finished_seq: u64,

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

        let devices = list_output_devices().unwrap_or_default();
        let selected_device_id = devices
            .iter()
            .find(|d| d.is_default)
            .or_else(|| devices.first())
            .map(|d| d.id.clone());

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

        let mut app = Self {
            _single_instance_guard: guard,
            ipc_rx,
            devices,
            selected_device_id,
            selected_mode: WasapiMode::Exclusive,
            engine: None,
            engine_status_msg: String::new(),
            show_soundcheck_panel: true,
            queue: ShowQueue::default(),
            decoded_cache: HashMap::new(),
            cache_order: VecDeque::new(),
            decoding_entry_ids: Vec::new(),
            last_finished_seq: 0,
            decode_tx,
            decode_rx,
            last_error: None,
            gain_l_db: 0.0,
            gain_r_db: 0.0,
            mute_l: false,
            mute_r: false,
            test_tone: TestToneChannel::Off,
            last_trigger_at: Instant::now() - Duration::from_secs(1),
        };

        app.restart_engine();

        // Process any files passed via Windows Explorer ("Open with" / double-click) at startup.
        if !initial_cli_files.is_empty() {
            app.handle_incoming_files(initial_cli_files);
        }

        app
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
                self.dispatch_entry_load(idx, DecodePurpose::PlayNow);
                self.preload_upcoming_after(idx);
            }
            QueueAction::LoadArmed(idx) => {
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

        // Background decode path (never blocks UI or audio callback).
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

        // Evict oldest cached tracks beyond MAX_DECODED_CACHE (never evicts active/next).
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
        let mut next = false;
        let mut prev = false;
        let mut toggle_mute_l = false;
        let mut toggle_mute_r = false;

        ctx.input(|i| {
            if i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::F12) {
                panic = true;
            } else if i.key_pressed(egui::Key::Space) {
                play_stop = true;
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

        if panic {
            self.test_tone = TestToneChannel::Off;
            if let Some(eng) = &mut self.engine {
                eng.send(AudioCommand::PanicStop);
            }
        } else if play_stop {
            self.trigger_play_or_stop(state);
        } else if next && self.debounce_ok() {
            let action = self.queue.step_next(state != TransportState::Stopped);
            self.execute_queue_action(action);
        } else if prev && self.debounce_ok() {
            let action = self.queue.step_prev(state != TransportState::Stopped);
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
}

impl Drop for LiveAudioApp {
    fn drop(&mut self) {
        set_show_awake_guard(false);
    }
}

fn format_mm_ss(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let mins = total / 60;
    let secs = total % 60;
    format!("{mins:02}:{secs:02}")
}

fn draw_vu_meter(ui: &mut egui::Ui, label: &str, peak: f32, clipped: bool, accent: Color32) {
    let db = linear_to_dbfs(peak);
    let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0);

    ui.horizontal(|ui| {
        ui.label(RichText::new(label).strong().size(14.0));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let clip_color = if clipped {
                Color32::from_rgb(235, 55, 55)
            } else {
                Color32::from_gray(75)
            };
            ui.label(RichText::new("CLIP").strong().color(clip_color));
            ui.label(RichText::new(format!("{db:5.1} dB")).monospace());
        });
    });

    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 4.0, Color32::from_rgb(28, 30, 36));

    let fill_w = rect.width() * norm;
    let fill_rect = egui::Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
    let bar_color = if db >= -1.0 {
        Color32::from_rgb(235, 64, 52)
    } else if db >= -6.0 {
        Color32::from_rgb(240, 185, 45)
    } else {
        accent
    };
    painter.rect_filled(fill_rect, 4.0, bar_color);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, Color32::from_gray(65)),
        egui::StrokeKind::Inside,
    );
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

        // Detect natural end-of-track event for StopAtEnd vs Segue (RF-08 / RN-05).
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

        // Handle drag & drop of 1 or more files directly onto the window (RF-01 + RN-02).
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

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);

            // 1. Header + Real-Time Telemetry Bar (RF-17)
            ui.horizontal(|ui| {
                ui.heading(RichText::new("LIVEAUDIO").strong().color(Color32::WHITE));
                if ui
                    .button(if self.show_soundcheck_panel {
                        "Ocultar Soundcheck"
                    } else {
                        "Mostrar Soundcheck / Saída"
                    })
                    .clicked()
                {
                    self.show_soundcheck_panel = !self.show_soundcheck_panel;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(s) = snap {
                        if ui.button("Reset Clip/XRUN").clicked() {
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
                                .color(xrun_color),
                        );
                        ui.label(
                            RichText::new(format!(
                                "RT CPU: {:.1}% (pico {:.1}%)",
                                s.callback_load_pct, s.max_callback_load_pct
                            ))
                            .monospace(),
                        );
                    }
                });
            });

            ui.label(
                RichText::new(&self.engine_status_msg)
                    .size(12.0)
                    .color(Color32::from_gray(170)),
            );

            if let Some(err) = &self.last_error {
                egui::Frame::NONE
                    .fill(Color32::from_rgb(90, 32, 32))
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(err).color(Color32::from_rgb(255, 215, 215)));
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
                            .map(|d| d.name.as_str())
                            .unwrap_or("Dispositivo Padrão");

                        egui::ComboBox::from_id_salt("output_device_combo")
                            .width(260.0)
                            .selected_text(current_name)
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
                            "WASAPI Exclusive",
                        );
                        ui.selectable_value(
                            &mut self.selected_mode,
                            WasapiMode::Shared,
                            "WASAPI Shared",
                        );

                        if ui
                            .add(egui::Button::new("Aplicar").min_size(Vec2::new(80.0, 30.0)))
                            .clicked()
                        {
                            self.devices = list_output_devices().unwrap_or_default();
                            self.restart_engine();
                        }

                        ui.separator();

                        let is_stopped = !is_playing;
                        let l_active = self.test_tone == TestToneChannel::LeftClick;
                        let r_active = self.test_tone == TestToneChannel::RightVs;

                        let btn_l = egui::Button::new(
                            RichText::new(if l_active {
                                "PARAR L (CLICK)"
                            } else {
                                "TESTAR L (CLICK)"
                            })
                            .strong(),
                        )
                        .min_size(Vec2::new(150.0, 36.0))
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
                        .min_size(Vec2::new(140.0, 36.0))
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

            // 3. NOW PLAYING + UP NEXT Banner + Transport (RF-07, RF-09, RF-16)
            if let Some(s) = snap {
                let sr = s.sample_rate.max(1) as f64;
                let elapsed = s.position_frames as f64 / sr;
                let total = s.total_frames as f64 / sr;
                let remaining = (total - elapsed).max(0.0);
                let progress = if s.total_frames > 0 {
                    (s.position_frames as f32 / s.total_frames as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };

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
                        let status_badge = match transport_state {
                            TransportState::Playing => ("▶ TOCANDO", Color32::from_rgb(65, 220, 125)),
                            TransportState::FadingOut => ("↘ FADE OUT", Color32::from_rgb(245, 165, 50)),
                            TransportState::Stopped => ("■ PARADO", Color32::from_gray(165)),
                        };
                        ui.label(
                            RichText::new(status_badge.0)
                                .strong()
                                .size(15.0)
                                .color(status_badge.1),
                        );
                        ui.label(
                            RichText::new(&cur_title)
                                .strong()
                                .size(22.0)
                                .color(Color32::WHITE),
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

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("⏭ PRÓXIMA: {next_title}"))
                                .strong()
                                .color(Color32::from_rgb(120, 195, 255)),
                        );
                        if !self.decoding_entry_ids.is_empty() {
                            ui.label(
                                RichText::new("  ⏳ Decodificando em background...")
                                    .italics()
                                    .color(Color32::from_rgb(245, 200, 90)),
                            );
                        }
                    });

                    ui.add(egui::ProgressBar::new(progress).desired_height(16.0));
                    ui.add_space(4.0);

                    // Large Touchscreen Transport Row (>= 54 px height — RF-16)
                    ui.horizontal_wrapped(|ui| {
                        let prev_btn = egui::Button::new(RichText::new("⏮ ANT").strong().size(16.0))
                            .min_size(Vec2::new(95.0, 54.0));
                        let can_prev = self.queue.current_index.map(|i| i > 0).unwrap_or(false);
                        if ui.add_enabled(can_prev, prev_btn).clicked() && self.debounce_ok() {
                            let action = self.queue.step_prev(is_playing);
                            self.execute_queue_action(action);
                        }

                        let can_play = self.queue.current_index.is_some() && !is_playing;
                        let play_btn = egui::Button::new(
                            RichText::new("▶ PLAY [Espaço]")
                                .strong()
                                .size(18.0)
                                .color(Color32::WHITE),
                        )
                        .min_size(Vec2::new(185.0, 54.0))
                        .fill(Color32::from_rgb(32, 148, 78));
                        if ui.add_enabled(can_play, play_btn).clicked() {
                            self.trigger_play_or_stop(transport_state);
                        }

                        let stop_btn = egui::Button::new(RichText::new("■ STOP").strong().size(18.0))
                            .min_size(Vec2::new(125.0, 54.0))
                            .fill(Color32::from_rgb(70, 76, 90));
                        if ui.add_enabled(is_playing, stop_btn).clicked() && self.debounce_ok() {
                            if let Some(eng) = &mut self.engine {
                                eng.send(AudioCommand::Stop);
                            }
                        }

                        let next_btn = egui::Button::new(RichText::new("⏭ PRÓX").strong().size(16.0))
                            .min_size(Vec2::new(100.0, 54.0));
                        let can_next = self.queue.next_index().is_some();
                        if ui.add_enabled(can_next, next_btn).clicked() && self.debounce_ok() {
                            let action = self.queue.step_next(is_playing);
                            self.execute_queue_action(action);
                        }

                        let panic_btn = egui::Button::new(
                            RichText::new("⚠ PANIC STOP [Esc]")
                                .strong()
                                .size(18.0)
                                .color(Color32::WHITE),
                        )
                        .min_size(Vec2::new(210.0, 54.0))
                        .fill(Color32::from_rgb(195, 35, 35));
                        if ui.add(panic_btn).clicked() {
                            self.test_tone = TestToneChannel::Off;
                            if let Some(eng) = &mut self.engine {
                                eng.send(AudioCommand::PanicStop);
                            }
                        }
                    });
                });

                // 4. Independent L (Click) & R (VS) Mixer + VU Meters (RF-11, RF-12)
                ui.columns(2, |cols| {
                    egui::Frame::group(cols[0].style()).show(&mut cols[0], |ui| {
                        draw_vu_meter(
                            ui,
                            "CANAL L — CLICK / GUIA (IEM)",
                            s.peak_l,
                            s.clip_l,
                            Color32::from_rgb(55, 165, 245),
                        );
                        ui.horizontal(|ui| {
                            let mute_btn = egui::Button::new(
                                RichText::new(if self.mute_l { "MUTADO [M]" } else { "MUTE L [M]" }).strong(),
                            )
                            .min_size(Vec2::new(115.0, 42.0))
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
                            if ui
                                .add(
                                    egui::Slider::new(&mut self.gain_l_db, -36.0..=6.0)
                                        .suffix(" dB")
                                        .text("Vol L"),
                                )
                                .changed()
                            {
                                if let Some(eng) = &mut self.engine {
                                    eng.send(AudioCommand::SetGainL(db_to_linear(self.gain_l_db)));
                                }
                            }
                        });
                    });

                    egui::Frame::group(cols[1].style()).show(&mut cols[1], |ui| {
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
                            .min_size(Vec2::new(140.0, 42.0))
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
                            if ui
                                .add(
                                    egui::Slider::new(&mut self.gain_r_db, -36.0..=6.0)
                                        .suffix(" dB")
                                        .text("Vol R"),
                                )
                                .changed()
                            {
                                if let Some(eng) = &mut self.engine {
                                    eng.send(AudioCommand::SetGainR(db_to_linear(self.gain_r_db)));
                                }
                            }
                        });
                    });
                });
            }

            // 5. Execution List / Setlist Panel (RF-01..RF-06, RF-08, RN-02)
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Lista de Execução / Setlist ({} música(s))",
                            self.queue.entries.len()
                        ))
                        .strong()
                        .size(16.0),
                    );

                    if ui
                        .add(
                            egui::Button::new(RichText::new("+ Adicionar Músicas").strong())
                                .min_size(Vec2::new(160.0, 38.0))
                                .fill(Color32::from_rgb(40, 105, 175)),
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

                    if ui
                        .add(egui::Button::new("Abrir Setlist").min_size(Vec2::new(105.0, 38.0)))
                        .clicked()
                    {
                        if is_playing {
                            self.last_error = Some(
                                "Pare a música atual antes de abrir outro arquivo de setlist."
                                    .to_string(),
                            );
                        } else if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Setlist LiveAudio", &["json"])
                            .pick_file()
                        {
                            match self.queue.load_from_file(&path) {
                                Ok(action) => {
                                    self.last_error = None;
                                    self.execute_queue_action(action);
                                }
                                Err(e) => self.last_error = Some(e),
                            }
                        }
                    }

                    if ui
                        .add(egui::Button::new("Salvar Setlist").min_size(Vec2::new(105.0, 38.0)))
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
                                self.last_error = None;
                            }
                        }
                    }

                    ui.separator();
                    ui.label("Ao fim da faixa:");
                    ui.selectable_value(
                        &mut self.queue.default_end_behavior,
                        EndBehavior::StopAtEnd,
                        EndBehavior::StopAtEnd.label(),
                    );
                    ui.selectable_value(
                        &mut self.queue.default_end_behavior,
                        EndBehavior::Segue,
                        EndBehavior::Segue.label(),
                    );
                });

                ui.label(
                    RichText::new(
                        "Regra de palco: se parado, clicar/abrir música já toca; se tocando, entra na fila como PRÓXIMA sem interromper.",
                    )
                    .size(12.0)
                    .color(Color32::from_gray(155)),
                );

                ui.add_space(4.0);

                let mut clicked_row: Option<usize> = None;
                let mut move_up_idx: Option<usize> = None;
                let mut move_down_idx: Option<usize> = None;
                let mut remove_idx: Option<usize> = None;
                let mut updated_active_trim_db: Option<f32> = None;

                let current_idx = self.queue.current_index;
                let next_idx = self.queue.next_index();
                let total_rows = self.queue.entries.len();

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.queue.entries.is_empty() {
                            ui.add_space(24.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new(
                                        "Nenhuma música na lista. Clique em '+ Adicionar Músicas', arraste arquivos aqui ou abra pelo Explorer.",
                                    )
                                    .size(15.0)
                                    .color(Color32::from_gray(150)),
                                );
                            });
                            return;
                        }

                        for (idx, entry) in self.queue.entries.iter_mut().enumerate() {
                            let is_cur = current_idx == Some(idx);
                            let is_next = next_idx == Some(idx);
                            let is_loading = self.decoding_entry_ids.contains(&entry.id);
                            let is_cached = self.decoded_cache.contains_key(&entry.path);

                            let row_fill = if is_cur && is_playing {
                                Color32::from_rgb(26, 70, 44)
                            } else if is_cur {
                                Color32::from_rgb(38, 52, 72)
                            } else if is_next {
                                Color32::from_rgb(34, 44, 58)
                            } else {
                                Color32::from_rgb(28, 30, 36)
                            };

                            egui::Frame::NONE
                                .fill(row_fill)
                                .corner_radius(6.0)
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let badge = if entry.missing_on_disk {
                                            ("⚠ AUSENTE", Color32::from_rgb(245, 85, 85))
                                        } else if is_loading {
                                            ("⏳ LENDO", Color32::from_rgb(245, 200, 80))
                                        } else if is_cur && is_playing {
                                            ("▶ TOCANDO", Color32::from_rgb(75, 230, 135))
                                        } else if is_cur {
                                            ("● ARMADA", Color32::from_rgb(130, 200, 255))
                                        } else if is_next {
                                            ("⏭ PRÓXIMA", Color32::from_rgb(245, 195, 70))
                                        } else {
                                            ("  FILA", Color32::from_gray(145))
                                        };

                                        let action_label = format!(
                                            "{:02}. {}  [{}]",
                                            idx + 1,
                                            entry.title,
                                            badge.0
                                        );

                                        let title_btn = egui::Button::new(
                                            RichText::new(action_label)
                                                .strong()
                                                .size(16.0)
                                                .color(if is_cur {
                                                    Color32::WHITE
                                                } else {
                                                    badge.1
                                                }),
                                        )
                                        .frame(false)
                                        .min_size(Vec2::new(260.0, 38.0));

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

                                        if let Some(meta) = &entry.metadata {
                                            let dur = format_mm_ss(meta.duration_sec);
                                            let tag = if meta.is_mono_warning {
                                                format!("{dur} | MONO⚠")
                                            } else if meta.is_lossy {
                                                format!("{dur} | {} (Lossy)", meta.codec)
                                            } else {
                                                format!("{dur} | {} {}k", meta.codec, meta.original_sample_rate / 1000)
                                            };
                                            let tag_color = if meta.is_mono_warning {
                                                Color32::from_rgb(245, 100, 90)
                                            } else if meta.is_lossy {
                                                Color32::from_rgb(235, 195, 85)
                                            } else {
                                                Color32::from_rgb(130, 215, 155)
                                            };
                                            ui.label(RichText::new(tag).size(12.0).color(tag_color));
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
                                                let can_remove = !(is_playing && is_cur);
                                                if ui
                                                    .add_enabled(
                                                        can_remove,
                                                        egui::Button::new("✕")
                                                            .min_size(Vec2::new(36.0, 36.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    remove_idx = Some(idx);
                                                }
                                                if ui
                                                    .add_enabled(
                                                        idx + 1 < total_rows,
                                                        egui::Button::new("▼")
                                                            .min_size(Vec2::new(36.0, 36.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    move_down_idx = Some(idx);
                                                }
                                                if ui
                                                    .add_enabled(
                                                        idx > 0,
                                                        egui::Button::new("▲")
                                                            .min_size(Vec2::new(36.0, 36.0)),
                                                    )
                                                    .clicked()
                                                {
                                                    move_up_idx = Some(idx);
                                                }

                                                // Per-song VS (R) trim dB (RF-05)
                                                if ui
                                                    .add(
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
        });
    }
}

fn main() -> eframe::Result<()> {
    let cli_files = ipc::collect_cli_file_args();

    // Enforce Single-Instance (Singleton) before creating any window or audio device!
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
            .with_inner_size([1060.0, 740.0])
            .with_min_inner_size([880.0, 620.0]),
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
