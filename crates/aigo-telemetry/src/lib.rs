//! Read-only hardware telemetry subsystem for AIGO-RS.

#[cfg(windows)]
mod gpu;
pub mod model;
#[cfg(windows)]
pub mod nvml;
#[cfg(windows)]
pub mod shared_mem;
#[cfg(windows)]
pub mod win_sysinfo;
#[cfg(windows)]
pub mod worker;

pub use model::{
    metric_label_zh, SampleRate, SystemSpec, TelemetryMask, TelemetrySnapshot, TempUnit,
    METRIC_CATALOG,
};
#[cfg(windows)]
pub use nvml::{NvmlReader, NvmlReading};
#[cfg(windows)]
pub use shared_mem::{read_external_sensors, ExternalSensorReadings};
#[cfg(windows)]
pub use win_sysinfo::{read_process_memory_mb, read_process_rss_mb};
#[cfg(windows)]
pub use worker::{TelemetryCollector, TelemetryWorker};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_unit_and_metric_bindings() {
        assert!((TempUnit::Fahrenheit.convert_from_c(0.0) - 32.0).abs() < 0.01);
        assert!((TempUnit::Fahrenheit.convert_from_c(100.0) - 212.0).abs() < 0.01);

        let snap = TelemetrySnapshot {
            cpu_usage_pct: 34.7,
            gpu_temp_c: Some(50.0),
            gpu_power_w: Some(123.4),
            mem_usage_pct: 48.0,
            clock_hm: "22:30".to_string(),
            ..TelemetrySnapshot::default()
        };
        assert_eq!(snap.metric_by_key("cpu_usage", TempUnit::Celsius), "35%");
        assert_eq!(snap.metric_by_key("gpu_temp", TempUnit::Celsius), "50°C");
        assert_eq!(
            snap.metric_by_key("gpu_temp", TempUnit::Fahrenheit),
            "122°F"
        );
        assert_eq!(snap.metric_by_key("gpu_power", TempUnit::Celsius), "123W");
        assert_eq!(snap.metric_by_key("clock_hm", TempUnit::Celsius), "22:30");
        assert!((snap.metric_ratio_by_key("mem_usage") - 0.48).abs() < 0.001);
    }

    #[cfg(all(windows, feature = "live-test"))]
    #[test]
    fn live_system_spec_and_nvml_probe() {
        let mut collector = TelemetryCollector::new();
        let spec = collector.spec().clone();
        assert!(!spec.cpu_brand.is_empty());
        assert!(spec.cpu_cores >= 1);
        assert!(spec.mem_total_mb > 1024);

        let snap = collector.sample();
        assert!(snap.mem_total_mb > 1024);
        assert!(snap.process_rss_mb > 0.0);
        println!(
            "Live probe: CPU={} ({} cores), GPU={} temp={:?}C util={:?}% power={:?}W, RAM={}/{}MB, RSS={:.1}MB",
            spec.cpu_brand,
            spec.cpu_cores,
            snap.gpu_name,
            snap.gpu_temp_c,
            snap.gpu_usage_pct,
            snap.gpu_power_w,
            snap.mem_used_mb,
            snap.mem_total_mb,
            snap.process_rss_mb
        );
    }

    #[test]
    fn telemetry_mask_helpers_and_labels() {
        assert_eq!(
            TelemetryMask::for_metric_key("cpu_usage"),
            TelemetryMask::CPU_USAGE
        );
        assert_eq!(
            TelemetryMask::for_metric_key("gpu_temp"),
            TelemetryMask::GPU_NVML
        );
        assert_eq!(
            TelemetryMask::for_metric_key("cpu_temp"),
            TelemetryMask::EXT_SENSORS
        );
        assert_eq!(
            TelemetryMask::for_metric_key("mem_usage"),
            TelemetryMask::MEMORY
        );
        assert_eq!(
            TelemetryMask::for_metric_key("net_rx"),
            TelemetryMask::NETWORK
        );
        assert_eq!(
            TelemetryMask::for_metric_key("clock_hms"),
            TelemetryMask::CLOCK
        );
        assert_eq!(TelemetryMask::NONE.active_sensor_count(), 0);
        assert!(TelemetryMask::NONE.describe_active_zh().contains("0 轮询"));
        assert_eq!(TelemetryMask::CLOCK.active_sensor_count(), 0);
        assert_eq!(TelemetryMask::CLOCK.describe_active_zh(), "仅本地时钟");
        let m = TelemetryMask::CPU_USAGE | TelemetryMask::GPU_NVML | TelemetryMask::HISTORY;
        assert_eq!(m.active_sensor_count(), 2);
        let desc = m.describe_active_zh();
        assert!(desc.contains("CPU") && desc.contains("GPU"));
    }

    #[cfg(all(windows, feature = "live-test"))]
    #[test]
    fn sample_masked_skips_unrequested_collectors() {
        let mut collector = TelemetryCollector::new();
        let empty = collector.sample_masked(TelemetryMask::NONE);
        assert_eq!(empty.timestamp_ms, 0);
        assert_eq!(empty.mem_total_mb, 0);
        assert_eq!(empty.gpu_temp_c, None);
        assert_eq!(empty.process_rss_mb, 0.0);

        let partial =
            collector.sample_masked(TelemetryMask::CPU_USAGE | TelemetryMask::PROCESS_DIAG);
        assert!(partial.timestamp_ms > 0);
        assert!(partial.process_rss_mb > 0.0);
        assert_eq!(partial.gpu_temp_c, None);
        assert_eq!(partial.mem_total_mb, 0);
        assert!(partial.process_cpu_pct >= 0.0 && partial.process_cpu_pct <= 100.0);
    }
}
