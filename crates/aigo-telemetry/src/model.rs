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
    #[serde(default)]
    pub gpu_mem_freq_mhz: Option<u32>,
    #[serde(default)]
    pub gpu_mem_util_pct: Option<f32>,
    pub gpu_mem_used_mb: Option<u64>,
    pub gpu_mem_total_mb: Option<u64>,
    pub gpu_fan_pct: Option<u32>,
    #[serde(default)]
    pub gpu_pstate: Option<u32>,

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
    #[serde(default)]
    pub ssd_temp_c: Option<f32>,
    pub fps: Option<u32>,
    #[serde(default)]
    pub uptime_secs: u64,
    #[serde(default)]
    pub sensor_source: Option<String>,
    #[serde(default)]
    pub sensor_sources: Vec<(String, String)>,
    #[serde(skip)]
    pub sensor_choices: std::sync::Arc<[(String, String)]>,
    #[serde(skip)]
    pub stale_sources: Vec<&'static str>,
    pub process_rss_mb: f32,
    #[serde(default)]
    pub process_private_mb: f32,
    #[serde(default)]
    pub process_cpu_pct: f32,
}

/// Bitmask identifying which read-only telemetry collectors are currently required.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TelemetryMask(pub u32);

impl TelemetryMask {
    pub const NONE: Self = Self(0);
    pub const CLOCK: Self = Self(1 << 0);
    pub const CPU_USAGE: Self = Self(1 << 1);
    pub const CPU_FREQ: Self = Self(1 << 2);
    pub const GPU_NVML: Self = Self(1 << 3);
    pub const EXT_SENSORS: Self = Self(1 << 4);
    pub const MEMORY: Self = Self(1 << 5);
    pub const NETWORK: Self = Self(1 << 6);
    pub const DISK: Self = Self(1 << 7);
    pub const UPTIME: Self = Self(1 << 8);
    pub const PROCESS_DIAG: Self = Self(1 << 9);
    pub const HISTORY: Self = Self(1 << 10);
    pub const ALL: Self = Self((1 << 11) - 1);

    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Maps an OSD widget metric binding key to the collector bit(s) it requires.
    pub fn for_metric_key(key: &str) -> Self {
        match key {
            "cpu_usage" => Self::CPU_USAGE,
            "cpu_freq" => Self::CPU_FREQ,
            "cpu_temp" | "cpu_power" | "cpu_fan" | "gpu_hotspot" | "pump_rpm" | "fps"
            | "ssd_temp" => Self::EXT_SENSORS,
            "gpu_usage" | "gpu_temp" | "gpu_power" | "gpu_freq" | "gpu_mem_freq"
            | "gpu_mem_util" | "gpu_mem" | "gpu_mem_pct" | "gpu_fan" | "gpu_pstate" => {
                Self::GPU_NVML
            }
            "mem_usage" | "mem_used" | "mem_free" | "mem_total" => Self::MEMORY,
            "net_rx" | "net_tx" => Self::NETWORK,
            "disk_usage" => Self::DISK,
            "uptime" => Self::UPTIME,
            "clock_hm" | "clock_hms" | "date" => Self::CLOCK,
            "rss_mb" => Self::PROCESS_DIAG,
            _ => Self::NONE,
        }
    }

    /// Counts active hardware/process collectors excluding `CLOCK` and `HISTORY`.
    pub const fn active_sensor_count(self) -> u32 {
        let sensor_bits = Self::CPU_USAGE.0
            | Self::CPU_FREQ.0
            | Self::GPU_NVML.0
            | Self::EXT_SENSORS.0
            | Self::MEMORY.0
            | Self::NETWORK.0
            | Self::DISK.0
            | Self::UPTIME.0
            | Self::PROCESS_DIAG.0;
        (self.0 & sensor_bits).count_ones()
    }

    /// Returns a concise Chinese summary of the collectors kept alive when minimized.
    pub fn describe_active_zh(self) -> String {
        if self.is_empty() {
            return "无（纯画面待机，最小化后 0 轮询）".to_string();
        }
        let mut names = Vec::new();
        if self.contains(Self::CPU_USAGE) {
            names.push("CPU");
        }
        if self.contains(Self::CPU_FREQ) {
            names.push("频率");
        }
        if self.contains(Self::GPU_NVML) {
            names.push("GPU");
        }
        if self.contains(Self::EXT_SENSORS) {
            names.push("外接传感器");
        }
        if self.contains(Self::MEMORY) {
            names.push("内存");
        }
        if self.contains(Self::NETWORK) {
            names.push("网络");
        }
        if self.contains(Self::DISK) {
            names.push("磁盘");
        }
        if self.contains(Self::UPTIME) {
            names.push("运行时间");
        }
        if self.contains(Self::PROCESS_DIAG) {
            names.push("进程诊断");
        }
        if names.is_empty() {
            if self.contains(Self::CLOCK) {
                "仅本地时钟".to_string()
            } else {
                "无（最小化后 0 轮询）".to_string()
            }
        } else {
            format!("保留：{}", names.join(" / "))
        }
    }
}

impl std::ops::BitOr for TelemetryMask {
    type Output = Self;
    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for TelemetryMask {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Canonical catalog of bindable OSD hardware metrics: `(key, zh_label, short_prefix)`.
pub const METRIC_CATALOG: &[(&str, &str, &str)] = &[
    ("cpu_usage", "CPU 占用", "CPU "),
    ("cpu_freq", "CPU 频率", "CPU "),
    ("cpu_temp", "CPU 温度", "CPU "),
    ("cpu_power", "CPU 功耗", "CPU "),
    ("cpu_fan", "CPU 风扇", "FAN "),
    ("gpu_temp", "GPU 温度", "GPU "),
    ("gpu_usage", "GPU 负载", "GPU "),
    ("gpu_power", "GPU 功耗", "PWR "),
    ("gpu_freq", "GPU 核心频率", "CLK "),
    ("gpu_mem_freq", "GPU 显存频率", "MCLK "),
    ("gpu_mem", "GPU 显存用量", "VRAM "),
    ("gpu_mem_pct", "GPU 显存占比", "VRAM "),
    ("gpu_mem_util", "显存控制器负载", "MEMIO "),
    ("gpu_fan", "GPU 风扇", "GFAN "),
    ("gpu_hotspot", "GPU 热点", "HOT "),
    ("gpu_pstate", "GPU 功耗档位", "P-STATE "),
    ("mem_usage", "内存占用", "RAM "),
    ("mem_used", "已用内存", "RAM "),
    ("mem_free", "可用内存", "FREE "),
    ("disk_usage", "磁盘占用", "DISK "),
    ("net_rx", "网络下行", "DL "),
    ("net_tx", "网络上行", "UL "),
    ("pump_rpm", "水泵转速", "PUMP "),
    ("fps", "游戏帧率", "GAME "),
    ("ssd_temp", "固态硬盘温度", "SSD "),
    ("clock_hm", "时间 HH:MM", ""),
    ("clock_hms", "时间 HH:MM:SS", ""),
    ("date", "日期", ""),
    ("uptime", "运行时间", "UP "),
];

/// Returns the Chinese label for a metric binding key.
pub fn metric_label_zh(key: &str) -> &'static str {
    METRIC_CATALOG
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, label, _)| *label)
        .unwrap_or("自定义")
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
            "gpu_mem_freq" => self
                .gpu_mem_freq_mhz
                .map(|m| format!("{m}MHz"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_mem_util" => self
                .gpu_mem_util_pct
                .map(|u| format!("{u:.0}%"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_pstate" => self
                .gpu_pstate
                .map(|p| format!("P{p}"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_fan" => self
                .gpu_fan_pct
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| "--".to_string()),
            "gpu_mem" => match (self.gpu_mem_used_mb, self.gpu_mem_total_mb) {
                (Some(u), Some(t)) if t > 0 => {
                    format!("{:.1}/{:.0}G", u as f32 / 1024.0, t as f32 / 1024.0)
                }
                _ => "--".to_string(),
            },
            "gpu_mem_pct" => match (self.gpu_mem_used_mb, self.gpu_mem_total_mb) {
                (Some(u), Some(t)) if t > 0 => format!("{:.0}%", u as f32 / t as f32 * 100.0),
                _ => "--".to_string(),
            },
            "mem_usage" => format!("{:.0}%", self.mem_usage_pct),
            "mem_used" => format!("{:.1}G", self.mem_used_mb as f32 / 1024.0),
            "mem_free" => format!("{:.1}G", self.mem_free_mb as f32 / 1024.0),
            "mem_total" => format!("{:.0}G", self.mem_total_mb as f32 / 1024.0),
            "ssd_temp" => self
                .ssd_temp_c
                .map(|v| format!("{:.0}{}", unit.convert_from_c(v), unit.suffix()))
                .unwrap_or_else(|| "--".into()),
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
            "uptime" => {
                let h = self.uptime_secs / 3600;
                let m = (self.uptime_secs % 3600) / 60;
                format!("{h}h{m:02}m")
            }
            "clock_hm" => self.clock_hm.clone(),
            "clock_hms" => self.clock_hms.clone(),
            "date" => self.date_str.clone(),
            "rss_mb" => format!("{:.1}MB", self.process_rss_mb),
            _ => "--".to_string(),
        }
    }

    /// Returns a normalized `0.0..=1.0` ratio for gauges, bars, and sparklines.
    pub fn metric_ratio_by_key(&self, key: &str) -> f32 {
        self.metric_ratio(key).unwrap_or_default()
    }

    /// None means a missing sample, not an idle fan.
    pub fn metric_ratio(&self, key: &str) -> Option<f32> {
        let raw = match key {
            "cpu_fan" => self.cpu_fan_rpm? as f32 / 3000.,
            "pump_rpm" => self.pump_rpm? as f32 / 3500.,
            "mem_used" if self.mem_total_mb > 0 => {
                self.mem_used_mb as f32 / self.mem_total_mb as f32
            }
            "mem_free" if self.mem_total_mb > 0 => {
                self.mem_free_mb as f32 / self.mem_total_mb as f32
            }
            "cpu_usage" => self.cpu_usage_pct / 100.0,
            "cpu_temp" => self.cpu_temp_c? / 100.0,
            "cpu_power" => self.cpu_power_w? / 200.0,
            "gpu_usage" => self.gpu_usage_pct? / 100.0,
            "gpu_temp" => self.gpu_temp_c? / 100.0,
            "gpu_hotspot" => self.gpu_hotspot_c? / 110.0,
            "gpu_power" => self.gpu_power_w? / 350.0,
            "gpu_fan" => self.gpu_fan_pct? as f32 / 100.0,
            "gpu_mem_util" => self.gpu_mem_util_pct? / 100.0,
            "gpu_mem" | "gpu_mem_pct" => match (self.gpu_mem_used_mb, self.gpu_mem_total_mb) {
                (Some(u), Some(t)) if t > 0 => u as f32 / t as f32,
                _ => return None,
            },
            "cpu_freq" => self.cpu_freq_mhz? as f32 / 6000.0,
            "gpu_freq" => self.gpu_freq_mhz? as f32 / 3200.0,
            "gpu_mem_freq" => self.gpu_mem_freq_mhz? as f32 / 16000.0,
            "mem_usage" => self.mem_usage_pct / 100.0,
            "disk_usage" => self.disk_usage_pct / 100.0,
            "net_rx" => (self.net_rx_kbps / 10_240.0).min(1.0),
            "net_tx" => (self.net_tx_kbps / 10_240.0).min(1.0),
            "ssd_temp" => self.ssd_temp_c? / 90.,
            "fps" => self.fps? as f32 / 240.0,
            _ => return None,
        };
        raw.is_finite().then(|| raw.clamp(0.0, 1.0))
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

#[test]
fn ratio_missing_zero_and_ranges() {
    let mut s = TelemetrySnapshot::default();
    assert_eq!(s.metric_ratio("pump_rpm"), None);
    s.pump_rpm = Some(0);
    assert_eq!(s.metric_ratio("pump_rpm"), Some(0.));
    s.pump_rpm = Some(1750);
    s.cpu_fan_rpm = Some(1500);
    s.mem_total_mb = 1024;
    s.mem_used_mb = 512;
    s.mem_free_mb = 512;
    for k in ["pump_rpm", "cpu_fan", "mem_used", "mem_free"] {
        assert_eq!(s.metric_ratio(k), Some(0.5))
    }
    s.cpu_temp_c = Some(f32::NAN);
    assert_eq!(s.metric_ratio("cpu_temp"), None);
    for (key, _, _) in METRIC_CATALOG {
        assert!(!TelemetryMask::for_metric_key(key).is_empty(), "{key}");
        assert!(
            !s.metric_by_key(key, TempUnit::Celsius).is_empty()
                || matches!(*key, "clock_hm" | "clock_hms" | "date")
        );
    }
}
