//! Read-only hardware telemetry subsystem for AIGO-RS.

pub mod model;
#[cfg(windows)]
pub mod nvml;
#[cfg(windows)]
pub mod shared_mem;
#[cfg(windows)]
pub mod win_sysinfo;
#[cfg(windows)]
pub mod worker;

pub use model::{SampleRate, SystemSpec, TelemetrySnapshot, TempUnit};
#[cfg(windows)]
pub use nvml::{NvmlReader, NvmlReading};
#[cfg(windows)]
pub use shared_mem::{read_external_sensors, ExternalSensorReadings};
#[cfg(windows)]
pub use win_sysinfo::read_process_rss_mb;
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
        assert_eq!(snap.metric_by_key("gpu_temp", TempUnit::Fahrenheit), "122°F");
        assert_eq!(snap.metric_by_key("gpu_power", TempUnit::Celsius), "123W");
        assert_eq!(snap.metric_by_key("clock_hm", TempUnit::Celsius), "22:30");
        assert!((snap.metric_ratio_by_key("mem_usage") - 0.48).abs() < 0.001);
    }

    #[cfg(windows)]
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
}
