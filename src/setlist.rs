//! Setlist, Execution Queue (RN-02) and Atomic JSON Persistence (RF-02, RF-06, RF-08, RNF-08).

use crate::audio::TrackMetadata;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

/// Behavior when the active song reaches its natural end (RF-08 / RN-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndBehavior {
    /// Stop cleanly at end and arm the next track in queue without auto-playing (safe default).
    StopAtEnd,
    /// Immediately play the next track in queue when the current track ends.
    Segue,
}

/// Default TTS speaking rate for stage audio cues on Channel L (natural 1.0x).
pub const DEFAULT_CUE_SPEAKING_RATE: f32 = 1.0;

fn default_cue_speaking_rate() -> f32 {
    DEFAULT_CUE_SPEAKING_RATE
}

/// Kind of entry in the show setlist (retrocompatible default: `Song`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub enum EntryKind {
    /// Standard split L/R VS song (L = Click/Guide, R = VS Mono).
    #[default]
    Song,
    /// Spoken stage cue synthesized offline via TTS exclusively on Channel L (R = 0.0).
    CueText {
        /// Full spoken orientation text (read verbatim, without comma/hyphen truncation).
        text: String,
        /// Speaking rate multiplier (e.g., 1.0, 1.25, 1.5).
        #[serde(default = "default_cue_speaking_rate")]
        speaking_rate: f32,
    },
}

/// Build a concise display title for an audio cue when the user omits a custom title.
pub fn derive_cue_title(custom_title: &str, text: &str) -> String {
    let trimmed_title = custom_title.trim();
    if !trimmed_title.is_empty() {
        return trimmed_title.to_string();
    }
    let normalized: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return "Orientação L".to_string();
    }
    const MAX_CHARS: usize = 44;
    let char_count = normalized.chars().count();
    if char_count <= MAX_CHARS {
        normalized
    } else {
        let truncated: String = normalized.chars().take(MAX_CHARS - 1).collect();
        format!("{}…", truncated.trim_end())
    }
}

/// Single entry (song or L-only audio cue) inside the show setlist / execution queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetlistEntry {
    pub id: u64,
    #[serde(default)]
    pub kind: EntryKind,
    #[serde(default)]
    pub path: PathBuf,
    /// Optional absolute fallback path serialized alongside a relative `path` so moving only
    /// the `.json` file still resolves tracks on the original machine (retrocompatible).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_path: Option<PathBuf>,
    pub title: String,
    /// Per-song VS (channel R) trim in dB (-12.0 .. +6.0 dB) (RF-05).
    #[serde(default)]
    pub trim_r_db: f32,
    /// Per-cue Guide (channel L) trim in dB (-12.0 .. +6.0 dB).
    #[serde(default)]
    pub trim_l_db: f32,
    /// Per-song VS (channel R) pitch transposition in semitones (-6 .. +6; 0 = original).
    #[serde(default)]
    pub pitch_semitones: i8,
    /// Optional per-entry override for EndBehavior; falls back to setlist default if None.
    pub end_behavior: Option<EndBehavior>,
    /// Optional per-song override for MP4 video window (`None` = inherit global, `Some(true/false)` = override).
    #[serde(default)]
    pub video_window: Option<bool>,
    /// Last known raw track duration in seconds (probed from header or decoded; persisted for instant show estimate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_duration_sec: Option<f64>,
    /// Cached metadata populated once decoded or synthesized.
    #[serde(skip)]
    pub metadata: Option<TrackMetadata>,
    #[serde(skip)]
    pub missing_on_disk: bool,
}

/// Summary of estimated show duration for the current setlist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShowDurationSummary {
    /// Total estimated duration of the full setlist (including Segue gaps), in seconds.
    pub total_sec: f64,
    /// Estimated remaining duration from the current track onward (including active gap & Segue gaps).
    pub remaining_sec: f64,
    /// Number of existing songs still waiting for background header probe.
    pub pending_probe_count: usize,
    /// Number of entries currently missing on disk (excluded from sum).
    pub missing_count: usize,
}

/// Estimate spoken TTS duration in seconds before synthesis completes.
pub fn estimate_cue_duration_sec(text: &str, speaking_rate: f32) -> f64 {
    let char_units: usize = text
        .split_whitespace()
        .map(|w| w.chars().count() + 1)
        .sum();
    if char_units == 0 {
        return 0.0;
    }
    let rate = speaking_rate.clamp(0.75, 2.0) as f64;
    // Typical WinRT OneCore speaking pace (~14.5 chars/s at 1.0x) + 150 ms edge fade & breath gap.
    ((char_units as f64 / 14.5).max(0.8) / rate) + 0.15
}

/// Format a duration in seconds as `HH:MM:SS` (when >= 1 hour) or `MM:SS`.
pub fn format_duration_hms(seconds: f64) -> String {
    let total = seconds.max(0.0).round() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Compute local wall-clock ETA `(hour, minute)` (24h, wraps past midnight) given current HMS and remaining seconds.
pub fn compute_eta_hh_mm(
    now_hour: u32,
    now_min: u32,
    now_sec: u32,
    remaining_sec: f64,
) -> (u32, u32) {
    let now_total =
        (now_hour as u64 % 24) * 3600 + (now_min as u64 % 60) * 60 + (now_sec as u64 % 60);
    let add = remaining_sec.max(0.0).round() as u64;
    // Round to nearest minute for clean stage readability.
    let eta_mins = ((now_total + add + 30) / 60) % (24 * 60);
    ((eta_mins / 60) as u32, (eta_mins % 60) as u32)
}

/// Read the operating system's current local wall-clock time `(hour, minute, second)`.
pub fn local_time_hms() -> Option<(u32, u32, u32)> {
    #[cfg(windows)]
    unsafe {
        let st = windows::Win32::System::SystemInformation::GetLocalTime();
        Some((st.wHour as u32, st.wMinute as u32, st.wSecond as u32))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Fold common Latin/Portuguese diacritics and lowercase for fast, forgiving stage search.
fn normalize_search_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars().flat_map(|c| c.to_lowercase()) {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        };
        out.push(mapped);
    }
    out
}

impl SetlistEntry {
    /// Returns true if this entry is a spoken stage orientation cue routed exclusively to L.
    pub fn is_audio_cue(&self) -> bool {
        matches!(self.kind, EntryKind::CueText { .. })
    }

    /// Returns the full orientation text when this entry is a `CueText`.
    pub fn cue_text(&self) -> Option<&str> {
        match &self.kind {
            EntryKind::CueText { text, .. } => Some(text.as_str()),
            EntryKind::Song => None,
        }
    }

    /// Returns the configured speaking rate for a `CueText` entry (defaults to `1.0`).
    pub fn cue_speaking_rate(&self) -> f32 {
        match &self.kind {
            EntryKind::CueText { speaking_rate, .. } => speaking_rate.clamp(0.75, 2.0),
            EntryKind::Song => DEFAULT_CUE_SPEAKING_RATE,
        }
    }

    /// Stable TTS cache key for a `CueText` entry, namespaced away from song-title prerolls.
    pub fn cue_tts_cache_key(&self) -> Option<String> {
        match &self.kind {
            EntryKind::CueText {
                text,
                speaking_rate,
            } => {
                let rate_x100 = (speaking_rate.clamp(0.75, 2.0) * 100.0).round() as u32;
                Some(format!("__cue__:{rate_x100}:{}", text.trim()))
            }
            EntryKind::Song => None,
        }
    }

    /// Returns true when all whitespace-separated query tokens match this entry's title,
    /// filename, or cue text (case-insensitive and accent-insensitive).
    pub fn matches_query(&self, query: &str) -> bool {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return true;
        }
        let haystack_title = normalize_search_text(&self.title);
        let haystack_file = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .map(normalize_search_text)
            .unwrap_or_default();
        let haystack_cue = self
            .cue_text()
            .map(normalize_search_text)
            .unwrap_or_default();

        let normalized_query = normalize_search_text(trimmed);
        normalized_query.split_whitespace().all(|token| {
            haystack_title.contains(token)
                || haystack_file.contains(token)
                || haystack_cue.contains(token)
        })
    }

    /// Returns true if this entry points to a supported video container (`.mp4` / `.m4v`).
    pub fn is_video_file(&self) -> bool {
        if self.is_audio_cue() {
            return false;
        }
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| matches!(s.to_ascii_lowercase().as_str(), "mp4" | "m4v"))
            .unwrap_or(false)
    }

    /// Effective video window policy for this entry (only true for video files).
    pub fn effective_video_window(&self, global_default: bool) -> bool {
        self.is_video_file() && self.video_window.unwrap_or(global_default)
    }

    /// Best-available effective duration in seconds for show time estimation.
    ///
    /// Priority:
    /// - `CueText`: exact synthesized metadata duration -> `cached_duration_sec` -> text/rate estimate.
    /// - `Song`: decoded metadata (`trimmed_duration_sec` when `trim_trailing_silence` is active) ->
    ///   header-probed `cached_duration_sec` -> `None` (pending probe or missing on disk).
    pub fn effective_duration_sec(&self, trim_trailing_silence: bool) -> Option<f64> {
        match &self.kind {
            EntryKind::CueText {
                text,
                speaking_rate,
            } => self
                .metadata
                .as_ref()
                .map(|m| m.duration_sec)
                .or(self.cached_duration_sec)
                .filter(|d| d.is_finite() && *d > 0.0)
                .or_else(|| Some(estimate_cue_duration_sec(text, *speaking_rate))),
            EntryKind::Song => {
                if self.missing_on_disk {
                    return None;
                }
                if let Some(meta) = &self.metadata {
                    let dur = if trim_trailing_silence && meta.trimmed_duration_sec > 0.0 {
                        meta.trimmed_duration_sec
                    } else {
                        meta.duration_sec
                    };
                    if dur.is_finite() && dur > 0.0 {
                        return Some(dur);
                    }
                }
                self.cached_duration_sec
                    .filter(|d| d.is_finite() && *d > 0.0)
            }
        }
    }
}

/// Action returned by `ShowQueue` telling the app/engine what to decode or play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueAction {
    None,
    /// Start decoding & immediately play entry at `index` (RN-02 when player was stopped).
    LoadAndPlay(usize),
    /// Load & arm entry at `index` without starting playback (e.g., StopAtEnd / load setlist).
    LoadArmed(usize),
    /// Pre-decode entry at `index` in background RAM so next trigger is instant (RN-04).
    PreloadNext(usize),
}

/// Serializable show setlist file (`.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetlistFile {
    pub version: u32,
    pub name: String,
    pub default_end_behavior: EndBehavior,
    pub entries: Vec<SetlistEntry>,
}

/// Live show execution queue enforcing RN-02 and RF-02..RF-08.
pub struct ShowQueue {
    pub name: String,
    pub default_end_behavior: EndBehavior,
    pub entries: Vec<SetlistEntry>,
    /// Index of the currently playing or armed track.
    pub current_index: Option<usize>,
    /// Stage "ESPERAR / HOLD" toggle: pauses auto-advance (Segue) at the end of the current song
    /// so the singer can talk to the audience, then resumes on tap.
    pub hold_auto_advance: bool,
    /// True once a song finished while `hold_auto_advance` was active, waiting for the operator
    /// to tap "RETOMAR / ▶" to immediately launch the next track.
    pub waiting_for_resume: bool,
    next_id: u64,
}

impl Default for ShowQueue {
    fn default() -> Self {
        Self {
            name: "Show Atual".to_string(),
            default_end_behavior: EndBehavior::StopAtEnd,
            entries: Vec::new(),
            current_index: None,
            hold_auto_advance: false,
            waiting_for_resume: false,
            next_id: 1,
        }
    }
}

impl ShowQueue {
    fn make_entry(&mut self, path: PathBuf) -> SetlistEntry {
        let id = self.next_id;
        self.next_id += 1;
        let path = normalize_lexical(&strip_windows_verbatim_prefix(&path));
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Faixa sem nome")
            .to_string();
        let missing_on_disk = !path.is_file();
        SetlistEntry {
            id,
            kind: EntryKind::Song,
            path,
            fallback_path: None,
            title,
            trim_r_db: 0.0,
            trim_l_db: 0.0,
            pitch_semitones: 0,
            end_behavior: None,
            video_window: None,
            cached_duration_sec: None,
            metadata: None,
            missing_on_disk,
        }
    }

    /// Insert a spoken L-only stage orientation cue (`EntryKind::CueText`) into the setlist.
    ///
    /// - Defaults to `EndBehavior::StopAtEnd` (pauses after speaking, waiting for Play on the next song).
    /// - Never interrupts active playback (RN-02) and never auto-plays when created.
    /// - Inserts right after `insert_after` (if provided) or after `current_index` when playing,
    ///   or appends at the end when no anchor is given.
    pub fn insert_audio_cue(
        &mut self,
        custom_title: String,
        text: String,
        speaking_rate: f32,
        insert_after: Option<usize>,
        is_playing: bool,
    ) -> (usize, QueueAction) {
        let id = self.next_id;
        self.next_id += 1;

        let clean_text = text.trim().to_string();
        let title = derive_cue_title(&custom_title, &clean_text);
        let rate = speaking_rate.clamp(0.75, 2.0);

        let entry = SetlistEntry {
            id,
            kind: EntryKind::CueText {
                text: clean_text,
                speaking_rate: rate,
            },
            path: PathBuf::new(),
            fallback_path: None,
            title,
            trim_r_db: 0.0,
            trim_l_db: 0.0,
            pitch_semitones: 0,
            end_behavior: Some(EndBehavior::StopAtEnd),
            video_window: None,
            cached_duration_sec: None,
            metadata: None,
            missing_on_disk: false,
        };

        let insert_at = if let Some(anchor) = insert_after {
            (anchor + 1).min(self.entries.len())
        } else if is_playing {
            self.current_index
                .map(|cur| (cur + 1).min(self.entries.len()))
                .unwrap_or(self.entries.len())
        } else {
            self.entries.len()
        };

        self.entries.insert(insert_at, entry);

        if let Some(cur) = self.current_index {
            if insert_at <= cur {
                self.current_index = Some(cur + 1);
            }
        } else {
            self.current_index = Some(insert_at);
        }

        let action = if self.current_index == Some(insert_at) && !is_playing {
            QueueAction::LoadArmed(insert_at)
        } else if self.next_index() == Some(insert_at) {
            QueueAction::PreloadNext(insert_at)
        } else {
            QueueAction::None
        };

        (insert_at, action)
    }

    /// Update an existing `CueText` entry's title, text, and speaking rate.
    /// Returns `true` if updated.
    pub fn update_audio_cue(
        &mut self,
        idx: usize,
        custom_title: String,
        text: String,
        speaking_rate: f32,
    ) -> bool {
        let Some(entry) = self.entries.get_mut(idx) else {
            return false;
        };
        if !entry.is_audio_cue() {
            return false;
        }
        let clean_text = text.trim().to_string();
        if clean_text.is_empty() {
            return false;
        }
        entry.title = derive_cue_title(&custom_title, &clean_text);
        entry.kind = EntryKind::CueText {
            text: clean_text,
            speaking_rate: speaking_rate.clamp(0.75, 2.0),
        };
        entry.metadata = None;
        entry.cached_duration_sec = None;
        entry.missing_on_disk = false;
        true
    }

    /// Estimate total and remaining show duration for the current setlist.
    ///
    /// Includes:
    /// - Effective duration of every song and L-only audio cue (`CueText`).
    /// - Configured `inter_song_gap_sec` between consecutive entries whose effective end behavior is `Segue`.
    /// - Subtraction of `current_elapsed_sec` from the active entry (or addition of `active_gap_remaining_sec`
    ///   while counting down an inter-song gap before the armed track starts).
    pub fn estimate_show_duration(
        &self,
        trim_trailing_silence: bool,
        inter_song_gap_sec: f32,
        current_elapsed_sec: f64,
        active_gap_remaining_sec: Option<f64>,
    ) -> ShowDurationSummary {
        let len = self.entries.len();
        if len == 0 {
            return ShowDurationSummary {
                total_sec: 0.0,
                remaining_sec: 0.0,
                pending_probe_count: 0,
                missing_count: 0,
            };
        }

        let gap = (inter_song_gap_sec.clamp(0.0, 30.0)) as f64;
        let start_idx = self.current_index.unwrap_or(0).min(len - 1);
        let mut total_sec = 0.0f64;
        let mut remaining_sec = active_gap_remaining_sec.unwrap_or(0.0).max(0.0);
        let mut pending_probe_count = 0usize;
        let mut missing_count = 0usize;

        for (i, entry) in self.entries.iter().enumerate() {
            if let Some(dur) = entry.effective_duration_sec(trim_trailing_silence) {
                total_sec += dur;
                if i == start_idx {
                    let rem_cur = if active_gap_remaining_sec.is_some() {
                        dur
                    } else {
                        (dur - current_elapsed_sec.max(0.0)).max(0.0)
                    };
                    remaining_sec += rem_cur;
                } else if i > start_idx {
                    remaining_sec += dur;
                }
            } else if entry.missing_on_disk {
                missing_count += 1;
            } else {
                pending_probe_count += 1;
            }

            if i + 1 < len && gap > 0.0 {
                let eff_end = entry.end_behavior.unwrap_or(self.default_end_behavior);
                if eff_end == EndBehavior::Segue {
                    total_sec += gap;
                    if i >= start_idx {
                        remaining_sec += gap;
                    }
                }
            }
        }

        ShowDurationSummary {
            total_sec,
            remaining_sec,
            pending_probe_count,
            missing_count,
        }
    }

    /// Add one or more audio files to the execution queue following **RN-02**:
    /// - If `is_playing == false` (player stopped): appends files, selects the first added
    ///   file, and returns `QueueAction::LoadAndPlay(idx)` so playback begins immediately.
    /// - If `is_playing == true` (already playing): NEVER interrupts current track! Inserts
    ///   into the queue right after the current track (or appends to upcoming queue) and
    ///   returns `QueueAction::PreloadNext(next_idx)` so it plays next with zero stall.
    pub fn add_files(&mut self, paths: Vec<PathBuf>, is_playing: bool) -> QueueAction {
        if paths.is_empty() {
            return QueueAction::None;
        }

        let first_added_idx = if is_playing {
            // Insert right after current track so the newly clicked file becomes Up Next,
            // or append to end if no current_index.
            let insert_at = self
                .current_index
                .map(|cur| (cur + 1).min(self.entries.len()))
                .unwrap_or(self.entries.len());

            for (offset, p) in paths.into_iter().enumerate() {
                let entry = self.make_entry(p);
                self.entries.insert(insert_at + offset, entry);
            }
            insert_at
        } else {
            let start = self.entries.len();
            for p in paths {
                let entry = self.make_entry(p);
                self.entries.push(entry);
            }
            start
        };

        if !is_playing {
            self.current_index = Some(first_added_idx);
            QueueAction::LoadAndPlay(first_added_idx)
        } else {
            // Keep current_index untouched; preload the upcoming track right after current!
            if let Some(next_idx) = self.next_index() {
                QueueAction::PreloadNext(next_idx)
            } else {
                QueueAction::None
            }
        }
    }

    /// Handle clicking an existing song row in the execution list (RN-02):
    /// - If stopped: immediately plays that song (`LoadAndPlay`).
    /// - If playing: NEVER interrupts current song; moves clicked song to be `Up Next`
    ///   (right after `current_index`) and preloads it!
    pub fn select_or_queue_existing(&mut self, clicked_idx: usize, is_playing: bool) -> QueueAction {
        if clicked_idx >= self.entries.len() {
            return QueueAction::None;
        }

        if !is_playing {
            self.current_index = Some(clicked_idx);
            return QueueAction::LoadAndPlay(clicked_idx);
        }

        let Some(cur) = self.current_index else {
            self.current_index = Some(clicked_idx);
            return QueueAction::LoadAndPlay(clicked_idx);
        };

        if clicked_idx == cur {
            return QueueAction::None;
        }

        // Move clicked track immediately after `cur` so it becomes Up Next without interrupting playback.
        let item = self.entries.remove(clicked_idx);
        let adjusted_cur = if clicked_idx < cur { cur - 1 } else { cur };
        self.current_index = Some(adjusted_cur);
        let target_next = (adjusted_cur + 1).min(self.entries.len());
        self.entries.insert(target_next, item);
        QueueAction::PreloadNext(target_next)
    }

    /// Arm the next track (Next button / arrow shortcut).
    pub fn step_next(&mut self, is_playing: bool) -> QueueAction {
        if let Some(next_idx) = self.next_index() {
            self.current_index = Some(next_idx);
            if is_playing {
                QueueAction::LoadAndPlay(next_idx)
            } else {
                QueueAction::LoadArmed(next_idx)
            }
        } else {
            QueueAction::None
        }
    }

    /// Arm the previous track (Previous button / arrow shortcut).
    pub fn step_prev(&mut self, is_playing: bool) -> QueueAction {
        let Some(cur) = self.current_index else {
            return QueueAction::None;
        };
        if cur > 0 {
            let prev_idx = cur - 1;
            self.current_index = Some(prev_idx);
            if is_playing {
                QueueAction::LoadAndPlay(prev_idx)
            } else {
                QueueAction::LoadArmed(prev_idx)
            }
        } else {
            QueueAction::None
        }
    }

    /// Called when the audio engine reports natural end-of-track (RF-08 / RN-05).
    pub fn on_track_finished(&mut self) -> QueueAction {
        let behavior = self.effective_end_behavior_for_current();
        if let Some(next_idx) = self.next_index() {
            self.current_index = Some(next_idx);
            if self.hold_auto_advance {
                // Singer talk hold: arm next song and wait for explicit resume tap!
                self.waiting_for_resume = true;
                return QueueAction::LoadArmed(next_idx);
            }
            match behavior {
                EndBehavior::Segue => QueueAction::LoadAndPlay(next_idx),
                EndBehavior::StopAtEnd => QueueAction::LoadArmed(next_idx),
            }
        } else {
            self.waiting_for_resume = false;
            QueueAction::None
        }
    }

    /// Toggle the stage "ESPERAR / ▶ RETOMAR" button:
    /// - When OFF: enables Hold so auto-advance (`Segue`) pauses cleanly after the current song.
    /// - When ON and a song already finished waiting: disables Hold and IMMEDIATELY fires the
    ///   armed next song to resume automatic show sequence!
    /// - When ON and current song is still playing: cancels Hold so Segue flows uninterrupted.
    pub fn toggle_hold_or_resume(&mut self, is_playing: bool) -> QueueAction {
        if !self.hold_auto_advance {
            self.hold_auto_advance = true;
            self.waiting_for_resume = false;
            QueueAction::None
        } else {
            let should_resume_now = self.waiting_for_resume && !is_playing;
            self.hold_auto_advance = false;
            self.waiting_for_resume = false;
            if should_resume_now {
                if let Some(cur_idx) = self.current_index {
                    return QueueAction::LoadAndPlay(cur_idx);
                }
            }
            QueueAction::None
        }
    }

    /// Cycle per-song end behavior override: Inherit -> StopAtEnd -> Segue -> Inherit.
    pub fn cycle_entry_end_behavior(&mut self, idx: usize) {
        if let Some(entry) = self.entries.get_mut(idx) {
            entry.end_behavior = match entry.end_behavior {
                None => Some(EndBehavior::StopAtEnd),
                Some(EndBehavior::StopAtEnd) => Some(EndBehavior::Segue),
                Some(EndBehavior::Segue) => None,
            };
        }
    }

    /// Cycle per-song MP4 video window override: Inherit -> Force ON -> Force OFF -> Inherit.
    pub fn cycle_entry_video_window(&mut self, idx: usize) {
        if let Some(entry) = self.entries.get_mut(idx) {
            entry.video_window = match entry.video_window {
                None => Some(true),
                Some(true) => Some(false),
                Some(false) => None,
            };
        }
    }

    pub fn effective_end_behavior_for_current(&self) -> EndBehavior {
        self.current_index
            .and_then(|i| self.entries.get(i))
            .and_then(|e| e.end_behavior)
            .unwrap_or(self.default_end_behavior)
    }

    pub fn next_index(&self) -> Option<usize> {
        let cur = self.current_index?;
        if cur + 1 < self.entries.len() {
            Some(cur + 1)
        } else {
            None
        }
    }

    pub fn current_entry(&self) -> Option<&SetlistEntry> {
        self.current_index.and_then(|i| self.entries.get(i))
    }

    pub fn next_entry(&self) -> Option<&SetlistEntry> {
        self.next_index().and_then(|i| self.entries.get(i))
    }

    /// Return all entry indices currently visible under `query` (full list when `query` is blank).
    pub fn visible_indices(&self, query: &str) -> Vec<usize> {
        if query.trim().is_empty() {
            (0..self.entries.len()).collect()
        } else {
            self.entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.matches_query(query).then_some(i))
                .collect()
        }
    }

    /// Move a keyboard playlist cursor by `delta` visible rows (e.g., `+1` for ArrowDown, `-1` for ArrowUp,
    /// `+5`/`-5` for PageDown/PageUp) without interrupting playback.
    pub fn step_visible(&self, current_sel: Option<usize>, query: &str, delta: isize) -> Option<usize> {
        let visible = self.visible_indices(query);
        if visible.is_empty() {
            return None;
        }
        let anchor_pos = current_sel
            .and_then(|sel| visible.iter().position(|&i| i == sel))
            .or_else(|| {
                self.current_index
                    .and_then(|cur| visible.iter().position(|&i| i == cur))
            });

        let target_pos = match anchor_pos {
            Some(pos) => (pos as isize + delta).clamp(0, (visible.len() - 1) as isize) as usize,
            None => {
                if delta >= 0 {
                    0
                } else {
                    visible.len() - 1
                }
            }
        };
        Some(visible[target_pos])
    }

    /// Return the first visible entry index under `query`.
    pub fn first_visible_index(&self, query: &str) -> Option<usize> {
        self.visible_indices(query).first().copied()
    }

    /// Return the last visible entry index under `query` (End shortcut).
    pub fn last_visible_index(&self, query: &str) -> Option<usize> {
        self.visible_indices(query).last().copied()
    }

    /// Move entry up by one slot while keeping `current_index` locked to the active song (RF-03).
    pub fn move_up(&mut self, idx: usize) {
        if idx == 0 || idx >= self.entries.len() {
            return;
        }
        self.entries.swap(idx - 1, idx);
        if let Some(cur) = self.current_index {
            if cur == idx {
                self.current_index = Some(idx - 1);
            } else if cur == idx - 1 {
                self.current_index = Some(idx);
            }
        }
    }

    /// Move entry down by one slot while keeping `current_index` locked to the active song (RF-03).
    pub fn move_down(&mut self, idx: usize) {
        if idx + 1 >= self.entries.len() {
            return;
        }
        self.entries.swap(idx, idx + 1);
        if let Some(cur) = self.current_index {
            if cur == idx {
                self.current_index = Some(idx + 1);
            } else if cur == idx + 1 {
                self.current_index = Some(idx);
            }
        }
    }

    /// Remove an entry (disallows removing the actively playing song to prevent mid-song accidents).
    pub fn remove(&mut self, idx: usize, is_playing: bool) -> bool {
        if idx >= self.entries.len() {
            return false;
        }
        if is_playing && self.current_index == Some(idx) {
            return false;
        }
        self.entries.remove(idx);
        if self.entries.is_empty() {
            self.current_index = None;
        } else if let Some(cur) = self.current_index {
            if idx < cur {
                self.current_index = Some(cur - 1);
            } else if idx == cur {
                self.current_index = Some(cur.min(self.entries.len() - 1));
            }
        }
        true
    }

    /// Atomically save the setlist to JSON (temp file + rename — RNF-08).
    ///
    /// Writes portable paths relative to the `.json` directory (with `/` separators) whenever
    /// the track shares the same root/drive or UNC share, storing the absolute path in
    /// `fallback_path` for recovery if only the `.json` is moved. Falls back to saving an
    /// absolute path for tracks on different drives or UNC shares. Never mutates in-memory
    /// entry paths so active playback and caches remain unaffected.
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let base_dir = setlist_base_dir(path);
        let serialized_entries: Vec<SetlistEntry> = self
            .entries
            .iter()
            .map(|entry| prepare_entry_for_save(entry, &base_dir))
            .collect();

        let payload = SetlistFile {
            version: 1,
            name: self.name.clone(),
            default_end_behavior: self.default_end_behavior,
            entries: serialized_entries,
        };
        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("Falha ao serializar setlist: {e}"))?;

        let tmp_path = path.with_extension("json.tmp");
        fs::write(&tmp_path, json).map_err(|e| format!("Falha ao gravar arquivo temporário: {e}"))?;
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp_path, path)
            .map_err(|e| format!("Falha ao finalizar gravação atômica do setlist: {e}"))?;
        Ok(())
    }

    /// Load a saved setlist `.json` in STOPPED state (RN-02 safety exception: never auto-plays).
    ///
    /// Resolves paths with bidirectional fallback:
    /// - Relative `path`: tries `<setlist_dir>/<path>` -> `fallback_path` (absolute) -> `<setlist_dir>/<filename>`.
    /// - Absolute `path` (legacy setlists or cross-drive tracks): tries absolute `path` ->
    ///   relative suffixes inside `<setlist_dir>` (and 1-level parent for sibling layouts) -> `fallback_path`.
    pub fn load_from_file(&mut self, path: &Path) -> Result<QueueAction, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Falha ao ler setlist '{}': {e}", path.display()))?;
        let mut parsed: SetlistFile = serde_json::from_str(&raw)
            .map_err(|e| format!("JSON de setlist inválido: {e}"))?;

        let base_dir = setlist_base_dir(path);
        let mut max_id = 0u64;
        for entry in &mut parsed.entries {
            if entry.id == 0 {
                max_id += 1;
                entry.id = max_id;
            } else {
                max_id = max_id.max(entry.id);
            }
            entry.pitch_semitones = entry.pitch_semitones.clamp(-6, 6);
            entry.trim_r_db = entry.trim_r_db.clamp(-12.0, 6.0);
            entry.trim_l_db = entry.trim_l_db.clamp(-12.0, 6.0);
            entry.cached_duration_sec = entry
                .cached_duration_sec
                .filter(|d| d.is_finite() && *d > 0.0);
            match &mut entry.kind {
                EntryKind::CueText {
                    text,
                    speaking_rate,
                } => {
                    *speaking_rate = speaking_rate.clamp(0.75, 2.0);
                    entry.title = derive_cue_title(&entry.title, text);
                    entry.path = PathBuf::new();
                    entry.fallback_path = None;
                    entry.pitch_semitones = 0;
                    entry.video_window = None;
                    entry.missing_on_disk = false;
                    entry.metadata = None;
                }
                EntryKind::Song => {
                    let (resolved_path, fallback_path, missing_on_disk) = resolve_entry_on_load(
                        &base_dir,
                        &entry.path,
                        entry.fallback_path.as_deref(),
                    );
                    entry.path = resolved_path;
                    entry.fallback_path = fallback_path;
                    entry.missing_on_disk = missing_on_disk;
                    entry.metadata = None;
                }
            }
        }

        self.name = parsed.name;
        self.default_end_behavior = parsed.default_end_behavior;
        self.entries = parsed.entries;
        self.next_id = max_id + 1;

        if self.entries.is_empty() {
            self.current_index = None;
            Ok(QueueAction::None)
        } else {
            self.current_index = Some(0);
            Ok(QueueAction::LoadArmed(0))
        }
    }
}

/// Strip Windows extended-length verbatim prefixes (`\\?\` and `\\?\UNC\`) so paths remain
/// clean for JSON serialization, UI display, and Windows Media Foundation.
pub(crate) fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if rest.len() >= 4
            && rest.is_char_boundary(4)
            && rest[..4].eq_ignore_ascii_case(r"UNC\")
        {
            return PathBuf::from(format!(r"\\{}", &rest[4..]));
        }
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

/// Lexically normalize `.` and `..` components without requiring the path to exist on disk.
fn normalize_lexical(path: &Path) -> PathBuf {
    let cleaned = strip_windows_verbatim_prefix(path);
    let mut prefix: Option<OsString> = None;
    let mut has_root = false;
    let mut stack: Vec<OsString> = Vec::new();
    let mut leading_parents: usize = 0;

    for comp in cleaned.components() {
        match comp {
            Component::Prefix(p) => {
                prefix = Some(p.as_os_str().to_os_string());
            }
            Component::RootDir => {
                has_root = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if !stack.is_empty() {
                    stack.pop();
                } else if !has_root && prefix.is_none() {
                    leading_parents += 1;
                }
            }
            Component::Normal(seg) => {
                stack.push(seg.to_os_string());
            }
        }
    }

    let mut out = PathBuf::new();
    if let Some(p) = prefix {
        out.push(p);
    }
    if has_root {
        out.push(std::path::MAIN_SEPARATOR_STR);
    }
    for _ in 0..leading_parents {
        out.push("..");
    }
    for seg in stack {
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// Anchor a path against `current_dir` if it is relative, then lexically normalize it.
fn anchor_to_cwd(path: &Path) -> PathBuf {
    let cleaned = strip_windows_verbatim_prefix(path);
    if cleaned.is_absolute() {
        normalize_lexical(&cleaned)
    } else if let Ok(cwd) = std::env::current_dir() {
        normalize_lexical(&cwd.join(&cleaned))
    } else {
        normalize_lexical(&cleaned)
    }
}

/// Return the normalized absolute directory containing the setlist `.json` file.
fn setlist_base_dir(setlist_path: &Path) -> PathBuf {
    let anchored = anchor_to_cwd(setlist_path);
    anchored
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Canonical root/prefix key so Windows drive letters (`C:` vs `c:`) and UNC shares
/// (`\\Server\Share` vs `\\server\share`) compare case-insensitively.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RootKey {
    None,
    PosixRoot,
    Disk(u8),
    Unc(String, String),
    Other(String),
}

fn extract_root_and_normals(path: &Path) -> (RootKey, Vec<OsString>) {
    let normalized = normalize_lexical(path);
    let mut root = RootKey::None;
    let mut has_root = false;
    let mut normals = Vec::new();

    for comp in normalized.components() {
        match comp {
            Component::Prefix(p) => {
                root = match p.kind() {
                    Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                        RootKey::Disk(d.to_ascii_uppercase())
                    }
                    Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                        RootKey::Unc(
                            server.to_string_lossy().to_lowercase(),
                            share.to_string_lossy().to_lowercase(),
                        )
                    }
                    _ => RootKey::Other(p.as_os_str().to_string_lossy().to_lowercase()),
                };
            }
            Component::RootDir => {
                has_root = true;
            }
            Component::Normal(seg) => {
                normals.push(seg.to_os_string());
            }
            Component::CurDir | Component::ParentDir => {}
        }
    }

    if root == RootKey::None && has_root {
        root = RootKey::PosixRoot;
    }

    (root, normals)
}

fn path_segments_equal(a: &OsString, b: &OsString) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

/// Convert a relative `Path` to a portable forward-slash string (`/`).
fn format_portable_relative(segments: &[String]) -> PathBuf {
    if segments.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(segments.join("/"))
    }
}

/// Compute a portable relative path (using `/` separators) from `base_dir` to `target`.
/// Returns `None` when the paths do not share the same volume/drive or UNC share.
fn make_portable_relative(base_dir: &Path, target: &Path) -> Option<PathBuf> {
    let base_norm = normalize_lexical(base_dir);
    let target_norm = normalize_lexical(target);

    if !base_norm.is_absolute() || !target_norm.is_absolute() {
        return None;
    }

    let (base_root, base_segs) = extract_root_and_normals(&base_norm);
    let (target_root, target_segs) = extract_root_and_normals(&target_norm);

    if base_root != target_root {
        return None;
    }

    let mut common = 0usize;
    while common < base_segs.len()
        && common < target_segs.len()
        && path_segments_equal(&base_segs[common], &target_segs[common])
    {
        common += 1;
    }

    let mut rel_parts: Vec<String> = Vec::with_capacity((base_segs.len() - common) + (target_segs.len() - common));
    for _ in common..base_segs.len() {
        rel_parts.push("..".to_string());
    }
    for seg in &target_segs[common..] {
        rel_parts.push(seg.to_string_lossy().into_owned());
    }

    Some(format_portable_relative(&rel_parts))
}

/// Prepare a cloned `SetlistEntry` for JSON serialization without mutating the live entry.
fn prepare_entry_for_save(entry: &SetlistEntry, base_dir: &Path) -> SetlistEntry {
    let mut out = entry.clone();
    if out.cached_duration_sec.is_none() {
        out.cached_duration_sec = entry
            .metadata
            .as_ref()
            .map(|m| m.duration_sec)
            .filter(|d| d.is_finite() && *d > 0.0);
    }
    if out.is_audio_cue() {
        out.path = PathBuf::new();
        out.fallback_path = None;
        out.pitch_semitones = 0;
        out.video_window = None;
        return out;
    }
    let cleaned = normalize_lexical(&strip_windows_verbatim_prefix(&entry.path));

    // Determine an absolute target path if available (or if relative exists on disk under cwd).
    let abs_target = if cleaned.is_absolute() {
        Some(cleaned.clone())
    } else if cleaned.is_file() {
        Some(anchor_to_cwd(&cleaned))
    } else {
        None
    };

    if let Some(abs_path) = abs_target {
        if let Some(rel_path) = make_portable_relative(base_dir, &abs_path) {
            out.path = rel_path;
            // Preserve an existing fallback_path when the resolved track is currently missing
            // so saving while offline does not erase the original absolute reference.
            out.fallback_path = if entry.missing_on_disk && !abs_path.is_file() {
                entry
                    .fallback_path
                    .as_ref()
                    .map(|p| normalize_lexical(&strip_windows_verbatim_prefix(p)))
                    .or(Some(abs_path))
            } else {
                Some(abs_path)
            };
        } else {
            // Different volume/drive or different UNC share: fall back to saving absolute path.
            out.path = abs_path;
            out.fallback_path = None;
        }
    } else {
        // Already relative and not on disk (e.g. synthetic/offline path): normalize slashes to `/`.
        let portable = cleaned.to_string_lossy().replace('\\', "/");
        out.path = PathBuf::from(portable);
        out.fallback_path = entry
            .fallback_path
            .as_ref()
            .map(|p| normalize_lexical(&strip_windows_verbatim_prefix(p)));
    }

    out
}

/// Resolve a loaded entry's path with bidirectional fallback (relative <-> absolute).
/// Returns `(resolved_path, preserved_fallback_path, missing_on_disk)`.
fn resolve_entry_on_load(
    base_dir: &Path,
    stored_path: &Path,
    stored_fallback: Option<&Path>,
) -> (PathBuf, Option<PathBuf>, bool) {
    let cleaned_stored = strip_windows_verbatim_prefix(stored_path);
    let cleaned_fallback = stored_fallback
        .map(strip_windows_verbatim_prefix)
        .map(|p| normalize_lexical(&p));

    if !cleaned_stored.is_absolute() {
        // Case 1: Relative path (portable format).
        // 1a. Primary: relative to the `.json` directory.
        let rel_candidate = normalize_lexical(&base_dir.join(&cleaned_stored));
        if rel_candidate.is_file() {
            return (rel_candidate, cleaned_fallback, false);
        }

        // 1b. Fallback 1: saved absolute `fallback_path` (e.g. only the `.json` was moved).
        if let Some(ref fb) = cleaned_fallback {
            if fb.is_file() {
                return (fb.clone(), Some(fb.clone()), false);
            }
        }

        // 1c. Fallback 2: same filename directly inside `base_dir` (e.g. flattened USB folder).
        if let Some(file_name) = cleaned_stored.file_name() {
            let flat_candidate = normalize_lexical(&base_dir.join(file_name));
            if flat_candidate != rel_candidate && flat_candidate.is_file() {
                return (flat_candidate, cleaned_fallback, false);
            }
        }

        // Not found anywhere: keep the relative-resolved path and preserve original fallback.
        return (rel_candidate, cleaned_fallback, true);
    }

    // Case 2: Absolute path (legacy v1.0-v1.4 setlists or cross-drive tracks).
    // 2a. Primary (Option A): test the stored absolute path first.
    let abs_candidate = normalize_lexical(&cleaned_stored);
    if abs_candidate.is_file() {
        return (abs_candidate, cleaned_fallback, false);
    }

    // 2b. Fallback: resolve relative suffixes inside `base_dir` (longest suffix -> filename)
    //     so legacy setlists moved to USB drives (e.g. D:\ -> E:\) or network shares recover automatically.
    let (_, normals) = extract_root_and_normals(&abs_candidate);
    if !normals.is_empty() {
        for start in 0..normals.len() {
            let mut candidate = base_dir.to_path_buf();
            for seg in &normals[start..] {
                candidate.push(seg);
            }
            let candidate = normalize_lexical(&candidate);
            if candidate.is_file() {
                return (candidate, Some(abs_candidate), false);
            }
        }

        // Also try 1-level parent directory for sibling layouts (e.g. `Setlists/show.json` + `VS/01.mp3`),
        // requiring at least 2 segments (`folder/file`) to avoid false matches in unrelated parent folders.
        if let Some(parent_dir) = base_dir.parent() {
            if normals.len() >= 2 {
                for start in 0..=(normals.len() - 2) {
                    let mut candidate = parent_dir.to_path_buf();
                    for seg in &normals[start..] {
                        candidate.push(seg);
                    }
                    let candidate = normalize_lexical(&candidate);
                    if candidate.is_file() {
                        return (candidate, Some(abs_candidate), false);
                    }
                }
            }
        }
    }

    // 2c. Secondary fallback: check explicit `fallback_path` if present.
    if let Some(ref fb) = cleaned_fallback {
        if fb != &abs_candidate && fb.is_file() {
            return (fb.clone(), Some(abs_candidate), false);
        }
    }

    (abs_candidate, cleaned_fallback, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rn02_stopped_plays_immediately_and_playing_queues_next() {
        let mut q = ShowQueue::default();

        // 1. Player STOPPED: clicking/adding Song A starts playback immediately.
        let act1 = q.add_files(vec![PathBuf::from("song_a.mp3")], false);
        assert_eq!(act1, QueueAction::LoadAndPlay(0));
        assert_eq!(q.current_index, Some(0));

        // 2. Player PLAYING Song A: clicking/adding Song B MUST NOT interrupt Song A;
        //    Song B becomes Up Next (index 1) and triggers PreloadNext(1).
        let act2 = q.add_files(vec![PathBuf::from("song_b.wma")], true);
        assert_eq!(act2, QueueAction::PreloadNext(1));
        assert_eq!(q.current_index, Some(0));
        assert_eq!(q.entries[0].title, "song_a");
        assert_eq!(q.entries[1].title, "song_b");

        // 3. Player still PLAYING Song A: clicking Song C inserts right after Song A as Up Next.
        let act3 = q.add_files(vec![PathBuf::from("song_c.wav")], true);
        assert_eq!(act3, QueueAction::PreloadNext(1));
        assert_eq!(q.current_index, Some(0));
        assert_eq!(q.entries[1].title, "song_c");
        assert_eq!(q.entries[2].title, "song_b");
    }

    #[test]
    fn test_end_behavior_stop_at_end_vs_segue() {
        let mut q = ShowQueue::default();
        q.add_files(
            vec![PathBuf::from("a.wav"), PathBuf::from("b.wav"), PathBuf::from("c.wav")],
            false,
        );

        // Default is StopAtEnd: finishing song 0 arms song 1 without playing.
        assert_eq!(q.on_track_finished(), QueueAction::LoadArmed(1));
        assert_eq!(q.current_index, Some(1));

        // Switch to Segue: finishing song 1 immediately plays song 2.
        q.default_end_behavior = EndBehavior::Segue;
        assert_eq!(q.on_track_finished(), QueueAction::LoadAndPlay(2));
        assert_eq!(q.current_index, Some(2));
    }

    #[test]
    fn test_atomic_json_setlist_roundtrip_loads_stopped() {
        let mut q = ShowQueue::default();
        q.name = "Show Sábado".to_string();
        q.default_end_behavior = EndBehavior::Segue;
        q.add_files(vec![PathBuf::from("track1.mp3"), PathBuf::from("track2.mp4")], false);
        q.entries[0].trim_r_db = -2.5;
        q.entries[0].pitch_semitones = -2;
        q.entries[1].pitch_semitones = 3;
        q.entries[1].video_window = Some(false);

        assert!(!q.entries[0].is_video_file());
        assert!(q.entries[1].is_video_file());
        assert!(!q.entries[1].effective_video_window(true));
        q.entries[1].video_window = None;
        assert!(q.entries[1].effective_video_window(true));
        assert!(!q.entries[1].effective_video_window(false));
        q.entries[1].video_window = Some(false);

        let path = std::env::temp_dir().join("liveaudio_setlist_test.json");
        q.save_to_file(&path).expect("save setlist");

        let mut loaded = ShowQueue::default();
        let action = loaded.load_from_file(&path).expect("load setlist");
        let _ = fs::remove_file(&path);

        // Opening a saved setlist MUST arm (never auto-play!).
        assert_eq!(action, QueueAction::LoadArmed(0));
        assert_eq!(loaded.name, "Show Sábado");
        assert_eq!(loaded.default_end_behavior, EndBehavior::Segue);
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(loaded.entries[0].trim_r_db, -2.5);
        assert_eq!(loaded.entries[0].pitch_semitones, -2);
        assert_eq!(loaded.entries[1].pitch_semitones, 3);
        assert_eq!(loaded.entries[1].video_window, Some(false));

        // Backwards compatibility: legacy v1.0/v1.1 JSON without `pitch_semitones` or `video_window`.
        let legacy_json = r#"{
            "version": 1,
            "name": "Legacy",
            "default_end_behavior": "StopAtEnd",
            "entries": [{ "id": 1, "path": "old.wav", "title": "old", "trim_r_db": 0.0, "end_behavior": null }]
        }"#;
        let parsed: SetlistFile = serde_json::from_str(legacy_json).expect("legacy json must parse");
        assert_eq!(parsed.entries[0].pitch_semitones, 0);
        assert_eq!(parsed.entries[0].video_window, None);
    }

    #[test]
    fn test_hold_esperar_pauses_segue_and_resumes_on_click() {
        let mut q = ShowQueue::default();
        q.default_end_behavior = EndBehavior::Segue;
        q.add_files(
            vec![PathBuf::from("m1.wav"), PathBuf::from("m2.wav"), PathBuf::from("m3.wav")],
            false,
        );

        // Operator activates ESPERAR mid-song while m1 is playing.
        assert_eq!(q.toggle_hold_or_resume(true), QueueAction::None);
        assert!(q.hold_auto_advance);
        assert!(!q.waiting_for_resume);

        // m1 ends naturally: despite Segue mode, player holds at m2 (armed, not playing).
        assert_eq!(q.on_track_finished(), QueueAction::LoadArmed(1));
        assert_eq!(q.current_index, Some(1));
        assert!(q.waiting_for_resume);

        // Singer finishes talking -> operator clicks RETOMAR: immediately plays m2 and resumes Segue!
        assert_eq!(q.toggle_hold_or_resume(false), QueueAction::LoadAndPlay(1));
        assert!(!q.hold_auto_advance);
        assert!(!q.waiting_for_resume);

        // m2 ends naturally: now Segue fires m3 automatically again.
        assert_eq!(q.on_track_finished(), QueueAction::LoadAndPlay(2));
    }

    #[test]
    fn test_setlist_search_accent_and_case_insensitive_multi_token() {
        let mut q = ShowQueue::default();
        q.add_files(
            vec![
                PathBuf::from("01 - Coração Partido (Ao Vivo).mp3"),
                PathBuf::from("02 - Só Você.wma"),
                PathBuf::from("03 - Evidências_48k.wav"),
            ],
            false,
        );

        assert!(q.entries[0].matches_query(""));
        assert!(q.entries[0].matches_query("coracao"));
        assert!(q.entries[0].matches_query("CORA vivo"));
        assert!(!q.entries[0].matches_query("evidencias"));

        assert!(q.entries[1].matches_query("so voce"));
        assert!(q.entries[1].matches_query("VOCÊ"));

        assert!(q.entries[2].matches_query("evidencias wav"));
        assert!(!q.entries[2].matches_query("evidencias mp3"));
    }

    #[test]
    fn test_keyboard_playlist_navigation_step_end_and_filter() {
        let mut q = ShowQueue::default();
        q.add_files(
            vec![
                PathBuf::from("01 - Evidencias.wav"),
                PathBuf::from("02 - Coracao.wav"),
                PathBuf::from("03 - Castigo.wav"),
                PathBuf::from("04 - Pode Chorar.wav"),
                PathBuf::from("05 - Evidencias Acustico.wav"),
            ],
            false,
        );
        // Currently at index 0; stepping down slides cursor without changing current_index.
        assert_eq!(q.current_index, Some(0));
        let sel = q.step_visible(None, "", 1);
        assert_eq!(sel, Some(1));
        assert_eq!(q.current_index, Some(0));

        // Step down again and clamp at end.
        assert_eq!(q.step_visible(sel, "", 10), Some(4));
        // Step up from end.
        assert_eq!(q.step_visible(Some(4), "", -1), Some(3));
        // Jump straight to last & first song.
        assert_eq!(q.last_visible_index(""), Some(4));
        assert_eq!(q.first_visible_index(""), Some(0));

        // With search filter active ("evidencias" -> indices 0 and 4):
        assert_eq!(q.visible_indices("evidencias"), vec![0, 4]);
        assert_eq!(q.step_visible(Some(0), "evidencias", 1), Some(4));
        assert_eq!(q.step_visible(Some(4), "evidencias", -1), Some(0));
        assert_eq!(q.last_visible_index("evidencias"), Some(4));
    }

    fn make_temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "liveaudio_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn test_portable_relative_paths_save_and_move_folder() {
        let root = make_temp_test_dir("portable_move");
        let orig = root.join("orig");
        let orig_vs = orig.join("VS");
        let orig_sub = orig.join("Setlists");
        fs::create_dir_all(&orig_vs).unwrap();
        fs::create_dir_all(&orig_sub).unwrap();

        let track_same = orig_sub.join("01_same.wav");
        let track_nested = orig_sub.join("Sub").join("02_nested.mp3");
        let track_sibling = orig_vs.join("03_sibling.wma");
        fs::create_dir_all(track_nested.parent().unwrap()).unwrap();
        fs::write(&track_same, b"wav").unwrap();
        fs::write(&track_nested, b"mp3").unwrap();
        fs::write(&track_sibling, b"wma").unwrap();

        let mut q = ShowQueue::default();
        q.add_files(
            vec![track_same.clone(), track_nested.clone(), track_sibling.clone()],
            false,
        );

        let setlist_orig = orig_sub.join("show.json");
        q.save_to_file(&setlist_orig).expect("save portable setlist");

        // Saving MUST NOT mutate live in-memory paths (preserves active playback and caches).
        assert_eq!(q.entries[0].path, normalize_lexical(&track_same));
        assert_eq!(q.entries[1].path, normalize_lexical(&track_nested));
        assert_eq!(q.entries[2].path, normalize_lexical(&track_sibling));

        // Inspect raw JSON written to disk: portable relative `/` paths + absolute fallback_path.
        let raw_json = fs::read_to_string(&setlist_orig).unwrap();
        let disk_file: SetlistFile = serde_json::from_str(&raw_json).unwrap();
        assert_eq!(disk_file.entries[0].path, PathBuf::from("01_same.wav"));
        assert_eq!(disk_file.entries[1].path, PathBuf::from("Sub/02_nested.mp3"));
        assert_eq!(disk_file.entries[2].path, PathBuf::from("../VS/03_sibling.wma"));
        assert_eq!(disk_file.entries[0].fallback_path, Some(normalize_lexical(&track_same)));
        assert_eq!(disk_file.entries[1].fallback_path, Some(normalize_lexical(&track_nested)));
        assert_eq!(disk_file.entries[2].fallback_path, Some(normalize_lexical(&track_sibling)));

        // Simulate moving the entire show folder to a USB drive / network share and removing original files.
        let moved = root.join("pendrive_E");
        fs::create_dir_all(moved.join("VS")).unwrap();
        fs::create_dir_all(moved.join("Setlists").join("Sub")).unwrap();
        fs::copy(&setlist_orig, moved.join("Setlists").join("show.json")).unwrap();
        fs::copy(&track_same, moved.join("Setlists").join("01_same.wav")).unwrap();
        fs::copy(&track_nested, moved.join("Setlists").join("Sub").join("02_nested.mp3")).unwrap();
        fs::copy(&track_sibling, moved.join("VS").join("03_sibling.wma")).unwrap();
        fs::remove_dir_all(&orig).unwrap();

        let mut loaded = ShowQueue::default();
        let act = loaded
            .load_from_file(&moved.join("Setlists").join("show.json"))
            .expect("load moved setlist");
        assert_eq!(act, QueueAction::LoadArmed(0));
        assert!(loaded.entries.iter().all(|e| !e.missing_on_disk));
        assert_eq!(
            loaded.entries[0].path,
            normalize_lexical(&moved.join("Setlists").join("01_same.wav"))
        );
        assert_eq!(
            loaded.entries[1].path,
            normalize_lexical(&moved.join("Setlists").join("Sub").join("02_nested.mp3"))
        );
        assert_eq!(
            loaded.entries[2].path,
            normalize_lexical(&moved.join("VS").join("03_sibling.wma"))
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_fallback_relative_to_absolute_and_flattened_folder() {
        let root = make_temp_test_dir("rel_fallback");
        let orig = root.join("orig");
        let orig_vs = orig.join("VS");
        fs::create_dir_all(&orig_vs).unwrap();

        let track1 = orig_vs.join("01_song.wav");
        fs::write(&track1, b"wav1").unwrap();

        let mut q = ShowQueue::default();
        q.add_files(vec![track1.clone()], false);
        let orig_json = orig.join("show.json");
        q.save_to_file(&orig_json).unwrap();

        // Fallback 1 (relative -> absolute): copy ONLY the `.json` to another folder while audio stays in `orig/VS`.
        let desktop = root.join("desktop_only_json");
        fs::create_dir_all(&desktop).unwrap();
        let desktop_json = desktop.join("show.json");
        fs::copy(&orig_json, &desktop_json).unwrap();

        let mut loaded_abs_fb = ShowQueue::default();
        loaded_abs_fb.load_from_file(&desktop_json).unwrap();
        assert!(!loaded_abs_fb.entries[0].missing_on_disk);
        assert_eq!(loaded_abs_fb.entries[0].path, normalize_lexical(&track1));

        // Fallback 2 (flattened folder): original is deleted, but file sits directly beside the `.json`.
        let flat = root.join("flat_usb");
        fs::create_dir_all(&flat).unwrap();
        let flat_json = flat.join("show.json");
        let flat_track = flat.join("01_song.wav");
        fs::copy(&orig_json, &flat_json).unwrap();
        fs::copy(&track1, &flat_track).unwrap();
        fs::remove_dir_all(&orig).unwrap();

        let mut loaded_flat = ShowQueue::default();
        loaded_flat.load_from_file(&flat_json).unwrap();
        assert!(!loaded_flat.entries[0].missing_on_disk);
        assert_eq!(loaded_flat.entries[0].path, normalize_lexical(&flat_track));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_fallback_legacy_absolute_to_relative_and_option_a_priority() {
        let root = make_temp_test_dir("legacy_abs_fallback");
        let usb = root.join("usb_show");
        let usb_vs = usb.join("VS");
        let external = root.join("external_bank");
        fs::create_dir_all(&usb_vs).unwrap();
        fs::create_dir_all(&external).unwrap();

        let usb_track1 = usb_vs.join("01_intro.wav");
        let usb_track2 = usb.join("02_abertura.mp3");
        let usb_track3_copy = usb.join("03_vinheta.wav");
        let external_track3 = external.join("03_vinheta.wav");
        fs::write(&usb_track1, b"1").unwrap();
        fs::write(&usb_track2, b"2").unwrap();
        fs::write(&usb_track3_copy, b"3_usb").unwrap();
        fs::write(&external_track3, b"3_ext").unwrap();

        let missing_abs_1 = root
            .join("nonexistent_pc")
            .join("Shows")
            .join("Sexta")
            .join("VS")
            .join("01_intro.wav");
        let missing_abs_2 = root
            .join("nonexistent_pc")
            .join("Shows")
            .join("02_abertura.mp3");

        let legacy_file = SetlistFile {
            version: 1,
            name: "Legacy Show".to_string(),
            default_end_behavior: EndBehavior::StopAtEnd,
            entries: vec![
                SetlistEntry {
                    id: 1,
                    kind: EntryKind::Song,
                    path: missing_abs_1,
                    fallback_path: None,
                    title: "01_intro".to_string(),
                    trim_r_db: 0.0,
                    trim_l_db: 0.0,
                    pitch_semitones: 0,
                    end_behavior: None,
                    video_window: None,
                    cached_duration_sec: None,
                    metadata: None,
                    missing_on_disk: false,
                },
                SetlistEntry {
                    id: 2,
                    kind: EntryKind::Song,
                    path: missing_abs_2,
                    fallback_path: None,
                    title: "02_abertura".to_string(),
                    trim_r_db: 0.0,
                    trim_l_db: 0.0,
                    pitch_semitones: 0,
                    end_behavior: None,
                    video_window: None,
                    cached_duration_sec: None,
                    metadata: None,
                    missing_on_disk: false,
                },
                SetlistEntry {
                    id: 3,
                    kind: EntryKind::Song,
                    path: external_track3.clone(),
                    fallback_path: None,
                    title: "03_vinheta".to_string(),
                    trim_r_db: 0.0,
                    trim_l_db: 0.0,
                    pitch_semitones: 0,
                    end_behavior: None,
                    video_window: None,
                    cached_duration_sec: None,
                    metadata: None,
                    missing_on_disk: false,
                },
            ],
        };

        let legacy_json = usb.join("legacy.json");
        fs::write(&legacy_json, serde_json::to_string_pretty(&legacy_file).unwrap()).unwrap();

        let mut loaded = ShowQueue::default();
        loaded.load_from_file(&legacy_json).expect("load legacy setlist");
        assert!(loaded.entries.iter().all(|e| !e.missing_on_disk));

        // Track 1 & 2 failed absolute lookup and recovered via relative suffixes inside `usb`.
        assert_eq!(loaded.entries[0].path, normalize_lexical(&usb_track1));
        assert_eq!(loaded.entries[1].path, normalize_lexical(&usb_track2));
        // Track 3 exists at its stored absolute path -> Option A keeps the absolute path!
        assert_eq!(loaded.entries[2].path, normalize_lexical(&external_track3));

        // Re-saving upgrades the setlist to portable relative paths automatically.
        loaded.save_to_file(&legacy_json).unwrap();
        let resaved: SetlistFile =
            serde_json::from_str(&fs::read_to_string(&legacy_json).unwrap()).unwrap();
        assert_eq!(resaved.entries[0].path, PathBuf::from("VS/01_intro.wav"));
        assert_eq!(resaved.entries[1].path, PathBuf::from("02_abertura.mp3"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_offline_resave_preserves_relative_and_fallback_path() {
        let root = make_temp_test_dir("offline_resave");
        let json_path = root.join("offline.json");
        let original_abs = root.join("absent_origin").join("VS").join("01.wav");

        let seed = SetlistFile {
            version: 1,
            name: "Offline".to_string(),
            default_end_behavior: EndBehavior::StopAtEnd,
            entries: vec![SetlistEntry {
                id: 1,
                kind: EntryKind::Song,
                path: PathBuf::from("VS/01.wav"),
                fallback_path: Some(original_abs.clone()),
                title: "01".to_string(),
                trim_r_db: 0.0,
                trim_l_db: 0.0,
                pitch_semitones: 0,
                end_behavior: None,
                video_window: None,
                cached_duration_sec: None,
                metadata: None,
                missing_on_disk: true,
            }],
        };
        fs::write(&json_path, serde_json::to_string_pretty(&seed).unwrap()).unwrap();

        let mut q = ShowQueue::default();
        q.load_from_file(&json_path).unwrap();
        assert!(q.entries[0].missing_on_disk);

        // Re-saving while offline must preserve both `VS/01.wav` and the original `fallback_path`.
        q.save_to_file(&json_path).unwrap();
        let after: SetlistFile =
            serde_json::from_str(&fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(after.entries[0].path, PathBuf::from("VS/01.wav"));
        assert_eq!(after.entries[0].fallback_path, Some(normalize_lexical(&original_abs)));

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_drive_case_cross_drive_and_unc_portability() {
        // Verbatim prefix stripping for local drives and UNC network shares.
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Shows\01.wav")),
            PathBuf::from(r"C:\Shows\01.wav")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\PC-MESA\Shows\VS\01.mp3")),
            PathBuf::from(r"\\PC-MESA\Shows\VS\01.mp3")
        );

        // Case-insensitive drive & folder comparison on Windows.
        assert_eq!(
            make_portable_relative(
                Path::new(r"c:\Shows\Sexta"),
                Path::new(r"C:\shows\sexta\VS\01.wav")
            ),
            Some(PathBuf::from("VS/01.wav"))
        );

        // Cross-drive returns None -> prepare_entry_for_save falls back to absolute path.
        assert_eq!(
            make_portable_relative(Path::new(r"E:\Show"), Path::new(r"C:\BancoVS\01.wav")),
            None
        );
        let cross_entry = SetlistEntry {
            id: 1,
            kind: EntryKind::Song,
            path: PathBuf::from(r"C:\BancoVS\01.wav"),
            fallback_path: None,
            title: "01".to_string(),
            trim_r_db: 0.0,
            trim_l_db: 0.0,
            pitch_semitones: 0,
            end_behavior: None,
            video_window: None,
            cached_duration_sec: None,
            metadata: None,
            missing_on_disk: false,
        };
        let saved_cross = prepare_entry_for_save(&cross_entry, Path::new(r"E:\Show"));
        assert_eq!(saved_cross.path, PathBuf::from(r"C:\BancoVS\01.wav"));
        assert_eq!(saved_cross.fallback_path, None);

        // Same UNC share (with verbatim prefix and mixed casing) produces portable relative path.
        assert_eq!(
            make_portable_relative(
                Path::new(r"\\?\UNC\PC-MESA\Shows\Setlists"),
                Path::new(r"\\pc-mesa\shows\VS\01.mp3")
            ),
            Some(PathBuf::from("../VS/01.mp3"))
        );

        // Different UNC shares cannot be relativized -> returns None (fallback to absolute).
        assert_eq!(
            make_portable_relative(
                Path::new(r"\\PC-MESA\ShareA\Show"),
                Path::new(r"\\PC-MESA\ShareB\01.mp3")
            ),
            None
        );
    }

    #[test]
    fn test_audio_cue_insert_between_songs_defaults_stop_search_edit_and_json_roundtrip() {
        let mut q = ShowQueue::default();
        q.default_end_behavior = EndBehavior::Segue;
        q.add_files(vec![PathBuf::from("song1.wav"), PathBuf::from("song2.wav")], false);
        assert_eq!(q.current_index, Some(0));

        // Insert a spoken L-only cue between song1 (idx 0) and song2 (idx 1) while playing song1.
        let (cue_idx, act) = q.insert_audio_cue(
            String::new(),
            "Trocar violão para Ré, entrar no quatro - sem pausa".to_string(),
            1.25,
            Some(0),
            true,
        );
        assert_eq!(cue_idx, 1);
        assert_eq!(act, QueueAction::PreloadNext(1));
        assert_eq!(q.current_index, Some(0), "inserting after active song must keep active index");
        assert!(q.entries[1].is_audio_cue());
        assert!(!q.entries[1].missing_on_disk);
        assert_eq!(
            q.entries[1].end_behavior,
            Some(EndBehavior::StopAtEnd),
            "new audio cues must default to StopAtEnd"
        );
        assert_eq!(
            q.entries[1].cue_text(),
            Some("Trocar violão para Ré, entrar no quatro - sem pausa")
        );
        assert!((q.entries[1].cue_speaking_rate() - 1.25).abs() < 1e-6);

        // Search must match cue text (case-insensitive & accent-insensitive).
        assert!(q.entries[1].matches_query("violao re"));
        assert!(q.entries[1].matches_query("quatro pausa"));
        assert!(!q.entries[1].matches_query("bateria"));

        // Finishing song1 (in global Segue) fires the cue; finishing the cue stops at song2 by default!
        assert_eq!(q.on_track_finished(), QueueAction::LoadAndPlay(1));
        assert_eq!(q.current_index, Some(1));
        assert_eq!(q.effective_end_behavior_for_current(), EndBehavior::StopAtEnd);
        assert_eq!(q.on_track_finished(), QueueAction::LoadArmed(2));
        assert_eq!(q.current_index, Some(2));

        // Edit the cue text, title, rate, and trim_l_db.
        assert!(q.update_audio_cue(
            1,
            "Troca de Violão".to_string(),
            "Atenção banda, afinação em Ré".to_string(),
            1.0
        ));
        q.entries[1].trim_l_db = 2.5;
        assert_eq!(q.entries[1].title, "Troca de Violão");
        assert_eq!(q.entries[1].cue_text(), Some("Atenção banda, afinação em Ré"));

        // Save and reload JSON: cue must roundtrip intact with missing_on_disk == false.
        let path = make_temp_test_dir("cue_roundtrip").join("show_with_cue.json");
        q.save_to_file(&path).expect("save setlist with cue");

        let mut loaded = ShowQueue::default();
        let load_act = loaded.load_from_file(&path).expect("load setlist with cue");
        let _ = fs::remove_dir_all(path.parent().unwrap());

        assert_eq!(load_act, QueueAction::LoadArmed(0));
        assert_eq!(loaded.entries.len(), 3);
        assert!(!loaded.entries[0].is_audio_cue());
        assert!(loaded.entries[1].is_audio_cue());
        assert!(!loaded.entries[1].missing_on_disk);
        assert_eq!(loaded.entries[1].title, "Troca de Violão");
        assert_eq!(
            loaded.entries[1].cue_text(),
            Some("Atenção banda, afinação em Ré")
        );
        assert_eq!(loaded.entries[1].end_behavior, Some(EndBehavior::StopAtEnd));
        assert!((loaded.entries[1].trim_l_db - 2.5).abs() < 1e-6);
        assert!((loaded.entries[1].cue_speaking_rate() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_show_duration_estimate_eta_and_formatting() {
        let mut q = ShowQueue::default();
        q.default_end_behavior = EndBehavior::Segue;
        q.add_files(
            vec![
                PathBuf::from("song1.wav"),
                PathBuf::from("song2.wav"),
                PathBuf::from("missing.wav"),
            ],
            false,
        );
        // Mark song1 & song2 as present with known durations; leave missing.wav missing.
        q.entries[0].missing_on_disk = false;
        q.entries[0].cached_duration_sec = Some(200.0);
        q.entries[0].metadata = Some(TrackMetadata {
            path: PathBuf::from("song1.wav"),
            title: "song1".to_string(),
            codec: "WAV".to_string(),
            original_sample_rate: 48_000,
            sample_rate: 48_000,
            original_channels: 2,
            duration_sec: 200.0,
            trimmed_duration_sec: 190.0,
            pitch_semitones: 0,
            is_lossy: false,
            was_resampled: false,
            is_mono_warning: false,
        });
        q.entries[1].missing_on_disk = false;
        q.entries[1].cached_duration_sec = Some(240.0);
        q.entries[2].missing_on_disk = true;

        // Insert a CueText (defaults to StopAtEnd) between song1 (idx 0) and song2 (idx 2).
        q.insert_audio_cue(
            "Aviso".to_string(),
            "Trocar violão agora".to_string(),
            1.0,
            Some(0),
            false,
        );
        q.entries[1].cached_duration_sec = Some(5.0);

        // Layout: [0: song1 (190s trimmed, Segue -> +3s gap)]
        //         [1: cue   (5s, StopAtEnd -> +0s gap)]
        //         [2: song2 (240s, Segue -> +3s gap)]
        //         [3: missing (None)]
        // Total = 190 + 3 + 5 + 0 + 240 + 3 = 441s.
        q.current_index = Some(0);
        let sum = q.estimate_show_duration(true, 3.0, 40.0, None);
        assert!((sum.total_sec - 441.0).abs() < 1e-6, "got {}", sum.total_sec);
        assert!(
            (sum.remaining_sec - 401.0).abs() < 1e-6,
            "got {}",
            sum.remaining_sec
        );
        assert_eq!(sum.pending_probe_count, 0);
        assert_eq!(sum.missing_count, 1);

        // When trim_trailing_silence is false, song1 contributes 200s -> total 451s.
        let sum_untrimmed = q.estimate_show_duration(false, 3.0, 0.0, None);
        assert!((sum_untrimmed.total_sec - 451.0).abs() < 1e-6);

        // Mid-show on song2 (idx 2) with active 2.5s countdown gap before it starts:
        // remaining = 2.5 (active gap) + 240 (song2) + 3 (segue gap to idx 3) = 245.5s.
        q.current_index = Some(2);
        let sum_gap = q.estimate_show_duration(true, 3.0, 0.0, Some(2.5));
        assert!(
            (sum_gap.remaining_sec - 245.5).abs() < 1e-6,
            "got {}",
            sum_gap.remaining_sec
        );

        // Formatting: < 1h -> MM:SS, >= 1h -> HH:MM:SS.
        assert_eq!(format_duration_hms(441.0), "07:21");
        assert_eq!(format_duration_hms(4710.0), "01:18:30");

        // ETA calculation including midnight wrap-around!
        assert_eq!(compute_eta_hh_mm(21, 15, 0, 45.0 * 60.0), (22, 0));
        assert_eq!(compute_eta_hh_mm(23, 50, 0, 35.0 * 60.0), (0, 25));
    }
}
