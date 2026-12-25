//! Telemetry snapshot models, temperature units, sampling rates, and static specs.

use serde::{Deserialize, Serialize};

/// Sampling cadence for the telemetry worker thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SampleRate {
    Low,
    Mid,
    High,
}

impl SampleRate {
    pub const fn interval_ms(self) -> u64 {
        match self {
            Self::Low => 2000,
            Self::Mid => 1000,
            Self::High => 500,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "Low (2s)",
            Self::Mid => "Mid (1s)",
            Self::High => "High (0.5s)",
        }
    }
}

/// Temperature display unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TempUnit {
    #[default]
    Celsius,
    Fahrenheit,
}

impl TempUnit {
    #[inline]
    pub fn convert_from_c(self, temp_c: f32) -> f32 {
        match self {
            Self::Celsius => temp_c,
            Self::Fahrenheit => temp_c * 9.0 / 5.0 + 32.0,
        }
    }

    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Celsius => "°C",
            Self::Fahrenheit => "°F",
        }
    }
}

/// Point-in-time read-only hardware monitoring snapshot.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub timestamp_ms: u64,
    pub clock_hm: String,
    pub clock_hms: String,
    pub date_str: String,

    // CPU
    pub cpu_name: String,
    pub cpu_usage_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub cpu_freq_mhz: Option<u32>,
    pub cpu_fan_rpm: Option<u32>,

    // GPU
    pub gpu_name: String,
    pub gpu_usage_pct: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_hotspot_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_freq_mhz: Option<u32>,
    pub gpu_mem_used_mb: Option<u64>,
    pub gpu_mem_total_mb: Option<u64>,
    pub gpu_fan_pct: Option<u32>,

    // Memory
    pub mem_total_mb: u64,
    pub mem_used_mb: u64,
    pub mem_free_mb: u64,
    pub mem_usage_pct: f32,

    // Cooling, Network, Storage, System (strictly read-only)
    pub pump_rpm: Option<u32>,
    pub net_rx_kbps: f32,
    pub net_tx_kbps: f32,
    pub disk_usage_pct: f32,
    pub fps: Option<u32>,
    pub process_rss_mb: f32,
}

impl TelemetrySnapshot {
    /// Formats a metric value by OSD binding key and temperature unit.
    pub fn metric_by_key(&self, key: &str, unit: TempUnit) -> String {
        match key {
            "cpu_usage" => format!("{:.0}%", self.cpu_usage_pct),
            "cpu_temp" => self
                .cpu_temp_c
                .map(|c| format!("{:.0}{}", unit.convert_from_c(c), unit.suffix()))
                .unwrap_or_else(|| "--".to_string()),
            "cpu_power" => self
                .cpu_power_w
                .map(|w| format!("{w:.0}W"))
                .unwrap_or_else(|| "--".to_string()),
            "cpu_freq" => self
                .cpu_freq_mhz
                .map(|m| format!("{:.2}GHz", m as f32 / 1000.0))
                .unwrap_or_else(|| "--".to_string()),
            "cpu_fan" => self
                .cpu_fan_rpm
                .map(|r| format!("{r} RPM"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_usage" => self
                .gpu_usage_pct
                .map(|u| format!("{u:.0}%"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_temp" => self
                .gpu_temp_c
                .map(|c| format!("{:.0}{}", unit.convert_from_c(c), unit.suffix()))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_hotspot" => self
                .gpu_hotspot_c
                .map(|c| format!("{:.0}{}", unit.convert_from_c(c), unit.suffix()))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_power" => self
                .gpu_power_w
                .map(|w| format!("{w:.0}W"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_freq" => self
                .gpu_freq_mhz
                .map(|m| format!("{m}MHz"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_fan" => self
                .gpu_fan_pct
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_mem" => match (self.gpu_mem_used_mb, self.gpu_mem_total_mb) {
                (Some(u), Some(t)) if t > 0 => format!("{:.1}/{:.0}G", u as f32 / 1024.0, t as f32 / 1024.0),
                _ => "--".to_string(),
            },
            "mem_usage" => format!("{:.0}%", self.mem_usage_pct),
            "mem_used" => format!("{:.1}G", self.mem_used_mb as f32 / 1024.0),
            "mem_total" => format!("{:.0}G", self.mem_total_mb as f32 / 1024.0),
            "pump_rpm" => self
                .pump_rpm
                .map(|r| format!("{r} RPM"))
                .unwrap_or_else(|| "--".to_string()),
            "disk_usage" => format!("{:.0}%", self.disk_usage_pct),
            "net_rx" => format_rate(self.net_rx_kbps),
            "net_tx" => format_rate(self.net_tx_kbps),
            "fps" => self
                .fps
                .map(|f| format!("{f}"))
                .unwrap_or_else(|| "--".to_string()),
            "clock_hm" => self.clock_hm.clone(),
            "clock_hms" => self.clock_hms.clone(),
            "date" => self.date_str.clone(),
            "rss_mb" => format!("{:.1}MB", self.process_rss_mb),
            _ => "--".to_string(),
        }
    }

    /// Returns a normalized `0.0..=1.0` ratio for gauges, bars, and sparklines.
    pub fn metric_ratio_by_key(&self, key: &str) -> f32 {
        let raw = match key {
            "cpu_usage" => self.cpu_usage_pct / 100.0,
            "cpu_temp" => self.cpu_temp_c.unwrap_or(0.0) / 100.0,
            "cpu_power" => self.cpu_power_w.unwrap_or(0.0) / 200.0,
            "gpu_usage" => self.gpu_usage_pct.unwrap_or(0.0) / 100.0,
            "gpu_temp" => self.gpu_temp_c.unwrap_or(0.0) / 100.0,
            "gpu_hotspot" => self.gpu_hotspot_c.unwrap_or(0.0) / 110.0,
            "gpu_power" => self.gpu_power_w.unwrap_or(0.0) / 350.0,
            "gpu_fan" => self.gpu_fan_pct.unwrap_or(0) as f32 / 100.0,
            "gpu_mem" => match (self.gpu_mem_used_mb, self.gpu_mem_total_mb) {
                (Some(u), Some(t)) if t > 0 => u as f32 / t as f32,
                _ => 0.0,
            },
            "mem_usage" => self.mem_usage_pct / 100.0,
            "disk_usage" => self.disk_usage_pct / 100.0,
            "net_rx" => (self.net_rx_kbps / 10_240.0).min(1.0),
            "net_tx" => (self.net_tx_kbps / 10_240.0).min(1.0),
            "fps" => self.fps.unwrap_or(0) as f32 / 240.0,
            _ => 0.0,
        };
        raw.clamp(0.0, 1.0)
    }

    /// Returns a compact short value (without trailing unit text) for big dial readouts.
    pub fn short_value(&self, key: &str, unit: TempUnit) -> String {
        match key {
            "cpu_usage" => format!("{:.0}", self.cpu_usage_pct),
            "cpu_temp" => self
                .cpu_temp_c
                .map(|c| format!("{:.0}", unit.convert_from_c(c)))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_usage" => self
                .gpu_usage_pct
                .map(|u| format!("{u:.0}"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_temp" => self
                .gpu_temp_c
                .map(|c| format!("{:.0}", unit.convert_from_c(c)))
                .unwrap_or_else(|| "--".to_string()),
            "mem_usage" => format!("{:.0}", self.mem_usage_pct),
            _ => self.metric_by_key(key, unit),
        }
    }
}

fn format_rate(kbps: f32) -> String {
    if kbps >= 1024.0 {
        format!("{:.1}M/s", kbps / 1024.0)
    } else {
        format!("{kbps:.0}K/s")
    }
}

/// Static one-shot cached hardware specification sheet.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemSpec {
    pub cpu_brand: String,
    pub cpu_cores: u32,
    pub cpu_base_mhz: u32,
    pub gpu_name: String,
    pub gpu_driver: String,
    pub gpu_vram_mb: u64,
    pub mem_total_mb: u64,
    pub motherboard_vendor: String,
    pub motherboard_product: String,
    pub bios_version: String,
    pub os_name: String,
    pub os_build: String,
    pub disks: Vec<String>,
    pub network_adapters: Vec<String>,
}
