//! Background telemetry worker thread maintaining latest snapshot and sparkline ring buffer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::model::{SampleRate, SystemSpec, TelemetrySnapshot};
use crate::nvml::NvmlReader;
use crate::shared_mem::read_external_sensors;
use crate::win_sysinfo::{
    read_disk_usage_pct, read_local_clock, read_memory, read_process_rss_mb, read_static_spec,
    WinSysSampler,
};

const HISTORY_CAP: usize = 60;

/// Synchronous telemetry collector usable standalone or inside [`TelemetryWorker`].
pub struct TelemetryCollector {
    sys: WinSysSampler,
    nvml: Option<NvmlReader>,
    spec: SystemSpec,
}

impl Default for TelemetryCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let nvml = NvmlReader::try_new();
        let (gpu_name, gpu_driver, gpu_vram) = if let Some(ref n) = nvml {
            let r = n.read();
            (
                n.name().to_string(),
                n.driver_version().to_string(),
                r.mem_total_mb.unwrap_or(0),
            )
        } else {
            ("GPU".to_string(), String::new(), 0)
        };
        let spec = read_static_spec(&gpu_name, &gpu_driver, gpu_vram);
        Self {
            sys: WinSysSampler::new(),
            nvml,
            spec,
        }
    }

    pub fn spec(&self) -> &SystemSpec {
        &self.spec
    }

    /// Collects one fresh read-only [`TelemetrySnapshot`].
    pub fn sample(&mut self) -> TelemetrySnapshot {
        let (ts_ms, clock_hm, clock_hms, date_str) = read_local_clock();
        let cpu_usage_pct = self.sys.sample_cpu_usage();
        let (net_rx_kbps, net_tx_kbps) = self.sys.sample_net_kbps();
        let (mem_total_mb, mem_used_mb, mem_free_mb, mem_usage_pct) = read_memory();
        let (disk_usage_pct, _) = read_disk_usage_pct();
        let process_rss_mb = read_process_rss_mb();
        let ext = read_external_sensors();

        let gpu = self.nvml.as_ref().map(|n| n.read());

        TelemetrySnapshot {
            timestamp_ms: ts_ms,
            clock_hm,
            clock_hms,
            date_str,
            cpu_name: self.spec.cpu_brand.clone(),
            cpu_usage_pct,
            cpu_temp_c: ext.cpu_temp_c,
            cpu_power_w: ext.cpu_power_w,
            cpu_freq_mhz: Some(self.spec.cpu_base_mhz).filter(|&m| m > 0),
            cpu_fan_rpm: ext.cpu_fan_rpm,
            gpu_name: gpu
                .as_ref()
                .map(|g| g.name.clone())
                .unwrap_or_else(|| self.spec.gpu_name.clone()),
            gpu_usage_pct: gpu.as_ref().and_then(|g| g.usage_pct),
            gpu_temp_c: gpu.as_ref().and_then(|g| g.temp_c),
            gpu_hotspot_c: ext.gpu_hotspot_c,
            gpu_power_w: gpu.as_ref().and_then(|g| g.power_w),
            gpu_freq_mhz: gpu.as_ref().and_then(|g| g.freq_mhz),
            gpu_mem_used_mb: gpu.as_ref().and_then(|g| g.mem_used_mb),
            gpu_mem_total_mb: gpu.as_ref().and_then(|g| g.mem_total_mb),
            gpu_fan_pct: gpu.as_ref().and_then(|g| g.fan_pct),
            mem_total_mb,
            mem_used_mb,
            mem_free_mb,
            mem_usage_pct,
            pump_rpm: ext.pump_rpm,
            net_rx_kbps,
            net_tx_kbps,
            disk_usage_pct,
            fps: None,
            process_rss_mb,
        }
    }
}

/// Background worker thread periodically sampling hardware metrics.
pub struct TelemetryWorker {
    latest: Arc<RwLock<TelemetrySnapshot>>,
    history: Arc<RwLock<VecDeque<TelemetrySnapshot>>>,
    spec: SystemSpec,
    interval_ms: Arc<AtomicU64>,
    shutdown: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl TelemetryWorker {
    pub fn spawn(rate: SampleRate) -> Self {
        let mut collector = TelemetryCollector::new();
        let spec = collector.spec().clone();
        let initial = collector.sample();

        let latest = Arc::new(RwLock::new(initial.clone()));
        let mut hist_init = VecDeque::with_capacity(HISTORY_CAP);
        hist_init.push_back(initial);
        let history = Arc::new(RwLock::new(hist_init));

        let interval_ms = Arc::new(AtomicU64::new(rate.interval_ms()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let t_latest = Arc::clone(&latest);
        let t_history = Arc::clone(&history);
        let t_interval = Arc::clone(&interval_ms);
        let t_shutdown = Arc::clone(&shutdown);

        let handle = thread::Builder::new()
            .name("aigo-telemetry".to_string())
            .spawn(move || {
                while !t_shutdown.load(Ordering::Relaxed) {
                    let wait = t_interval.load(Ordering::Relaxed).max(200);
                    let mut slept = 0u64;
                    while slept < wait && !t_shutdown.load(Ordering::Relaxed) {
                        let step = (wait - slept).min(100);
                        thread::sleep(Duration::from_millis(step));
                        slept += step;
                    }
                    if t_shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    let snap = collector.sample();
                    if let Ok(mut g) = t_latest.write() {
                        *g = snap.clone();
                    }
                    if let Ok(mut h) = t_history.write() {
                        if h.len() >= HISTORY_CAP {
                            h.pop_front();
                        }
                        h.push_back(snap);
                    }
                }
            })
            .expect("spawn telemetry thread");

        Self {
            latest,
            history,
            spec,
            interval_ms,
            shutdown,
            handle: Mutex::new(Some(handle)),
        }
    }

    pub fn set_sample_rate(&self, rate: SampleRate) {
        self.interval_ms.store(rate.interval_ms(), Ordering::Relaxed);
    }

    pub fn spec(&self) -> &SystemSpec {
        &self.spec
    }

    pub fn latest(&self) -> TelemetrySnapshot {
        self.latest
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn history(&self) -> Vec<TelemetrySnapshot> {
        self.history
            .read()
            .map(|h| h.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }
}

impl Drop for TelemetryWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}
