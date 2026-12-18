//! Persistent application preferences & last session state (RNF-08).
//! Stored atomically at `%LOCALAPPDATA%\LiveAudio\config.json`.

use crate::audio::WasapiMode;
use crate::setlist::EndBehavior;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub selected_device_id: Option<String>,
    pub wasapi_mode: WasapiMode,
    pub gain_l_db: f32,
    pub gain_r_db: f32,
    pub default_end_behavior: EndBehavior,
    pub show_soundcheck_panel: bool,
    pub last_setlist_path: Option<PathBuf>,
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
