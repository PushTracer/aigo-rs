//! Pure-Rust dynamic loader for NVIDIA Management Library (`nvml.dll`).
//! Read-only sensor queries only; never modifies clocks, fans, or power limits.

use std::ffi::{c_char, c_void, CStr};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const NVML_SUCCESS: i32 = 0;
const NVML_TEMPERATURE_GPU: i32 = 0;
const NVML_CLOCK_GRAPHICS: i32 = 0;
const NVML_CLOCK_MEM: i32 = 2;

#[repr(C)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnInitV2 = unsafe extern "C" fn() -> i32;
type FnShutdown = unsafe extern "C" fn() -> i32;
type FnGetHandle = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type FnGetName = unsafe extern "C" fn(*mut c_void, *mut c_char, u32) -> i32;
type FnGetTemp = unsafe extern "C" fn(*mut c_void, i32, *mut u32) -> i32;
type FnGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type FnGetPower = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type FnGetClock = unsafe extern "C" fn(*mut c_void, i32, *mut u32) -> i32;
type FnGetMemory = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;
type FnGetFan = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type FnGetPState = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type FnGetDriver = unsafe extern "C" fn(*mut c_char, u32) -> i32;

/// Read-only GPU snapshot returned by NVML.
#[derive(Debug, Clone, Default)]
pub struct NvmlReading {
    pub name: String,
    pub driver_version: String,
    pub usage_pct: Option<f32>,
    pub mem_util_pct: Option<f32>,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub freq_mhz: Option<u32>,
    pub mem_freq_mhz: Option<u32>,
    pub mem_used_mb: Option<u64>,
    pub mem_total_mb: Option<u64>,
    pub fan_pct: Option<u32>,
    pub pstate: Option<u32>,
}

/// Safe RAII wrapper around dynamically loaded `nvml.dll`.
pub struct NvmlReader {
    module: HMODULE,
    device: *mut c_void,
    name: String,
    adapters: Vec<(String, String)>,
    driver: String,
    fn_shutdown: FnShutdown,
    fn_get_temp: Option<FnGetTemp>,
    fn_get_util: Option<FnGetUtil>,
    fn_get_power: Option<FnGetPower>,
    fn_get_clock: Option<FnGetClock>,
    fn_get_memory: Option<FnGetMemory>,
    fn_get_fan: Option<FnGetFan>,
    fn_get_pstate: Option<FnGetPState>,
}

// SAFETY: NVML calls are internally thread-safe on Windows and we own the handle inside a single worker.
unsafe impl Send for NvmlReader {}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.fn_shutdown)();
            if !self.module.is_null() {
                FreeLibrary(self.module);
            }
        }
    }
}

impl NvmlReader {
    pub fn try_new() -> Option<Self> {
        Self::for_adapter(None)
    }

    pub fn adapters(&self) -> &[(String, String)] {
        &self.adapters
    }

    pub fn for_adapter(preferred: Option<&str>) -> Option<Self> {
        let candidates = [
            std::env::var_os("SystemRoot")
                .map(|p| std::path::PathBuf::from(p).join(r"System32\nvml.dll")),
            std::env::var_os("ProgramFiles")
                .map(|p| std::path::PathBuf::from(p).join(r"NVIDIA Corporation\NVSMI\nvml.dll")),
        ];
        let mut module: HMODULE = null_mut();
        for path in candidates.into_iter().flatten().filter(|p| p.is_absolute()) {
            let path = path.to_str()?;
            let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            if !h.is_null() {
                module = h;
                break;
            }
        }
        if module.is_null() {
            return None;
        }

        // Every required-symbol failure releases the module, even on partial driver installs.
        let (Some(init), Some(fn_shutdown), Some(handle)) = (unsafe {
            (
                load_sym::<FnInitV2>(module, c"nvmlInit_v2"),
                load_sym::<FnShutdown>(module, c"nvmlShutdown"),
                load_sym::<FnGetHandle>(module, c"nvmlDeviceGetHandleByIndex_v2"),
            )
        }) else {
            unsafe { FreeLibrary(module) };
            return None;
        };
        if unsafe { init() } != NVML_SUCCESS {
            unsafe { FreeLibrary(module) };
            return None;
        }
        type Count = unsafe extern "C" fn(*mut u32) -> i32;
        let count = unsafe { load_sym::<Count>(module, c"nvmlDeviceGetCount_v2") };
        let name_fn = unsafe { load_sym::<FnGetName>(module, c"nvmlDeviceGetName") };
        let uuid = unsafe { load_sym::<FnGetName>(module, c"nvmlDeviceGetUUID") };
        let mut n = 1;
        if count.is_some_and(|f| unsafe { f(&mut n) } != NVML_SUCCESS) {
            n = 1;
        }
        let mut adapters = vec![];
        let mut handles = vec![];
        for index in 0..n.min(64) {
            let mut dev = null_mut();
            if unsafe { handle(index, &mut dev) } != NVML_SUCCESS || dev.is_null() {
                continue;
            }
            let query = |f: FnGetName| {
                let mut buf = [0u8; 128];
                if unsafe { f(dev, buf.as_mut_ptr().cast(), 128) } == NVML_SUCCESS {
                    c_buf_to_string(&buf)
                } else {
                    None
                }
            };
            let name = name_fn
                .and_then(query)
                .unwrap_or_else(|| format!("NVIDIA GPU {index}"));
            let id = uuid.and_then(query).unwrap_or_default();
            adapters.push((id, name));
            handles.push(dev);
        }
        let Some(selected) = adapter_index(&adapters, preferred) else {
            unsafe {
                fn_shutdown();
                FreeLibrary(module);
            }
            return None;
        };
        let device = handles[selected];
        let name = adapters[selected].1.clone();
        let fn_get_driver: Option<FnGetDriver> =
            unsafe { load_sym(module, c"nvmlSystemGetDriverVersion") };
        let driver = fn_get_driver
            .and_then(|f| {
                let mut buf = [0u8; 80];
                if unsafe { f(buf.as_mut_ptr() as *mut c_char, buf.len() as u32) } == NVML_SUCCESS {
                    c_buf_to_string(&buf)
                } else {
                    None
                }
            })
            .unwrap_or_default();

        Some(Self {
            module,
            device,
            name,
            adapters,
            driver,
            fn_shutdown,
            fn_get_temp: unsafe { load_sym(module, c"nvmlDeviceGetTemperature") },
            fn_get_util: unsafe { load_sym(module, c"nvmlDeviceGetUtilizationRates") },
            fn_get_power: unsafe { load_sym(module, c"nvmlDeviceGetPowerUsage") },
            fn_get_clock: unsafe { load_sym(module, c"nvmlDeviceGetClockInfo") },
            fn_get_memory: unsafe { load_sym(module, c"nvmlDeviceGetMemoryInfo") },
            fn_get_fan: unsafe { load_sym(module, c"nvmlDeviceGetFanSpeed") },
            fn_get_pstate: unsafe { load_sym(module, c"nvmlDeviceGetPerformanceState") },
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn driver_version(&self) -> &str {
        &self.driver
    }

    /// Reads current GPU temperature, utilization, power, clock, VRAM, and fan percentage.
    pub fn read(&self) -> NvmlReading {
        let mut r = NvmlReading {
            name: self.name.clone(),
            driver_version: self.driver.clone(),
            ..NvmlReading::default()
        };

        if let Some(f) = self.fn_get_temp {
            let mut val = 0u32;
            if unsafe { f(self.device, NVML_TEMPERATURE_GPU, &mut val) } == NVML_SUCCESS {
                r.temp_c = Some(val as f32);
            }
        }
        if let Some(f) = self.fn_get_util {
            let mut util = NvmlUtilization { gpu: 0, memory: 0 };
            if unsafe { f(self.device, &mut util) } == NVML_SUCCESS {
                r.usage_pct = Some(util.gpu as f32);
                r.mem_util_pct = Some(util.memory as f32);
            }
        }
        if let Some(f) = self.fn_get_power {
            let mut mw = 0u32;
            if unsafe { f(self.device, &mut mw) } == NVML_SUCCESS {
                r.power_w = Some(mw as f32 / 1000.0);
            }
        }
        if let Some(f) = self.fn_get_clock {
            let mut mhz = 0u32;
            if unsafe { f(self.device, NVML_CLOCK_GRAPHICS, &mut mhz) } == NVML_SUCCESS {
                r.freq_mhz = Some(mhz);
            }
            let mut mem_mhz = 0u32;
            if unsafe { f(self.device, NVML_CLOCK_MEM, &mut mem_mhz) } == NVML_SUCCESS {
                r.mem_freq_mhz = Some(mem_mhz);
            }
        }
        if let Some(f) = self.fn_get_memory {
            let mut mem = NvmlMemory {
                total: 0,
                free: 0,
                used: 0,
            };
            if unsafe { f(self.device, &mut mem) } == NVML_SUCCESS {
                r.mem_used_mb = Some(mem.used / (1024 * 1024));
                r.mem_total_mb = Some(mem.total / (1024 * 1024));
            }
        }
        if let Some(f) = self.fn_get_fan {
            let mut pct = 0u32;
            if unsafe { f(self.device, &mut pct) } == NVML_SUCCESS {
                r.fan_pct = Some(pct);
            }
        }
        if let Some(f) = self.fn_get_pstate {
            let mut pstate = 0i32;
            if unsafe { f(self.device, &mut pstate) } == NVML_SUCCESS && pstate >= 0 {
                r.pstate = Some(pstate as u32);
            }
        }

        r
    }
}

unsafe fn load_sym<T: Copy>(module: HMODULE, name: &CStr) -> Option<T> {
    let proc = GetProcAddress(module, name.as_ptr() as *const u8)?;
    Some(std::mem::transmute_copy::<_, T>(&proc))
}

fn c_buf_to_string(buf: &[u8]) -> Option<String> {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    Some(String::from_utf8_lossy(&buf[..len]).trim().to_string())
}

fn adapter_index(devices: &[(String, String)], preferred: Option<&str>) -> Option<usize> {
    if devices.is_empty() {
        return None;
    }
    Some(
        devices
            .iter()
            .position(|(id, _)| !id.is_empty() && Some(id.as_str()) == preferred)
            .unwrap_or_default(),
    )
}

#[test]
fn stable_gpu_selection_and_removal() {
    let mut devices = vec![("a".into(), "same".into()), ("b".into(), "same".into())];
    assert_eq!(adapter_index(&devices, Some("b")), Some(1));
    devices.reverse();
    assert_eq!(adapter_index(&devices, Some("b")), Some(0));
    devices.remove(0);
    assert_eq!(adapter_index(&devices, Some("b")), Some(0));
    assert_eq!(adapter_index(&[], None), None);
}
