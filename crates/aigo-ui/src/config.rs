//! Persistent JSON configuration for the AIGO-RS desktop client.

use std::fs;
use std::path::{Path, PathBuf};

use aigo_proto::R360_PID;
use aigo_telemetry::{SampleRate, TempUnit};
use serde::{Deserialize, Serialize};

use crate::i18n::Language;

fn default_video_fps() -> u8 {
    24
}

/// Serializable application settings stored at `%APPDATA%\aigo-rs\config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub language: Language,
    pub temp_unit: TempUnit,
    pub sample_rate: SampleRate,
    pub active_theme_id: String,
    pub active_mirx_path: Option<PathBuf>,
    pub brightness: u8,
    pub rotation: u16,
    pub timeout_secs: u32,
    pub display_in_sleep: bool,
    pub mode: u8,
    pub sleep_on_lock: bool,
    pub autostart: bool,
    pub minimize_to_tray: bool,
    #[serde(default = "default_video_fps")]
    pub video_fps: u8,
    pub target_pid: u16,
    pub theme_dir: PathBuf,
    pub media_dir: PathBuf,
}

impl Default for AppConfig {
    fn default() -> Self {
        let base = default_data_dir();
        Self {
            language: Language::ZhCn,
            temp_unit: TempUnit::Celsius,
            sample_rate: SampleRate::Mid,
            active_theme_id: "cyber_telemetry".to_string(),
            active_mirx_path: None,
            brightness: 100,
            rotation: 0,
            timeout_secs: 60,
            display_in_sleep: false,
            mode: 0,
            sleep_on_lock: true,
            autostart: false,
            minimize_to_tray: true,
            video_fps: default_video_fps(),
            target_pid: R360_PID,
            theme_dir: base.join("themes"),
            media_dir: base.join("media"),
        }
    }
}

impl AppConfig {
    pub fn default_config_path() -> PathBuf {
        default_data_dir().join("config.json")
    }

    pub fn load_or_default(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create config dir {}: {e}", parent.display()))?;
            }
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize config: {e}"))?;
        fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
    }
}

fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("aigo-rs");
        }
    }
    PathBuf::from("aigo-rs-data")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_without_video_fps_defaults_to_24() {
        let legacy = r#"{
            "language": "ZhCn",
            "temp_unit": "Celsius",
            "sample_rate": "Mid",
            "active_theme_id": "cyber_telemetry",
            "active_mirx_path": null,
            "brightness": 100,
            "rotation": 0,
            "timeout_secs": 60,
            "display_in_sleep": false,
            "mode": 0,
            "sleep_on_lock": true,
            "autostart": false,
            "minimize_to_tray": true,
            "target_pid": 285,
            "theme_dir": "themes",
            "media_dir": "media"
        }"#;
        let cfg: AppConfig = serde_json::from_str(legacy).expect("legacy config parses");
        assert_eq!(cfg.video_fps, 24);
    }
}
