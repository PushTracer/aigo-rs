//! Background telemetry worker thread maintaining latest snapshot and sparkline ring buffer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::model::{SampleRate, SystemSpec, TelemetryMask, TelemetrySnapshot};
use crate::nvml::NvmlReader;
use crate::shared_mem::{read_preferred, ExternalSensorReadings, SourcePreferences};
use crate::win_sysinfo::{
    read_cpu_current_mhz, read_disk_usage_pct, read_local_clock, read_memory,
    read_process_memory_mb, read_static_spec, read_uptime_secs, WinSysSampler,
};

const HISTORY_CAP: usize = 60;

/// Synchronous telemetry collector usable standalone or inside [`TelemetryWorker`].
pub struct TelemetryCollector {
    preferences: SourcePreferences,
    vendor_name: &'static str,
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
        Self::for_adapter(None)
    }
    fn for_adapter(preferred: Option<&str>) -> Self {
        let nvml = if matches!(preferred, Some("amd" | "intel")) {
            None
        } else {
            NvmlReader::for_adapter(preferred)
        };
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
            preferences: Default::default(),
            vendor_name: match preferred {
                Some("amd") => "ADLX",
                Some("intel") => "IGCL",
                _ => "NVML",
            },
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
        self.sample_from(mask, None)
    }

    fn sample_from(
        &mut self,
        mask: TelemetryMask,
        reader: Option<&dyn crate::gpu::Reader>,
    ) -> TelemetrySnapshot {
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
        let cpu_freq_mhz = if mask.contains(TelemetryMask::CPU_FREQ) {
            read_cpu_current_mhz().or_else(|| Some(self.spec.cpu_base_mhz).filter(|&m| m > 0))
        } else {
            None
        };
        let gpu = if mask.contains(TelemetryMask::GPU_NVML) {
            reader
                .and_then(|r| r.read())
                .or_else(|| self.nvml.as_ref().map(|n| n.read()))
        } else {
            None
        };
        let need_gpu = mask.contains(TelemetryMask::GPU_NVML);
        let mut ext = if mask.contains(TelemetryMask::EXT_SENSORS)
            || (need_gpu
                && (gpu
                    .as_ref()
                    .is_none_or(|g| g.usage_pct.is_none() || g.temp_c.is_none())
                    || self.preferences.contains_key("gpu_usage_pct")
                    || self.preferences.contains_key("gpu_temp_c")))
        {
            read_preferred(&self.preferences)
        } else {
            ExternalSensorReadings::default()
        };
        if let Some(native) = gpu.as_ref() {
            merge_native_gpu(&mut ext, native, self.vendor_name, &self.preferences);
        }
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
            gpu_usage_pct: ext.gpu_usage_pct,
            gpu_temp_c: ext.gpu_temp_c,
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
            fps: ext.game_fps,
            ssd_temp_c: ext.ssd_temp_c,
            uptime_secs,
            sensor_sources: ext
                .sources
                .iter()
                .map(|&(key, name)| {
                    (
                        key.to_owned(),
                        ext.selected
                            .iter()
                            .find(|(k, _)| *k == key)
                            .map_or_else(|| name.to_owned(), |(_, id)| id.clone()),
                    )
                })
                .collect(),
            sensor_choices: ext
                .choices
                .into_iter()
                .map(|(key, id)| (key.into(), id))
                .collect(),
            stale_sources: ext.stale,
            sensor_source: ext.source.and_then(|_| {
                let mut names = Vec::new();
                for &(_, source) in &ext.sources {
                    if source != self.vendor_name && !names.contains(&source) {
                        names.push(source);
                    }
                }
                (!names.is_empty()).then(|| names.join(" + "))
            }),
            process_rss_mb,
            process_private_mb,
            process_cpu_pct,
        }
    }
}

fn merge_native_gpu(
    ext: &mut ExternalSensorReadings,
    native: &crate::NvmlReading,
    vendor: &'static str,
    prefs: &SourcePreferences,
) {
    for (key, slot, measured) in [
        ("gpu_temp_c", &mut ext.gpu_temp_c, native.temp_c),
        ("gpu_usage_pct", &mut ext.gpu_usage_pct, native.usage_pct),
    ] {
        let preferred = prefs.get(key).is_some_and(|choice| {
            ext.sources
                .iter()
                .any(|&(k, source)| k == key && source == choice)
                || ext.selected.iter().any(|(k, id)| *k == key && id == choice)
        });
        if measured.is_some() && !(preferred && slot.is_some()) {
            *slot = measured;
            ext.sources.retain(|(k, _)| *k != key);
            ext.selected.retain(|(k, _)| *k != key);
            ext.sources.push((key, vendor));
        }
    }
}

#[test]
fn partial_native_gpu_preserves_external_load_and_explicit_binding() {
    let mut ext = ExternalSensorReadings {
        gpu_usage_pct: Some(35.),
        gpu_temp_c: Some(62.),
        sources: vec![
            ("gpu_temp_c", "LibreHardwareMonitor"),
            ("gpu_usage_pct", "LibreHardwareMonitor"),
        ],
        ..Default::default()
    };
    let native = crate::NvmlReading {
        temp_c: Some(48.),
        ..Default::default()
    };
    let prefs = SourcePreferences::from([("gpu_temp_c".into(), "LibreHardwareMonitor".into())]);
    merge_native_gpu(&mut ext, &native, "IGCL", &prefs);
    assert_eq!(ext.gpu_temp_c, Some(62.));
    merge_native_gpu(&mut ext, &native, "IGCL", &Default::default());
    assert_eq!(ext.gpu_temp_c, Some(48.));
    assert_eq!(ext.gpu_usage_pct, Some(35.));
    assert!(ext.sources.contains(&("gpu_temp_c", "IGCL")));
}

/// Background worker thread periodically sampling hardware metrics.
pub struct TelemetryWorker {
    pub adapters: Vec<(String, String)>,
    pending_sources: Arc<Mutex<Option<SourcePreferences>>>,
    latest: Arc<RwLock<Arc<TelemetrySnapshot>>>,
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
        Self::spawn_for_adapter(rate, None)
    }
    pub fn spawn_for_adapter(rate: SampleRate, preferred: Option<&str>) -> Self {
        Self::spawn_selected(rate, preferred, None)
    }
    pub fn spawn_selected(
        rate: SampleRate,
        preferred: Option<&str>,
        network: Option<String>,
    ) -> Self {
        Self::spawn_configured(rate, preferred, network, Default::default())
    }
    pub fn spawn_configured(
        rate: SampleRate,
        preferred: Option<&str>,
        network: Option<String>,
        preferences: SourcePreferences,
    ) -> Self {
        let mut collector = TelemetryCollector::for_adapter(preferred);
        collector.preferences = preferences;
        let vendor = preferred.map(str::to_owned);
        collector.sys.select_network(network);
        let adapters = collector
            .nvml
            .as_ref()
            .map(|n| n.adapters().to_vec())
            .unwrap_or_default();
        let spec = collector.spec().clone();
        let initial = collector.sample();

        let mut worker = Self::from_snapshot(spec, initial, rate);
        worker.adapters = adapters;
        let t_sources = worker.pending_sources.clone();
        let t_latest = Arc::clone(&worker.latest);
        let t_history = Arc::clone(&worker.history);
        let t_interval = Arc::clone(&worker.interval_ms);
        let t_theme_mask = Arc::clone(&worker.theme_mask);
        let t_visible = Arc::clone(&worker.window_visible);
        let t_wake = Arc::clone(&worker.wake);
        let t_shutdown = Arc::clone(&worker.shutdown);

        let handle = thread::Builder::new()
            .name("aigo-telemetry".to_string())
            .spawn(move || {
                let reader = crate::gpu::open(vendor.as_deref());
                while !t_shutdown.load(Ordering::Relaxed) {
                    let visible = t_visible.load(Ordering::Relaxed);
                    let mask = if visible {
                        TelemetryMask::ALL
                    } else {
                        TelemetryMask(t_theme_mask.load(Ordering::Relaxed))
                    };

                    let period = t_interval.load(Ordering::Relaxed).max(200);
                    let wait = (!mask.is_empty()).then(|| {
                        Duration::from_millis(if mask.contains(TelemetryMask::CLOCK) && !visible {
                            period.min(1000)
                        } else {
                            period
                        })
                    });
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

                    if let Some(prefs) = t_sources.lock().unwrap().take() {
                        collector.preferences = prefs;
                        t_history.write().unwrap().clear();
                    }
                    let snap = collector.sample_from(mask, reader.as_deref());
                    if visible || mask.contains(TelemetryMask::HISTORY) {
                        if let Ok(mut h) = t_history.write() {
                            if h.len() >= HISTORY_CAP {
                                h.pop_front();
                            }
                            h.push_back(snap.clone());
                        }
                    }
                    // Publish only after history includes this sample.
                    if let Ok(mut g) = t_latest.write() {
                        *g = Arc::new(snap);
                    }
                }
            })
            .expect("spawn telemetry thread");

        worker.handle = Mutex::new(Some(handle));
        worker
    }

    /// Offline playback from a supplied snapshot. No sampler, vendor DLL or
    /// shared-memory mapping is created until a live worker is explicitly spawned.
    pub fn from_snapshot(spec: SystemSpec, initial: TelemetrySnapshot, rate: SampleRate) -> Self {
        let adapters = Vec::new();
        let latest = Arc::new(RwLock::new(Arc::new(initial.clone())));
        let mut hist_init = VecDeque::with_capacity(HISTORY_CAP);
        hist_init.push_back(initial);
        let history = Arc::new(RwLock::new(hist_init));

        let interval_ms = Arc::new(AtomicU64::new(rate.interval_ms()));
        let theme_mask = Arc::new(AtomicU32::new(TelemetryMask::ALL.0));
        let window_visible = Arc::new(AtomicBool::new(true));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let shutdown = Arc::new(AtomicBool::new(false));

        let pending_sources = Arc::new(Mutex::new(None));
        Self {
            adapters,
            pending_sources,
            latest,
            history,
            spec,
            interval_ms,
            theme_mask,
            window_visible,
            wake,
            shutdown,
            handle: Mutex::new(None),
        }
    }

    pub fn set_sensor_sources(&self, prefs: SourcePreferences) {
        *self.pending_sources.lock().unwrap() = Some(prefs);
        notify_wake(&self.wake);
    }

    pub fn set_sample_rate(&self, rate: SampleRate) {
        self.interval_ms
            .store(rate.interval_ms(), Ordering::Relaxed);
        notify_wake(&self.wake);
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
        self.latest_shared().as_ref().clone()
    }

    pub fn latest_shared(&self) -> Arc<TelemetrySnapshot> {
        self.latest
            .read()
            .map(|g| Arc::clone(&g))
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

// Consume pending notifications even when collection is disabled. A stale
// rate-change notification must never turn an empty mask into a busy loop.
fn wait_wake(wake: &(Mutex<bool>, Condvar), timeout: Option<Duration>) {
    let g = wake.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut g = match timeout {
        None => wake
            .1
            .wait_while(g, |pending| !*pending)
            .unwrap_or_else(|e| e.into_inner()),
        Some(t) => {
            wake.1
                .wait_timeout_while(g, t, |pending| !*pending)
                .unwrap_or_else(|e| e.into_inner())
                .0
        }
    };
    *g = false;
}

#[test]
fn idle_wait_consumes_notifications_once() {
    let wake = (Mutex::new(false), Condvar::new());
    for timeout in [None, Some(Duration::ZERO)] {
        notify_wake(&wake);
        notify_wake(&wake);
        wait_wake(&wake, timeout);
        assert!(!*wake.0.lock().unwrap());
    }
}

impl Drop for TelemetryWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}
