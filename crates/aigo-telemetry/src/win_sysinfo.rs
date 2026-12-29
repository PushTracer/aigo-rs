//! Pure-Rust Win32 system metrics and registry-based static hardware specification reader.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD,
    REG_SZ,
};
use windows_sys::Win32::System::SystemInformation::{
    GetLocalTime, GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes, GetSystemTimes};

use crate::model::SystemSpec;

/// Stateful delta sampler for CPU usage, process CPU usage, and network RX/TX rates.
pub struct WinSysSampler {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    prev_rx: u64,
    prev_tx: u64,
    prev_net_time: Instant,
    network: Option<String>,
    prev_proc_kernel: u64,
    prev_proc_user: u64,
    prev_proc_wall: Instant,
    num_cpus: u32,
}

impl Default for WinSysSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl WinSysSampler {
    pub fn new() -> Self {
        let (idle, kernel, user) = read_system_times();
        let (rx, tx, _) = read_network_totals(None);
        let (proc_kernel, proc_user) = read_process_times();
        let mut sys_info: SYSTEM_INFO = unsafe { zeroed() };
        unsafe { GetSystemInfo(&mut sys_info) };
        let num_cpus = sys_info.dwNumberOfProcessors.max(1);
        let now = Instant::now();
        Self {
            prev_idle: idle,
            prev_kernel: kernel,
            prev_user: user,
            prev_rx: rx,
            prev_tx: tx,
            prev_net_time: now,
            network: None,
            prev_proc_kernel: proc_kernel,
            prev_proc_user: proc_user,
            prev_proc_wall: now,
            num_cpus,
        }
    }

    /// Samples current process total CPU usage % normalized by logical core count
    /// (matches Windows Task Manager scale, `0.0..=100.0`).
    pub fn sample_process_cpu_pct(&mut self) -> f32 {
        let (kernel, user) = read_process_times();
        let now = Instant::now();
        let d_proc = kernel
            .saturating_sub(self.prev_proc_kernel)
            .saturating_add(user.saturating_sub(self.prev_proc_user));
        let wall_100ns = now.duration_since(self.prev_proc_wall).as_nanos() / 100;
        self.prev_proc_kernel = kernel;
        self.prev_proc_user = user;
        self.prev_proc_wall = now;

        if wall_100ns < 10_000 {
            return 0.0;
        }
        ((d_proc as f64 / (wall_100ns as f64 * self.num_cpus as f64)) * 100.0).clamp(0.0, 100.0)
            as f32
    }

    pub fn sample_cpu_usage(&mut self) -> f32 {
        let (idle, kernel, user) = read_system_times();
        let d_idle = idle.saturating_sub(self.prev_idle);
        let d_kernel = kernel.saturating_sub(self.prev_kernel);
        let d_user = user.saturating_sub(self.prev_user);
        self.prev_idle = idle;
        self.prev_kernel = kernel;
        self.prev_user = user;

        let total = d_kernel.saturating_add(d_user);
        if total == 0 {
            return 0.0;
        }
        let busy = total.saturating_sub(d_idle);
        ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
    }

    pub fn select_network(&mut self, network: Option<String>) {
        self.network = network;
        (self.prev_rx, self.prev_tx, _) = read_network_totals(self.network.as_deref());
        self.prev_net_time = Instant::now();
    }
    pub fn sample_net_kbps(&mut self) -> (f32, f32) {
        let (rx, tx, _) = read_network_totals(self.network.as_deref());
        let now = Instant::now();
        let dt = now.duration_since(self.prev_net_time).as_secs_f64();
        let d_rx = rx.saturating_sub(self.prev_rx);
        let d_tx = tx.saturating_sub(self.prev_tx);
        self.prev_rx = rx;
        self.prev_tx = tx;
        self.prev_net_time = now;

        if dt <= 0.01 || dt > 10.0 {
            return (0.0, 0.0);
        }
        let rx_kbps = (d_rx as f64 / 1024.0 / dt) as f32;
        let tx_kbps = (d_tx as f64 / 1024.0 / dt) as f32;
        (rx_kbps, tx_kbps)
    }
}

/// Returns `(total_mb, used_mb, free_mb, usage_pct)`.
pub fn read_memory() -> (u64, u64, u64, f32) {
    let mut mem: MEMORYSTATUSEX = unsafe { zeroed() };
    mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    if unsafe { GlobalMemoryStatusEx(&mut mem) } == 0 {
        return (0, 0, 0, 0.0);
    }
    let total_mb = mem.ullTotalPhys / (1024 * 1024);
    let free_mb = mem.ullAvailPhys / (1024 * 1024);
    let used_mb = total_mb.saturating_sub(free_mb);
    let pct = if total_mb > 0 {
        (used_mb as f32 / total_mb as f32) * 100.0
    } else {
        0.0
    };
    (total_mb, used_mb, free_mb, pct)
}

/// Returns overall fixed-drive disk usage percentage (`0..=100`).
pub fn read_disk_usage_pct() -> (f32, Vec<String>) {
    let mask = unsafe { GetLogicalDrives() };
    let mut total_bytes: u64 = 0;
    let mut free_bytes: u64 = 0;
    let mut summaries = Vec::new();

    for i in 0..26u32 {
        if (mask >> i) & 1 == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok != 0 && total > 0 {
            total_bytes = total_bytes.saturating_add(total);
            free_bytes = free_bytes.saturating_add(free);
            let used_gb = total.saturating_sub(free) as f64 / (1024.0 * 1024.0 * 1024.0);
            let total_gb = total as f64 / (1024.0 * 1024.0 * 1024.0);
            summaries.push(format!("{letter}: {used_gb:.0} / {total_gb:.0} GB"));
        }
    }

    let pct = if total_bytes > 0 {
        (total_bytes.saturating_sub(free_bytes) as f64 / total_bytes as f64 * 100.0) as f32
    } else {
        0.0
    };
    (pct, summaries)
}

/// Returns the current process resident working set size in MiB.
pub fn read_process_rss_mb() -> f32 {
    read_process_memory_mb().0
}

/// Returns `(working_set_mb, private_usage_mb)` for the current process.
pub fn read_process_memory_mb() -> (f32, f32) {
    let mut pmc: PROCESS_MEMORY_COUNTERS_EX = unsafe { zeroed() };
    pmc.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut _,
            pmc.cb,
        )
    };
    if ok == 0 {
        return (0.0, 0.0);
    }
    let mib = 1024.0 * 1024.0;
    (
        pmc.WorkingSetSize as f32 / mib,
        pmc.PrivateUsage as f32 / mib,
    )
}

/// Returns the current system uptime in seconds.
pub fn read_uptime_secs() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

/// Reads the live average CPU frequency (MHz) across logical processors via `powrprof.dll`
/// `CallNtPowerInformation(ProcessorInformation)` (strictly read-only).
pub fn read_cpu_current_mhz() -> Option<u32> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ProcessorPowerInfo {
        number: u32,
        max_mhz: u32,
        current_mhz: u32,
        mhz_limit: u32,
        max_idle_state: u32,
        current_idle_state: u32,
    }
    type FnCallNtPowerInfo = unsafe extern "system" fn(
        i32,
        *const core::ffi::c_void,
        u32,
        *mut core::ffi::c_void,
        u32,
    ) -> i32;

    static CALL_NT_POWER_INFO: std::sync::OnceLock<Option<FnCallNtPowerInfo>> =
        std::sync::OnceLock::new();
    let func = (*CALL_NT_POWER_INFO.get_or_init(|| unsafe {
        let wide: Vec<u16> = "powrprof.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryW(wide.as_ptr());
        if hmod.is_null() {
            return None;
        }
        let proc = GetProcAddress(hmod, c"CallNtPowerInformation".as_ptr() as *const u8)?;
        Some(std::mem::transmute_copy::<_, FnCallNtPowerInfo>(&proc))
    }))?;

    let mut sys_info: SYSTEM_INFO = unsafe { zeroed() };
    unsafe { GetSystemInfo(&mut sys_info) };
    let count = sys_info.dwNumberOfProcessors.clamp(1, 256) as usize;
    let mut infos = vec![ProcessorPowerInfo::default(); count];
    let byte_len = (count * size_of::<ProcessorPowerInfo>()) as u32;
    // 11 = ProcessorInformation
    let status = unsafe {
        func(
            11,
            std::ptr::null(),
            0,
            infos.as_mut_ptr() as *mut core::ffi::c_void,
            byte_len,
        )
    };
    if status != 0 {
        return None;
    }
    let (sum, valid) = infos
        .iter()
        .filter(|i| i.current_mhz > 0)
        .fold((0u64, 0u64), |(s, c), i| (s + i.current_mhz as u64, c + 1));
    sum.checked_div(valid).map(|value| value as u32)
}

/// Returns `(timestamp_ms, "HH:MM", "HH:MM:SS", "YYYY-MM-DD")`.
pub fn read_local_clock() -> (u64, String, String, String) {
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe {
        GetLocalTime(&mut st);
    }
    let hm = format!("{:02}:{:02}", st.wHour, st.wMinute);
    let hms = format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond);
    let date = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
    (ts_ms, hm, hms, date)
}

/// Reads static hardware specification once via Windows Registry + Win32 (<2 ms, no WMI).
pub fn read_static_spec(gpu_name: &str, gpu_driver: &str, gpu_vram_mb: u64) -> SystemSpec {
    let cpu_brand = reg_read_string(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0",
        "ProcessorNameString",
    )
    .unwrap_or_else(|| "Unknown CPU".to_string());
    let cpu_base_mhz = reg_read_dword(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0",
        "~MHz",
    )
    .unwrap_or(0);

    let mut sys_info: SYSTEM_INFO = unsafe { zeroed() };
    unsafe { GetSystemInfo(&mut sys_info) };

    let mb_vendor = reg_read_string(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\BIOS",
        "BaseBoardManufacturer",
    )
    .unwrap_or_default();
    let mb_product = reg_read_string(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\BIOS",
        "BaseBoardProduct",
    )
    .unwrap_or_default();
    let bios_version = reg_read_string(
        HKEY_LOCAL_MACHINE,
        "HARDWARE\\DESCRIPTION\\System\\BIOS",
        "BIOSVersion",
    )
    .unwrap_or_default();

    let os_name = reg_read_string(
        HKEY_LOCAL_MACHINE,
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "ProductName",
    )
    .unwrap_or_else(|| "Windows".to_string());
    let os_build = reg_read_string(
        HKEY_LOCAL_MACHINE,
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "CurrentBuild",
    )
    .unwrap_or_default();

    let (mem_total_mb, _, _, _) = read_memory();
    let (_, disks) = read_disk_usage_pct();
    let (_, _, adapters) = read_network_totals(None);

    SystemSpec {
        cpu_brand: cpu_brand.trim().to_string(),
        cpu_cores: sys_info.dwNumberOfProcessors,
        cpu_base_mhz,
        gpu_name: gpu_name.to_string(),
        gpu_driver: gpu_driver.to_string(),
        gpu_vram_mb,
        mem_total_mb,
        motherboard_vendor: mb_vendor.trim().to_string(),
        motherboard_product: mb_product.trim().to_string(),
        bios_version: bios_version.trim().to_string(),
        os_name,
        os_build,
        disks,
        network_adapters: adapters,
    }
}

fn read_process_times() -> (u64, u64) {
    let mut creation: FILETIME = unsafe { zeroed() };
    let mut exit: FILETIME = unsafe { zeroed() };
    let mut kernel: FILETIME = unsafe { zeroed() };
    let mut user: FILETIME = unsafe { zeroed() };
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return (0, 0);
    }
    (ft_to_u64(kernel), ft_to_u64(user))
}

fn read_system_times() -> (u64, u64, u64) {
    let mut idle: FILETIME = unsafe { zeroed() };
    let mut kernel: FILETIME = unsafe { zeroed() };
    let mut user: FILETIME = unsafe { zeroed() };
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return (0, 0, 0);
    }
    (ft_to_u64(idle), ft_to_u64(kernel), ft_to_u64(user))
}

#[inline]
fn ft_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_network_totals(selected: Option<&str>) -> (u64, u64, Vec<String>) {
    let mut table: *mut MIB_IF_TABLE2 = null_mut();
    let status = unsafe { GetIfTable2(&mut table) };
    if status != 0 || table.is_null() {
        return (0, 0, Vec::new());
    }

    let mut rx = 0u64;
    let mut tx = 0u64;
    let mut adapters = Vec::new();

    unsafe {
        let num = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), num);
        for row in rows {
            // Skip loopback (type 24) and inactive interfaces
            if row.Type == 24 || row.OperStatus != IfOperStatusUp {
                continue;
            }

            let desc_len = row
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Description.len());
            if desc_len > 0 {
                let name = String::from_utf16_lossy(&row.Description[..desc_len]);
                if selected.is_some_and(|v| v != name) {
                    continue;
                }
                rx = rx.saturating_add(row.InOctets);
                tx = tx.saturating_add(row.OutOctets);
                if !name.to_ascii_lowercase().contains("filter")
                    && !name.to_ascii_lowercase().contains("qos")
                    && !adapters.contains(&name)
                {
                    adapters.push(name);
                }
            }
        }
        FreeMibTable(table as *const _);
    }

    (rx, tx, adapters)
}

fn reg_read_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sub_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let val_w: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let mut hkey: HKEY = null_mut();
    if unsafe { RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
        return None;
    }

    let mut reg_type = 0u32;
    let mut buf_bytes = [0u8; 512];
    let mut data_len = buf_bytes.len() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            buf_bytes.as_mut_ptr(),
            &mut data_len,
        )
    };
    unsafe { RegCloseKey(hkey) };

    if rc != 0 || reg_type != REG_SZ || data_len < 2 {
        return None;
    }
    let u16_len = (data_len as usize) / 2;
    let mut wide = Vec::with_capacity(u16_len);
    for chunk in buf_bytes[..u16_len * 2].as_chunks::<2>().0 {
        wide.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    Some(String::from_utf16_lossy(&wide[..end]))
}

fn reg_read_dword(root: HKEY, subkey: &str, value_name: &str) -> Option<u32> {
    let sub_w: Vec<u16> = subkey.encode_utf16().chain(Some(0)).collect();
    let val_w: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let mut hkey: HKEY = null_mut();
    if unsafe { RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
        return None;
    }

    let mut reg_type = 0u32;
    let mut val = 0u32;
    let mut data_len = size_of::<u32>() as u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            &mut reg_type,
            &mut val as *mut u32 as *mut u8,
            &mut data_len,
        )
    };
    unsafe { RegCloseKey(hkey) };

    if rc != 0 || reg_type != REG_DWORD {
        return None;
    }
    Some(val)
}
