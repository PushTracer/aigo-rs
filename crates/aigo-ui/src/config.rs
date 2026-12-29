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

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneRule {
    pub start: u16,
    pub end: u16,
    pub app: Option<String>,
    pub preset: Option<String>,
    pub brightness: Option<u8>,
    pub playlist: Vec<PathBuf>,
    pub seconds: u64,
}

/// Serializable application settings stored at `%APPDATA%\aigo-rs\config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub auto_check_updates: bool,
    /// Ctrl+Alt+<letter> for the three presets, in menu order. Unset by default.
    pub preset_hotkeys: Option<[char; 3]>,
    pub temperature_alert_c: Option<u8>,
    pub last_temperature_alert_c: u8,
    pub scenes_enabled: bool,
    pub scenes: Vec<SceneRule>,
    pub network_adapter: Option<String>,
    pub sensor_sources: std::collections::BTreeMap<String, String>,
    pub gpu_id: Option<String>,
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
            schema_version: 1,
            auto_check_updates: true,
            preset_hotkeys: None,
            temperature_alert_c: None,
            last_temperature_alert_c: 85,
            scenes_enabled: false,
            scenes: vec![],
            network_adapter: None,
            sensor_sources: Default::default(),
            gpu_id: None,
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

    fn parse(text: &str) -> Result<Self, String> {
        let mut cfg: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if cfg.schema_version > 1 {
            return Err("unsupported config version".into());
        }
        cfg.schema_version = 1;
        if !matches!(cfg.rotation, 0 | 90 | 180 | 270) || cfg.brightness > 100 {
            return Err("invalid display configuration".into());
        }
        if cfg
            .temperature_alert_c
            .is_some_and(|t| !(40..=115).contains(&t))
            || !(40..=115).contains(&cfg.last_temperature_alert_c)
        {
            return Err("invalid temperature threshold".into());
        }
        if let Some(keys) = &mut cfg.preset_hotkeys {
            for key in keys.iter_mut() {
                key.make_ascii_uppercase();
            }
            if keys
                .iter()
                .enumerate()
                .any(|(i, k)| !k.is_ascii_alphanumeric() || keys[..i].contains(k))
            {
                return Err("preset hotkeys must be distinct ASCII letters or digits".into());
            }
        }
        if cfg.sensor_sources.iter().any(|(key, value)| {
            !matches!(
                key.as_str(),
                "cpu_temp_c"
                    | "cpu_power_w"
                    | "cpu_fan_rpm"
                    | "pump_rpm"
                    | "gpu_hotspot_c"
                    | "ssd_temp_c"
                    | "game_fps"
                    | "gpu_temp_c"
                    | "gpu_usage_pct"
            ) || !aigo_telemetry::shared_mem::valid_source(value)
        }) {
            return Err("invalid external sensor source".into());
        }
        if cfg.scenes.len() > 64
            || cfg.scenes.iter().any(|s| {
                s.start >= 1440
                    || s.end >= 1440
                    || s.brightness.is_some_and(|n| n > 100)
                    || s.app
                        .as_ref()
                        .is_some_and(|n| n.is_empty() || n.contains(['/', char::from(92), ':']))
                    || s.preset
                        .as_ref()
                        .is_some_and(|id| aigo_render::find_preset(id).is_none())
                    || s.playlist.len() > 256
                    || s.playlist.iter().any(|p| {
                        !p.is_absolute()
                            || p.to_string_lossy().starts_with([char::from(92), '/'])
                            || aigo_media::MediaKind::from_path(p).is_none()
                    })
            })
        {
            return Err("invalid local scene".into());
        }
        Ok(cfg)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|_| Self {
            auto_check_updates: false,
            ..Self::default()
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        Self::parse(&json)?;
        aigo_media::storage::save_json(path, &json, |s| Self::parse(s).map(|_| ()))
    }
}

#[test]
fn update_preference_migration() {
    assert!(AppConfig::default().auto_check_updates);
    assert!(AppConfig::parse("{}").unwrap().auto_check_updates);
    assert!(
        !AppConfig::parse(r#"{"auto_check_updates":false}"#)
            .unwrap()
            .auto_check_updates
    );
    assert!(AppConfig::parse(r#"{"schema_version":2}"#).is_err());
}

#[test]
fn corrupt_settings_fail_closed() {
    let path = std::env::temp_dir().join(format!("bad-aigo-{}.json", std::process::id()));
    fs::write(&path, "{").unwrap();
    let cfg = AppConfig::load_or_default(&path);
    assert!(!cfg.auto_check_updates);
    assert!(cfg.save(&path).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{");
    fs::remove_file(path).unwrap();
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

#[test]
fn validates_opt_in_shortcuts() {
    assert!(AppConfig::default().preset_hotkeys.is_none());
    assert!(AppConfig::parse(r#"{"preset_hotkeys":["a","A","3"]}"#).is_err());
    assert!(AppConfig::parse(r#"{"preset_hotkeys":["a","中","3"]}"#).is_err());
    assert_eq!(
        AppConfig::parse(r#"{"preset_hotkeys":["a","B","3"]}"#)
            .unwrap()
            .preset_hotkeys,
        Some(['A', 'B', '3'])
    );
}
#[test]
fn invalid_alert_is_rejected() {
    assert!(AppConfig::parse(r#"{"temperature_alert_c":0}"#).is_err());
    assert_eq!(
        AppConfig::parse(r#"{"temperature_alert_c":85}"#)
            .unwrap()
            .temperature_alert_c,
        Some(85)
    );
}
