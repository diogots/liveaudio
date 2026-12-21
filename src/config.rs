//! Persistent application preferences & last session state (RNF-08).
//! Stored atomically at `%LOCALAPPDATA%\LiveAudio\config.json`.

use crate::audio::WasapiMode;
use crate::setlist::EndBehavior;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub selected_device_id: Option<String>,
    pub wasapi_mode: WasapiMode,
    pub gain_l_db: f32,
    pub gain_r_db: f32,
    pub default_end_behavior: EndBehavior,
    pub show_soundcheck_panel: bool,
    pub last_setlist_path: Option<PathBuf>,
    #[serde(default = "default_true")]
    pub trim_trailing_silence: bool,
    #[serde(default = "default_true")]
    pub tts_preroll_enabled: bool,
    #[serde(default)]
    pub inter_song_gap_sec: f32,
    #[serde(default = "default_true")]
    pub show_video_window: bool,
    #[serde(default)]
    pub video_window_pos: Option<[f32; 2]>,
    #[serde(default)]
    pub video_window_size: Option<[f32; 2]>,
    #[serde(default)]
    pub video_window_fullscreen: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            selected_device_id: None,
            wasapi_mode: WasapiMode::Exclusive,
            gain_l_db: 0.0,
            gain_r_db: 0.0,
            default_end_behavior: EndBehavior::StopAtEnd,
            show_soundcheck_panel: true,
            last_setlist_path: None,
            trim_trailing_silence: true,
            tts_preroll_enabled: true,
            inter_song_gap_sec: 0.0,
            show_video_window: true,
            video_window_pos: None,
            video_window_size: None,
            video_window_fullscreen: false,
        }
    }
}

impl AppConfig {
    fn config_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("LiveAudio").join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let Ok(json) = serde_json::to_string_pretty(self) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, json).is_ok() {
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
            let _ = fs::rename(&tmp, &path);
        }
    }
}
