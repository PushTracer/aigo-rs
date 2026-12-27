//! Track A visual JSON OSD theme schema, presets, and file import/export helpers.

use std::fs;
use std::path::Path;

use aigo_media::{CaptureRegion, CropSetting};
use serde::{Deserialize, Serialize};

/// Background layer rendered beneath OSD widgets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum BackgroundSpec {
    Solid { rgb: [u8; 3] },
    Gradient { top: [u8; 3], bottom: [u8; 3] },
    Image { path: String, crop: CropSetting },
    Gif { path: String, crop: CropSetting },
    Video { path: String, crop: CropSetting },
    ScreenCapture { region: CaptureRegion },
}

/// Supported OSD widget kinds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WidgetKind {
    Label {
        text: String,
        font_size: u16,
        color: [u8; 3],
    },
    Metric {
        key: String,
        prefix: String,
        suffix: String,
        font_size: u16,
        color: [u8; 3],
    },
    ProgressBar {
        key: String,
        fill_color: [u8; 3],
        track_color: [u8; 3],
        border_radius: u16,
    },
    ArcGauge {
        key: String,
        label: String,
        color: [u8; 3],
        track_color: [u8; 3],
        thickness: u16,
    },
    Clock {
        show_seconds: bool,
        font_size: u16,
        color: [u8; 3],
    },
    Sparkline {
        key: String,
        color: [u8; 3],
        fill_alpha: u8,
    },
    Rect {
        color: [u8; 3],
        alpha: u8,
        border_color: Option<[u8; 3]>,
        border_radius: u16,
    },
}

fn default_true() -> bool {
    true
}

/// Single positioned widget in a [`ThemeManifest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OsdWidget {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub visible: bool,
    pub z_index: i32,
    #[serde(default)]
    pub font_family: String,
    #[serde(default = "default_true")]
    pub bold: bool,
    pub kind: WidgetKind,
}

/// Serializable Track A theme definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeManifest {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub rotation: u16,
    pub target_fps: u8,
    pub background: BackgroundSpec,
    pub osd_enabled: bool,
    pub widgets: Vec<OsdWidget>,
}

impl ThemeManifest {
    pub fn save_to_json_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create theme dir {}: {e}", parent.display()))?;
            }
        }
        let json = self.export_bundle_json()?;
        fs::write(path, json).map_err(|e| format!("failed to write {}: {e}", path.display()))
    }

    pub fn load_from_json_file(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::import_bundle_json(&text)
    }

    pub fn export_bundle_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("theme serialize failed: {e}"))
    }

    pub fn import_bundle_json(json: &str) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_str(json).map_err(|e| format!("theme deserialize failed: {e}"))?;
        if manifest.width == 0 || manifest.height == 0 {
            return Err("theme width/height must be positive".to_string());
        }
        // EditorSave uses this ID as a Windows filename under the theme directory.
        // Reject path components, drive prefixes, ADS and DOS device aliases.
        let id = &manifest.id;
        let stem = id.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n));
        if id.trim().is_empty()
            || id.ends_with(['.', ' '])
            || id.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
            || id.chars().any(char::is_control)
            || reserved
        {
            return Err("theme id must be a safe filename without a path".into());
        }
        Ok(manifest)
    }

    /// Returns all visible widgets sorted by `z_index` ascending.
    pub fn visible_widgets_sorted(&self) -> Vec<&OsdWidget> {
        let mut out: Vec<&OsdWidget> = self.widgets.iter().filter(|w| w.visible).collect();
        out.sort_by_key(|w| w.z_index);
        out
    }

    /// Computes the exact set of telemetry collectors required by this theme's visible widgets.
    pub fn required_telemetry_mask(&self) -> aigo_telemetry::TelemetryMask {
        use aigo_telemetry::TelemetryMask;
        if !self.osd_enabled {
            return TelemetryMask::NONE;
        }
        let mut mask = TelemetryMask::NONE;
        for w in self.widgets.iter().filter(|w| w.visible) {
            mask |= match &w.kind {
                WidgetKind::Clock { .. } => TelemetryMask::CLOCK,
                WidgetKind::Metric { key, .. }
                | WidgetKind::ProgressBar { key, .. }
                | WidgetKind::ArcGauge { key, .. } => TelemetryMask::for_metric_key(key),
                WidgetKind::Sparkline { key, .. } => {
                    TelemetryMask::for_metric_key(key) | TelemetryMask::HISTORY
                }
                WidgetKind::Label { .. } | WidgetKind::Rect { .. } => TelemetryMask::NONE,
            };
        }
        mask
    }
}

/// Returns a built-in preset by short id (`cyber`, `minimal`, `clock`).
pub fn find_preset(id: &str) -> Option<ThemeManifest> {
    match id {
        "cyber" | "cyber_telemetry" => Some(preset_cyber_telemetry()),
        "minimal" | "minimal_ring" => Some(preset_minimal_ring()),
        "clock" | "clean_clock" => Some(preset_clean_clock()),
        _ => None,
    }
}

/// Built-in Preset 1: High-contrast 320x320 Cyber Telemetry dashboard.
pub fn preset_cyber_telemetry() -> ThemeManifest {
    ThemeManifest {
        schema_version: 1,
        id: "cyber_telemetry".to_string(),
        name: "Cyber Telemetry".to_string(),
        width: 320,
        height: 320,
        rotation: 0,
        target_fps: 2,
        background: BackgroundSpec::Gradient {
            top: [10, 18, 30],
            bottom: [4, 8, 16],
        },
        osd_enabled: true,
        widgets: vec![
            // Outer accent frame
            OsdWidget {
                id: "bg_frame".to_string(),
                x: 8,
                y: 8,
                w: 304,
                h: 304,
                visible: true,
                z_index: 0,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Rect {
                    color: [12, 22, 36],
                    alpha: 180,
                    border_color: Some([0, 200, 255]),
                    border_radius: 20,
                },
            },
            // Header brand + time
            OsdWidget {
                id: "brand_label".to_string(),
                x: 24,
                y: 20,
                w: 130,
                h: 24,
                visible: true,
                z_index: 1,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Label {
                    text: "AIGO-RS".to_string(),
                    font_size: 18,
                    color: [0, 220, 255],
                },
            },
            OsdWidget {
                id: "top_clock".to_string(),
                x: 188,
                y: 20,
                w: 108,
                h: 24,
                visible: true,
                z_index: 1,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Clock {
                    show_seconds: true,
                    font_size: 18,
                    color: [220, 235, 250],
                },
            },
            // Left Arc Gauge: CPU Usage
            OsdWidget {
                id: "cpu_arc".to_string(),
                x: 20,
                y: 52,
                w: 132,
                h: 132,
                visible: true,
                z_index: 2,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::ArcGauge {
                    key: "cpu_usage".to_string(),
                    label: "CPU".to_string(),
                    color: [0, 220, 255],
                    track_color: [26, 44, 66],
                    thickness: 10,
                },
            },
            // Right Arc Gauge: GPU Temp (NVML live!)
            OsdWidget {
                id: "gpu_arc".to_string(),
                x: 168,
                y: 52,
                w: 132,
                h: 132,
                visible: true,
                z_index: 2,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::ArcGauge {
                    key: "gpu_temp".to_string(),
                    label: "GPU".to_string(),
                    color: [80, 240, 140],
                    track_color: [22, 50, 42],
                    thickness: 10,
                },
            },
            // GPU load & power row
            OsdWidget {
                id: "gpu_load_text".to_string(),
                x: 24,
                y: 192,
                w: 130,
                h: 22,
                visible: true,
                z_index: 3,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "gpu_usage".to_string(),
                    prefix: "GPU Load ".to_string(),
                    suffix: String::new(),
                    font_size: 15,
                    color: [110, 245, 165],
                },
            },
            OsdWidget {
                id: "gpu_pwr_text".to_string(),
                x: 170,
                y: 192,
                w: 126,
                h: 22,
                visible: true,
                z_index: 3,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "gpu_power".to_string(),
                    prefix: "Power ".to_string(),
                    suffix: String::new(),
                    font_size: 15,
                    color: [255, 200, 60],
                },
            },
            // Memory label + bar
            OsdWidget {
                id: "mem_text".to_string(),
                x: 24,
                y: 220,
                w: 272,
                h: 20,
                visible: true,
                z_index: 3,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "mem_usage".to_string(),
                    prefix: "Memory ".to_string(),
                    suffix: String::new(),
                    font_size: 15,
                    color: [215, 225, 240],
                },
            },
            OsdWidget {
                id: "mem_bar".to_string(),
                x: 24,
                y: 244,
                w: 272,
                h: 12,
                visible: true,
                z_index: 3,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::ProgressBar {
                    key: "mem_usage".to_string(),
                    fill_color: [120, 140, 255],
                    track_color: [28, 36, 56],
                    border_radius: 6,
                },
            },
            // Bottom CPU Sparkline
            OsdWidget {
                id: "cpu_spark".to_string(),
                x: 24,
                y: 266,
                w: 272,
                h: 34,
                visible: true,
                z_index: 3,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Sparkline {
                    key: "cpu_usage".to_string(),
                    color: [0, 210, 255],
                    fill_alpha: 70,
                },
            },
        ],
    }
}

/// Built-in Preset 2: Minimal dual-ring temperature & load view (great for circular LCDs).
pub fn preset_minimal_ring() -> ThemeManifest {
    ThemeManifest {
        schema_version: 1,
        id: "minimal_ring".to_string(),
        name: "Minimal Ring".to_string(),
        width: 320,
        height: 320,
        rotation: 0,
        target_fps: 2,
        background: BackgroundSpec::Solid { rgb: [8, 10, 14] },
        osd_enabled: true,
        widgets: vec![
            OsdWidget {
                id: "main_ring".to_string(),
                x: 20,
                y: 20,
                w: 280,
                h: 280,
                visible: true,
                z_index: 0,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::ArcGauge {
                    key: "gpu_temp".to_string(),
                    label: "GPU TEMP".to_string(),
                    color: [0, 230, 180],
                    track_color: [24, 34, 42],
                    thickness: 14,
                },
            },
            OsdWidget {
                id: "ring_cpu".to_string(),
                x: 80,
                y: 224,
                w: 160,
                h: 24,
                visible: true,
                z_index: 1,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "cpu_usage".to_string(),
                    prefix: "CPU ".to_string(),
                    suffix: String::new(),
                    font_size: 18,
                    color: [180, 220, 255],
                },
            },
            OsdWidget {
                id: "ring_clock".to_string(),
                x: 100,
                y: 74,
                w: 120,
                h: 24,
                visible: true,
                z_index: 1,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Clock {
                    show_seconds: false,
                    font_size: 19,
                    color: [160, 180, 205],
                },
            },
        ],
    }
}

/// Built-in Preset 3: Clean big clock with compact hardware footer.
pub fn preset_clean_clock() -> ThemeManifest {
    ThemeManifest {
        schema_version: 1,
        id: "clean_clock".to_string(),
        name: "Clean Clock".to_string(),
        width: 320,
        height: 320,
        rotation: 0,
        target_fps: 1,
        background: BackgroundSpec::Gradient {
            top: [18, 22, 34],
            bottom: [8, 10, 18],
        },
        osd_enabled: true,
        widgets: vec![
            OsdWidget {
                id: "big_clock".to_string(),
                x: 20,
                y: 92,
                w: 280,
                h: 64,
                visible: true,
                z_index: 1,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Clock {
                    show_seconds: false,
                    font_size: 62,
                    color: [245, 248, 255],
                },
            },
            OsdWidget {
                id: "date_label".to_string(),
                x: 64,
                y: 168,
                w: 192,
                h: 24,
                visible: true,
                z_index: 1,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "date".to_string(),
                    prefix: String::new(),
                    suffix: String::new(),
                    font_size: 18,
                    color: [120, 190, 255],
                },
            },
            OsdWidget {
                id: "footer_card".to_string(),
                x: 24,
                y: 232,
                w: 272,
                h: 52,
                visible: true,
                z_index: 0,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Rect {
                    color: [20, 28, 44],
                    alpha: 200,
                    border_color: Some([60, 90, 140]),
                    border_radius: 14,
                },
            },
            OsdWidget {
                id: "footer_cpu".to_string(),
                x: 40,
                y: 248,
                w: 112,
                h: 22,
                visible: true,
                z_index: 2,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "cpu_usage".to_string(),
                    prefix: "CPU ".to_string(),
                    suffix: String::new(),
                    font_size: 17,
                    color: [0, 220, 255],
                },
            },
            OsdWidget {
                id: "footer_gpu".to_string(),
                x: 170,
                y: 248,
                w: 116,
                h: 22,
                visible: true,
                z_index: 2,
                font_family: String::new(),
                bold: true,
                kind: WidgetKind::Metric {
                    key: "gpu_temp".to_string(),
                    prefix: "GPU ".to_string(),
                    suffix: String::new(),
                    font_size: 17,
                    color: [90, 240, 150],
                },
            },
        ],
    }
}
