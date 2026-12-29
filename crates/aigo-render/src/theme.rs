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
        /// A restricted inline SVG polyline in a 24x24 viewBox. No XML parser,
        /// files, URLs, style, scripts or nested elements are accepted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        svg: Option<String>,
        color: [u8; 3],
        alpha: u8,
        border_color: Option<[u8; 3]>,
        border_radius: u16,
    },
}

impl WidgetKind {
    pub fn supports_range(&self) -> bool {
        match self {
            Self::Metric { key, .. }
            | Self::ProgressBar { key, .. }
            | Self::ArcGauge { key, .. }
            | Self::Sparkline { key, .. } => {
                !matches!(
                    key.as_str(),
                    "clock_hm" | "clock_hms" | "date" | "uptime" | "gpu_pstate"
                ) && aigo_telemetry::METRIC_CATALOG
                    .iter()
                    .any(|row| row.0 == key)
            }
            _ => false,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Additional per-widget presentation options. Old themes use their original appearance.
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetOptions {
    pub group: Option<u32>,
    pub locked: bool,
    pub variant: u8,
    pub range: Option<[f32; 2]>,
    pub warn_at: Option<f32>,
    pub smooth: bool,
}

impl WidgetOptions {
    fn empty(&self) -> bool {
        *self == Self::default()
    }
    pub fn ratio(&self, snapshot: &aigo_telemetry::TelemetrySnapshot, key: &str) -> Option<f32> {
        let Some([min, max]) = self.range else {
            return snapshot.metric_ratio(key);
        };
        let value = match key {
            "ssd_temp" => snapshot.ssd_temp_c?,
            "fps" => snapshot.fps? as f32,
            "cpu_temp" => snapshot.cpu_temp_c?,
            "gpu_temp" => snapshot.gpu_temp_c?,
            "gpu_hotspot" => snapshot.gpu_hotspot_c?,
            "cpu_power" => snapshot.cpu_power_w?,
            "gpu_power" => snapshot.gpu_power_w?,
            "cpu_fan" => snapshot.cpu_fan_rpm? as f32,
            "pump_rpm" => snapshot.pump_rpm? as f32,
            "cpu_freq" => snapshot.cpu_freq_mhz? as f32,
            "gpu_freq" => snapshot.gpu_freq_mhz? as f32,
            "mem_used" => snapshot.mem_used_mb as f32 / 1024.,
            "mem_free" => snapshot.mem_free_mb as f32 / 1024.,
            "net_rx" => snapshot.net_rx_kbps,
            "net_tx" => snapshot.net_tx_kbps,
            _ => snapshot.metric_ratio(key)? * 100.,
        };
        (value.is_finite() && max > min).then(|| ((value - min) / (max - min)).clamp(0., 1.))
    }
    /// Short trailing mean for graph geometry only. Do not bridge a missing
    /// sample, a clock reset or a suspend gap. Alarms still use current values.
    pub fn plot_ratio(
        &self,
        current: &aigo_telemetry::TelemetrySnapshot,
        key: &str,
        prior: &[aigo_telemetry::TelemetrySnapshot],
    ) -> Option<f32> {
        let mut value = self.ratio(current, key)?;
        if !self.smooth {
            return Some(value);
        }
        let mut n = 1;
        let mut ts = current.timestamp_ms;
        for sample in prior.iter().rev().take(3) {
            if ts == sample.timestamp_ms {
                continue;
            }
            if sample.timestamp_ms > ts || ts - sample.timestamp_ms > 10000 {
                break;
            }
            let Some(v) = self.ratio(sample, key) else {
                break;
            };
            value += v;
            ts = sample.timestamp_ms;
            n += 1;
            if n == 3 {
                break;
            }
        }
        Some(value / n as f32)
    }

    pub fn tint(&self, ratio: Option<f32>, normal: [u8; 3]) -> [u8; 3] {
        match (ratio, self.warn_at) {
            (Some(r), Some(t)) if r >= t => [255, 91, 104],
            _ => normal,
        }
    }
}

/// Single positioned widget in a [`ThemeManifest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OsdWidget {
    #[serde(default, skip_serializing_if = "WidgetOptions::empty")]
    pub options: WidgetOptions,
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
        self.validate()?;
        let json = self.export_bundle_json()?;
        aigo_media::storage::save_json(path, &json, |text| {
            Self::import_bundle_json(text).map(|_| ())
        })
    }

    pub fn load_from_json_file(path: &Path) -> Result<Self, String> {
        if fs::metadata(path).map_err(|e| e.to_string())?.len() > 2_097_152 {
            return Err("theme exceeds 2 MiB".into());
        }
        let text = fs::read_to_string(path)
            .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::import_bundle_json(&text)
    }

    pub fn export_bundle_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("theme serialize failed: {e}"))
    }

    pub fn import_bundle_json(json: &str) -> Result<Self, String> {
        if json.len() > 2_097_152 {
            return Err("theme exceeds 2 MiB".into());
        }
        let manifest: Self =
            serde_json::from_str(json).map_err(|e| format!("theme deserialize failed: {e}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != 1
            || !matches!(self.rotation, 0 | 90 | 180 | 270)
            || !(1..=30).contains(&self.target_fps)
        {
            return Err("unsupported theme version, rotation or frame rate".into());
        }
        if self.width > 4096
            || self.height > 4096
            || u32::from(self.width) * u32::from(self.height) > 2_097_152
            || self.widgets.len() > 256
            || self.id.len() > 128
            || self.name.len() > 512
        {
            return Err("theme budget exceeded".into());
        }
        let mut ids = std::collections::HashSet::new();
        let mut icon_points = 0;
        let mut masks = 0;
        for w in &self.widgets {
            if w.id.trim().is_empty()
                || !ids.insert(&w.id)
                || w.id.len() > 128
                || w.x.unsigned_abs() > 4096
                || w.y.unsigned_abs() > 4096
                || !(1..=4096).contains(&w.w)
                || !(1..=4096).contains(&w.h)
                || w.font_family.len() > 64
                || w.z_index.unsigned_abs() > 1_000_000
            {
                return Err("invalid or duplicate widget".into());
            }
            if w.options.variant > 2
                || w.options
                    .range
                    .is_some_and(|[a, b]| !a.is_finite() || !b.is_finite() || a >= b)
                || w.options.warn_at.is_some_and(|r| !(0.0..=1.).contains(&r))
            {
                return Err("invalid chart range or threshold".into());
            }
            match &w.kind {
                WidgetKind::Rect { svg: Some(svg), .. } => {
                    icon_points += parse_icon(svg)?.len();
                    if icon_points > 1024 {
                        return Err("theme exceeds icon budget".into());
                    }
                }
                WidgetKind::Rect { svg: None, .. } if w.options.variant == 1 => {
                    masks += 1;
                    if masks > 1 {
                        return Err("only one circular background mask is supported".into());
                    }
                }
                WidgetKind::Label { font_size, .. }
                | WidgetKind::Metric { font_size, .. }
                | WidgetKind::Clock { font_size, .. }
                    if !(1..=256).contains(font_size) =>
                {
                    return Err("invalid font size".into())
                }
                WidgetKind::ArcGauge { thickness, .. } if !(1..=256).contains(thickness) => {
                    return Err("invalid gauge width".into())
                }
                WidgetKind::Label { text, .. } if text.len() > 4096 => {
                    return Err("label exceeds budget".into())
                }
                WidgetKind::Metric { prefix, suffix, .. } if prefix.len() + suffix.len() > 4096 => {
                    return Err("metric exceeds budget".into())
                }
                _ => (),
            }
        }
        match &self.background {
            BackgroundSpec::Image { path, crop }
            | BackgroundSpec::Video { path, crop }
            | BackgroundSpec::Gif { path, crop } => {
                if path.is_empty()
                    || path.starts_with(['/', '\\'])
                    || path.split(['/', '\\']).any(|p| p == "..")
                    || path.contains("://")
                    || !matches!(crop.rotation, 0 | 90 | 180 | 270)
                    || !(0.01..=16.).contains(&crop.zoom)
                    || !crop.offset_x.is_finite()
                    || !crop.offset_y.is_finite()
                {
                    return Err("invalid background reference or crop".into());
                }
            }
            BackgroundSpec::ScreenCapture { region }
                if region.width == 0
                    || region.height == 0
                    || u64::from(region.width) * u64::from(region.height) > 33_177_600 =>
            {
                return Err("capture exceeds budget".into())
            }
            _ => (),
        }
        if self.width < 24 || self.height < 16 {
            return Err("theme width/height must be positive".to_string());
        }
        // EditorSave uses this ID as a Windows filename under the theme directory.
        // Reject path components, drive prefixes, ADS and DOS device aliases.
        let id = &self.id;
        let stem = id
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let reserved = matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n));
        if id.trim().is_empty()
            || id.ends_with(['.', ' '])
            || id.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
            || id.chars().any(char::is_control)
            || reserved
        {
            return Err("theme id must be a safe filename without a path".into());
        }
        Ok(())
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
                WidgetKind::Metric { key, .. } => TelemetryMask::for_metric_key(key),
                WidgetKind::ProgressBar { key, .. } | WidgetKind::ArcGauge { key, .. } => {
                    let mut mask = TelemetryMask::for_metric_key(key);
                    if w.options.smooth {
                        mask |= TelemetryMask::HISTORY;
                    }
                    mask
                }
                WidgetKind::Sparkline { key, .. } => {
                    let extra = if w.options.variant == 2 {
                        TelemetryMask::for_metric_key(if key == "cpu_usage" {
                            "gpu_usage"
                        } else {
                            "cpu_usage"
                        })
                    } else {
                        TelemetryMask::NONE
                    };
                    TelemetryMask::for_metric_key(key) | TelemetryMask::HISTORY | extra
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
                options: Default::default(),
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
                    svg: None,
                    color: [12, 22, 36],
                    alpha: 180,
                    border_color: Some([0, 200, 255]),
                    border_radius: 20,
                },
            },
            // Header brand + time
            OsdWidget {
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                options: Default::default(),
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
                    svg: None,
                    color: [20, 28, 44],
                    alpha: 200,
                    border_color: Some([60, 90, 140]),
                    border_radius: 14,
                },
            },
            OsdWidget {
                options: Default::default(),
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
                options: Default::default(),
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

pub(crate) fn parse_icon(svg: &str) -> Result<Vec<(u8, u8)>, String> {
    if svg.len() > 1024 {
        return Err("SVG exceeds 1 KiB".into());
    }
    let data = svg
        .strip_prefix(r#"<svg viewBox="0 0 24 24"><polyline points=""#)
        .and_then(|s| s.strip_suffix(r#""/></svg>"#))
        .ok_or("unsupported SVG subset")?;
    let mut points = Vec::new();
    for pair in data.split_ascii_whitespace() {
        let (x, y) = pair.split_once(',').ok_or("invalid point")?;
        let coordinate = |v: &str| {
            v.parse::<u8>()
                .ok()
                .filter(|&n| n <= 24)
                .ok_or("invalid coordinate")
        };
        points.push((coordinate(x)?, coordinate(y)?));
    }
    if !(2..=64).contains(&points.len()) {
        return Err("invalid SVG complexity".into());
    }
    Ok(points)
}

#[test]
fn icons_only_accept_bounded_inline_polylines() {
    let svg = r#"<svg viewBox="0 0 24 24"><polyline points="0,0 12,24 24,0"/></svg>"#;
    assert_eq!(parse_icon(svg).unwrap().len(), 3);
    for invalid in [
        svg.replace("12,24", "25,24"),
        svg.replace("0,0", &"0,0 ".repeat(65)),
        svg.replace("<polyline", "<script/><polyline"),
        svg.replace("points=", "href='file:x' points="),
    ] {
        assert!(parse_icon(&invalid).is_err());
    }
}

#[test]
fn smooth_graphs_skip_gaps_duplicates_and_missing_values() {
    let options = WidgetOptions {
        smooth: true,
        ..Default::default()
    };
    let sample = |timestamp_ms, gpu_usage_pct| aigo_telemetry::TelemetrySnapshot {
        timestamp_ms,
        gpu_usage_pct,
        ..Default::default()
    };
    let mut h = [
        sample(100, Some(0.)),
        sample(400, Some(50.)),
        sample(600, Some(100.)),
    ];
    assert_eq!(options.plot_ratio(&h[2], "gpu_usage", &h), Some(0.5));
    assert_eq!(
        WidgetOptions::default().plot_ratio(&h[2], "gpu_usage", &h),
        Some(1.)
    );
    h[1].gpu_usage_pct = None;
    assert_eq!(options.plot_ratio(&h[2], "gpu_usage", &h), Some(1.));
    assert_eq!(options.plot_ratio(&h[1], "gpu_usage", &h[..1]), None);
    assert_eq!(
        options.plot_ratio(&sample(30000, Some(0.)), "gpu_usage", &h),
        Some(0.)
    );
    let mut theme = preset_minimal_ring();
    theme
        .widgets
        .retain(|w| matches!(w.kind, WidgetKind::ArcGauge { .. }));
    assert!(!theme.widgets.is_empty());
    theme.widgets[0].options.smooth = true;
    assert!(theme
        .required_telemetry_mask()
        .contains(aigo_telemetry::TelemetryMask::HISTORY));
}
