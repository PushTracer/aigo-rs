//! Background telemetry worker thread maintaining latest snapshot and sparkline ring buffer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::model::{SampleRate, SystemSpec, TelemetryMask, TelemetrySnapshot};
use crate::nvml::NvmlReader;
use crate::shared_mem::{read_external_sensors, ExternalSensorReadings};
use crate::win_sysinfo::{
    read_cpu_current_mhz, read_disk_usage_pct, read_local_clock, read_memory,
    read_process_memory_mb, read_static_spec, read_uptime_secs, WinSysSampler,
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

    /// Collects one fresh read-only [`TelemetrySnapshot`] with all collectors enabled.
    pub fn sample(&mut self) -> TelemetrySnapshot {
        self.sample_masked(TelemetryMask::ALL)
    }

    /// Collects only the telemetry sources selected by `mask` (zero syscalls when `NONE`).
    pub fn sample_masked(&mut self, mask: TelemetryMask) -> TelemetrySnapshot {
        if mask.is_empty() {
            return TelemetrySnapshot::default();
        }

        let (ts_ms, clock_hm, clock_hms, date_str) = read_local_clock();
        let cpu_usage_pct = if mask.contains(TelemetryMask::CPU_USAGE) {
            self.sys.sample_cpu_usage()
        } else {
            0.0
        };
        let (net_rx_kbps, net_tx_kbps) = if mask.contains(TelemetryMask::NETWORK) {
            self.sys.sample_net_kbps()
        } else {
            (0.0, 0.0)
        };
        let (mem_total_mb, mem_used_mb, mem_free_mb, mem_usage_pct) =
            if mask.contains(TelemetryMask::MEMORY) {
                read_memory()
            } else {
                (0, 0, 0, 0.0)
            };
        let disk_usage_pct = if mask.contains(TelemetryMask::DISK) {
            read_disk_usage_pct().0
        } else {
            0.0
        };
        let (process_rss_mb, process_private_mb, process_cpu_pct) =
            if mask.contains(TelemetryMask::PROCESS_DIAG) {
                let (rss, priv_mb) = read_process_memory_mb();
                let cpu = self.sys.sample_process_cpu_pct();
                (rss, priv_mb, cpu)
            } else {
                (0.0, 0.0, 0.0)
            };
        let ext = if mask.contains(TelemetryMask::EXT_SENSORS) {
            read_external_sensors()
        } else {
            ExternalSensorReadings::default()
        };
        let cpu_freq_mhz = if mask.contains(TelemetryMask::CPU_FREQ) {
            read_cpu_current_mhz().or_else(|| Some(self.spec.cpu_base_mhz).filter(|&m| m > 0))
        } else {
            None
        };
        let gpu = if mask.contains(TelemetryMask::GPU_NVML) {
            self.nvml.as_ref().map(|n| n.read())
        } else {
            None
        };
        let uptime_secs = if mask.contains(TelemetryMask::UPTIME) {
            read_uptime_secs()
        } else {
            0
        };

        TelemetrySnapshot {
            timestamp_ms: ts_ms,
            clock_hm,
            clock_hms,
            date_str,
            cpu_name: self.spec.cpu_brand.clone(),
            cpu_usage_pct,
            cpu_temp_c: ext.cpu_temp_c,
            cpu_power_w: ext.cpu_power_w,
            cpu_freq_mhz,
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
            gpu_mem_freq_mhz: gpu.as_ref().and_then(|g| g.mem_freq_mhz),
            gpu_mem_util_pct: gpu.as_ref().and_then(|g| g.mem_util_pct),
            gpu_mem_used_mb: gpu.as_ref().and_then(|g| g.mem_used_mb),
            gpu_mem_total_mb: gpu.as_ref().and_then(|g| g.mem_total_mb),
            gpu_fan_pct: gpu.as_ref().and_then(|g| g.fan_pct),
            gpu_pstate: gpu.as_ref().and_then(|g| g.pstate),
            mem_total_mb,
            mem_used_mb,
            mem_free_mb,
            mem_usage_pct,
            pump_rpm: ext.pump_rpm,
            net_rx_kbps,
            net_tx_kbps,
            disk_usage_pct,
            fps: None,
            uptime_secs,
            sensor_source: ext.source.map(str::to_string),
            process_rss_mb,
            process_private_mb,
            process_cpu_pct,
        }
    }
}

/// Background worker thread periodically sampling hardware metrics.
pub struct TelemetryWorker {
    latest: Arc<RwLock<TelemetrySnapshot>>,
    history: Arc<RwLock<VecDeque<TelemetrySnapshot>>>,
    spec: SystemSpec,
    interval_ms: Arc<AtomicU64>,
    theme_mask: Arc<AtomicU32>,
    window_visible: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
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
        let theme_mask = Arc::new(AtomicU32::new(TelemetryMask::ALL.0));
        let window_visible = Arc::new(AtomicBool::new(true));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let t_latest = Arc::clone(&latest);
        let t_history = Arc::clone(&history);
        let t_interval = Arc::clone(&interval_ms);
        let t_theme_mask = Arc::clone(&theme_mask);
        let t_visible = Arc::clone(&window_visible);
        let t_wake = Arc::clone(&wake);
        let t_shutdown = Arc::clone(&shutdown);

        let handle = thread::Builder::new()
            .name("aigo-telemetry".to_string())
            .spawn(move || {
                while !t_shutdown.load(Ordering::Relaxed) {
                    let visible = t_visible.load(Ordering::Relaxed);
                    let mask = if visible {
                        TelemetryMask::ALL
                    } else {
                        TelemetryMask(t_theme_mask.load(Ordering::Relaxed))
                    };

                    if mask.is_empty() {
                        wait_wake(&t_wake, Duration::from_millis(1000));
                        continue;
                    }

                    let wait = Duration::from_millis(t_interval.load(Ordering::Relaxed).max(200));
                    wait_wake(&t_wake, wait);
                    if t_shutdown.load(Ordering::Relaxed) {
                        break;
                    }

                    let visible = t_visible.load(Ordering::Relaxed);
                    let mask = if visible {
                        TelemetryMask::ALL
                    } else {
                        TelemetryMask(t_theme_mask.load(Ordering::Relaxed))
                    };
                    if mask.is_empty() {
                        continue;
                    }

                    let snap = collector.sample_masked(mask);
                    if let Ok(mut g) = t_latest.write() {
                        *g = snap.clone();
                    }
                    if visible || mask.contains(TelemetryMask::HISTORY) {
                        if let Ok(mut h) = t_history.write() {
                            if h.len() >= HISTORY_CAP {
                                h.pop_front();
                            }
                            h.push_back(snap);
                        }
                    }
                }
            })
            .expect("spawn telemetry thread");

        Self {
            latest,
            history,
            spec,
            interval_ms,
            theme_mask,
            window_visible,
            wake,
            shutdown,
            handle: Mutex::new(Some(handle)),
        }
    }

    pub fn set_sample_rate(&self, rate: SampleRate) {
        self.interval_ms.store(rate.interval_ms(), Ordering::Relaxed);
    }

    /// Sets the telemetry collectors needed by the active theme when the window is minimized.
    pub fn set_theme_mask(&self, mask: TelemetryMask) {
        let prev = self.theme_mask.swap(mask.0, Ordering::Relaxed);
        if prev != mask.0 && !mask.is_empty() {
            notify_wake(&self.wake);
        }
    }

    /// Updates whether the desktop window is visible. Restoring from tray wakes polling immediately.
    pub fn set_window_visible(&self, visible: bool) {
        let prev = self.window_visible.swap(visible, Ordering::Relaxed);
        if !prev && visible {
            notify_wake(&self.wake);
        }
    }

    /// Returns the currently active mask (`ALL` while visible, otherwise `theme_mask`).
    pub fn effective_mask(&self) -> TelemetryMask {
        if self.window_visible.load(Ordering::Relaxed) {
            TelemetryMask::ALL
        } else {
            TelemetryMask(self.theme_mask.load(Ordering::Relaxed))
        }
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
        notify_wake(&self.wake);
        if let Some(h) = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = h.join();
        }
    }
}

fn notify_wake(wake: &(Mutex<bool>, Condvar)) {
    let mut g = wake.0.lock().unwrap_or_else(|e| e.into_inner());
    *g = true;
    wake.1.notify_one();
}

fn wait_wake(wake: &(Mutex<bool>, Condvar), timeout: Duration) {
    let mut g = wake.0.lock().unwrap_or_else(|e| e.into_inner());
    if *g {
        *g = false;
        return;
    }
    let (mut g, _) = wake
        .1
        .wait_timeout(g, timeout)
        .unwrap_or_else(|e| e.into_inner());
    *g = false;
}

impl Drop for TelemetryWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}
