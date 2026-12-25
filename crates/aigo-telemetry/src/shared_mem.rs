//! Strictly read-only shared memory sensor bridge for optional HWiNFO64 / LibreHardwareMonitor.
//! Opens mappings with `FILE_MAP_READ` only; never installs drivers or writes to sensors.

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
};

/// Enriched read-only sensor readings from external monitoring tools when running.
#[derive(Debug, Clone, Default)]
pub struct ExternalSensorReadings {
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub cpu_fan_rpm: Option<u32>,
    pub pump_rpm: Option<u32>,
    pub gpu_hotspot_c: Option<f32>,
    pub source: Option<&'static str>,
}

/// Attempts to read HWiNFO64 (`Global\HWiNFO_SENS_SM2`) or LHM shared memory in read-only mode.
pub fn read_external_sensors() -> ExternalSensorReadings {
    if let Some(r) = try_read_hwinfo() {
        return r;
    }
    if let Some(r) = try_read_lhm_json() {
        return r;
    }
    ExternalSensorReadings::default()
}

fn try_read_hwinfo() -> Option<ExternalSensorReadings> {
    let name: Vec<u16> = "Global\\HWiNFO_SENS_SM2".encode_utf16().chain(Some(0)).collect();
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }

    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    let mut out = ExternalSensorReadings::default();

    if !view.Value.is_null() {
        unsafe {
            let base = view.Value as *const u8;
            // HWiNFO_SENSORS_SHARED_MEM2 header (44 bytes):
            // 0: dwSignature ("HWiS" = 0x53695748)
            // 20: dwOffsetOfSensorSection, 24: dwSizeOfSensorElement, 28: dwNumSensorElements
            // 32: dwOffsetOfReadingSection, 36: dwSizeOfReadingElement, 40: dwNumReadingElements
            let sig = read_u32_le(base, 0);
            if sig == 0x5369_5748 {
                let reading_off = read_u32_le(base, 32) as usize;
                let reading_size = read_u32_le(base, 36) as usize;
                let reading_count = read_u32_le(base, 40) as usize;

                if reading_size >= 284 && reading_count > 0 && reading_count <= 4096 {
                    out.source = Some("HWiNFO64");
                    for i in 0..reading_count {
                        let ptr = base.add(reading_off + i * reading_size);
                        let sensor_type = read_u32_le(ptr, 0); // 1=Temp, 2=Volt, 3=Fan, 5=Power
                        let label = read_ascii_z(ptr.add(12), 128).to_ascii_lowercase();
                        let value = read_f64_le(ptr, 284) as f32;

                        if sensor_type == 1 && value > 0.0 && value < 130.0 {
                            if out.cpu_temp_c.is_none()
                                && (label.contains("cpu (tctl")
                                    || label.contains("cpu package")
                                    || label == "cpu")
                            {
                                out.cpu_temp_c = Some(value);
                            } else if out.gpu_hotspot_c.is_none() && label.contains("hot spot") {
                                out.gpu_hotspot_c = Some(value);
                            }
                        } else if sensor_type == 5 && value >= 0.0 && value < 1000.0 {
                            if out.cpu_power_w.is_none() && label.contains("cpu package power") {
                                out.cpu_power_w = Some(value);
                            }
                        } else if sensor_type == 3 && value >= 0.0 && value < 15000.0 {
                            if out.pump_rpm.is_none()
                                && (label.contains("pump") || label.contains("aio"))
                            {
                                out.pump_rpm = Some(value.round() as u32);
                            } else if out.cpu_fan_rpm.is_none() && label.contains("cpu") {
                                out.cpu_fan_rpm = Some(value.round() as u32);
                            }
                        }
                    }
                }
            }
            UnmapViewOfFile(view);
        }
    }

    unsafe {
        CloseHandle(handle);
    }

    if out.source.is_some() {
        Some(out)
    } else {
        None
    }
}

fn try_read_lhm_json() -> Option<ExternalSensorReadings> {
    let name: Vec<u16> = "Global\\LHM_SharedMemory".encode_utf16().chain(Some(0)).collect();
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr()) };
    if handle.is_null() {
        return None;
    }
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    let mut out = ExternalSensorReadings::default();

    if !view.Value.is_null() {
        unsafe {
            let base = view.Value as *const u8;
            let len = read_u32_le(base, 0) as usize;
            if len > 2 && len < 65_536 {
                let slice = std::slice::from_raw_parts(base.add(4), len);
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(slice) {
                    out.source = Some("LibreHardwareMonitor");
                    out.cpu_temp_c = val.get("cpu_temp").and_then(|v| v.as_f64()).map(|v| v as f32);
                    out.cpu_power_w = val.get("cpu_power").and_then(|v| v.as_f64()).map(|v| v as f32);
                    out.cpu_fan_rpm = val.get("cpu_fan_rpm").and_then(|v| v.as_u64()).map(|v| v as u32);
                    out.pump_rpm = val.get("pump_rpm").and_then(|v| v.as_u64()).map(|v| v as u32);
                    out.gpu_hotspot_c = val
                        .get("gpu_hotspot")
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32);
                }
            }
            UnmapViewOfFile(view);
        }
    }

    unsafe {
        CloseHandle(handle);
    }

    if out.source.is_some() {
        Some(out)
    } else {
        None
    }
}

unsafe fn read_u32_le(base: *const u8, offset: usize) -> u32 {
    let mut b = [0u8; 4];
    std::ptr::copy_nonoverlapping(base.add(offset), b.as_mut_ptr(), 4);
    u32::from_le_bytes(b)
}

unsafe fn read_f64_le(base: *const u8, offset: usize) -> f64 {
    let mut b = [0u8; 8];
    std::ptr::copy_nonoverlapping(base.add(offset), b.as_mut_ptr(), 8);
    f64::from_le_bytes(b)
}

unsafe fn read_ascii_z(ptr: *const u8, max_len: usize) -> String {
    let slice = std::slice::from_raw_parts(ptr, max_len);
    let len = slice.iter().position(|&b| b == 0).unwrap_or(max_len);
    String::from_utf8_lossy(&slice[..len]).into_owned()
}
