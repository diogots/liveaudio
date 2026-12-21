//! Setlist, Execution Queue (RN-02) and Atomic JSON Persistence (RF-02, RF-06, RF-08, RNF-08).

use crate::audio::TrackMetadata;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Behavior when the active song reaches its natural end (RF-08 / RN-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndBehavior {
    /// Stop cleanly at end and arm the next track in queue without auto-playing (safe default).
    StopAtEnd,
    /// Immediately play the next track in queue when the current track ends.
    Segue,
}

/// Single song entry inside the show setlist / execution queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetlistEntry {
    pub id: u64,
    pub path: PathBuf,
    pub title: String,
    /// Per-song VS (channel R) trim in dB (-12.0 .. +6.0 dB) (RF-05).
    pub trim_r_db: f32,
    /// Per-song VS (channel R) pitch transposition in semitones (-6 .. +6; 0 = original).
    #[serde(default)]
    pub pitch_semitones: i8,
    /// Optional per-song override for EndBehavior; falls back to setlist default if None.
    pub end_behavior: Option<EndBehavior>,
    /// Optional per-song override for MP4 video window (`None` = inherit global, `Some(true/false)` = override).
    #[serde(default)]
    pub video_window: Option<bool>,
    /// Cached metadata populated once decoded.
    #[serde(skip)]
    pub metadata: Option<TrackMetadata>,
    #[serde(skip)]
    pub missing_on_disk: bool,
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
    /// Returns true when all whitespace-separated query tokens match this song's title
    /// or filename (case-insensitive and accent-insensitive).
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

        let normalized_query = normalize_search_text(trimmed);
        normalized_query
            .split_whitespace()
            .all(|token| haystack_title.contains(token) || haystack_file.contains(token))
    }

    /// Returns true if this entry points to a supported video container (`.mp4` / `.m4v`).
    pub fn is_video_file(&self) -> bool {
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
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Faixa sem nome")
            .to_string();
        let missing_on_disk = !path.is_file();
        SetlistEntry {
            id,
            path,
            title,
            trim_r_db: 0.0,
            pitch_semitones: 0,
            end_behavior: None,
            video_window: None,
            metadata: None,
            missing_on_disk,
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
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let payload = SetlistFile {
            version: 1,
            name: self.name.clone(),
            default_end_behavior: self.default_end_behavior,
            entries: self.entries.clone(),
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
    pub fn load_from_file(&mut self, path: &Path) -> Result<QueueAction, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Falha ao ler setlist '{}': {e}", path.display()))?;
        let mut parsed: SetlistFile = serde_json::from_str(&raw)
            .map_err(|e| format!("JSON de setlist inválido: {e}"))?;

        let mut max_id = 0u64;
        for entry in &mut parsed.entries {
            if entry.id == 0 {
                max_id += 1;
                entry.id = max_id;
            } else {
                max_id = max_id.max(entry.id);
            }
            entry.pitch_semitones = entry.pitch_semitones.clamp(-6, 6);
            entry.missing_on_disk = !entry.path.is_file();
            entry.metadata = None;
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
}
