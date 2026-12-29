use super::*;
/// Strictly read-only `"aigo"` `NativeApi` exposed to sandboxed `.mirx` themes.
pub mod aigo_api {
    use super::{with_tel, TelemetryFieldKind};

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn cpu_usage() -> i32 {
        with_tel(TelemetryFieldKind::CpuUsage)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn cpu_temp() -> i32 {
        with_tel(TelemetryFieldKind::CpuTemp)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn cpu_freq() -> i32 {
        with_tel(TelemetryFieldKind::CpuFreq)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_temp() -> i32 {
        with_tel(TelemetryFieldKind::GpuTemp)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_usage() -> i32 {
        with_tel(TelemetryFieldKind::GpuUsage)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_power() -> i32 {
        with_tel(TelemetryFieldKind::GpuPower)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn gpu_freq() -> i32 {
        with_tel(TelemetryFieldKind::GpuFreq)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn mem_usage() -> i32 {
        with_tel(TelemetryFieldKind::MemUsage)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn disk_usage() -> i32 {
        with_tel(TelemetryFieldKind::DiskUsage)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn uptime_secs() -> i32 {
        with_tel(TelemetryFieldKind::UptimeSecs)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn clock_hour() -> i32 {
        with_tel(TelemetryFieldKind::ClockHour)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn clock_min() -> i32 {
        with_tel(TelemetryFieldKind::ClockMin)
    }

    #[mirui::native(namespace = "aigo", path = "")]
    pub fn clock_sec() -> i32 {
        with_tel(TelemetryFieldKind::ClockSec)
    }

    mirui::native_manifest! {
        pub AigoTelemetryApi;
        namespace = "aigo";
        version = 1;
        fns: [
            cpu_usage,
            cpu_temp,
            cpu_freq,
            gpu_temp,
            gpu_usage,
            gpu_power,
            gpu_freq,
            mem_usage,
            disk_usage,
            uptime_secs,
            clock_hour,
            clock_min,
            clock_sec,
        ];
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum TelemetryFieldKind {
    CpuUsage,
    CpuTemp,
    CpuFreq,
    GpuTemp,
    GpuUsage,
    GpuPower,
    GpuFreq,
    MemUsage,
    DiskUsage,
    UptimeSecs,
    ClockHour,
    ClockMin,
    ClockSec,
    FrameTick,
}

impl TelemetryFieldKind {
    pub(super) fn from_name(name: &str) -> Option<Self> {
        match name {
            "cpu_usage" => Some(Self::CpuUsage),
            "cpu_temp" => Some(Self::CpuTemp),
            "cpu_freq" => Some(Self::CpuFreq),
            "gpu_temp" => Some(Self::GpuTemp),
            "gpu_usage" => Some(Self::GpuUsage),
            "gpu_power" => Some(Self::GpuPower),
            "gpu_freq" => Some(Self::GpuFreq),
            "mem_usage" => Some(Self::MemUsage),
            "disk_usage" => Some(Self::DiskUsage),
            "uptime_secs" => Some(Self::UptimeSecs),
            "clock_hour" => Some(Self::ClockHour),
            "clock_min" => Some(Self::ClockMin),
            "clock_sec" => Some(Self::ClockSec),
            "frame_tick" => Some(Self::FrameTick),
            _ => None,
        }
    }

    pub(super) fn mask(self) -> TelemetryMask {
        match self {
            Self::CpuUsage => TelemetryMask::CPU_USAGE,
            Self::CpuTemp => TelemetryMask::EXT_SENSORS,
            Self::CpuFreq => TelemetryMask::CPU_FREQ,
            Self::GpuTemp | Self::GpuUsage | Self::GpuPower | Self::GpuFreq => {
                TelemetryMask::GPU_NVML
            }
            Self::MemUsage => TelemetryMask::MEMORY,
            Self::DiskUsage => TelemetryMask::DISK,
            Self::UptimeSecs => TelemetryMask::UPTIME,
            Self::ClockHour | Self::ClockMin | Self::ClockSec => TelemetryMask::CLOCK,
            Self::FrameTick => TelemetryMask::NONE,
        }
    }

    pub(super) fn value(self, snap: &TelemetrySnapshot, unit: TempUnit, frame_tick: i32) -> i32 {
        match self {
            Self::CpuUsage => snap.cpu_usage_pct.round() as i32,
            Self::CpuTemp => snap
                .cpu_temp_c
                .map(|c| unit.convert_from_c(c).round() as i32)
                .unwrap_or(-1),
            Self::CpuFreq => snap.cpu_freq_mhz.map_or(-1, |v| v as i32),
            Self::GpuTemp => snap
                .gpu_temp_c
                .map(|c| unit.convert_from_c(c).round() as i32)
                .unwrap_or(-1),
            Self::GpuUsage => snap.gpu_usage_pct.map(|v| v.round() as i32).unwrap_or(-1),
            Self::GpuPower => snap.gpu_power_w.map(|v| v.round() as i32).unwrap_or(-1),
            Self::GpuFreq => snap.gpu_freq_mhz.map_or(-1, |v| v as i32),
            Self::MemUsage => snap.mem_usage_pct.round() as i32,
            Self::DiskUsage => snap.disk_usage_pct.round() as i32,
            Self::UptimeSecs => snap.uptime_secs.min(i32::MAX as u64) as i32,
            Self::ClockHour => parse_hms_part(&snap.clock_hms, 0),
            Self::ClockMin => parse_hms_part(&snap.clock_hms, 1),
            Self::ClockSec => parse_hms_part(&snap.clock_hms, 2),
            Self::FrameTick => frame_tick,
        }
    }
}
