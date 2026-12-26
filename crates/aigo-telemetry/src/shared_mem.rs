//! Strictly read-only external sensor bridge supporting:
//! 1. **HWiNFO64** (`Global\HWiNFO_SENS_SM2` / `Local\HWiNFO_SENS_SM2`)
//! 2. **AIDA64** (`AIDA64_SensorValues` / `Global\AIDA64_SensorValues`)
//! 3. **MSI Afterburner** (`MAHMSharedMemory` / `Global\MAHMSharedMemory`)
//! 4. **LibreHardwareMonitor** (`Global\LHM_SharedMemory` + throttled `127.0.0.1:8085/data.json`)
//!
//! Opens all mappings strictly with `FILE_MAP_READ`; never installs drivers or writes to sensors.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ,
};

const LHM_HTTP_RETRY_INTERVAL: Duration = Duration::from_secs(5);
const LHM_HTTP_CONNECT_TIMEOUT: Duration = Duration::from_millis(50);
const LHM_HTTP_IO_TIMEOUT: Duration = Duration::from_millis(120);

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

/// Attempts to read HWiNFO64, AIDA64, MSI Afterburner, or LibreHardwareMonitor in read-only mode.
pub fn read_external_sensors() -> ExternalSensorReadings {
    if let Some(r) = try_read_hwinfo() {
        return r;
    }
    if let Some(r) = try_read_aida64() {
        return r;
    }
    if let Some(r) = try_read_afterburner() {
        return r;
    }
    if let Some(r) = try_read_lhm_json() {
        return r;
    }
    if let Some(r) = try_read_lhm_http_throttled() {
        return r;
    }
    ExternalSensorReadings::default()
}

fn open_readonly_mapping(names: &[&str]) -> Option<windows_sys::Win32::Foundation::HANDLE> {
    for name in names {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr()) };
        if !handle.is_null() {
            return Some(handle);
        }
    }
    None
}

fn matches_cpu_temp_label(lower: &str) -> bool {
    lower.contains("tctl")
        || lower.contains("tdie")
        || lower.contains("cpu package")
        || lower.contains("cpu die")
        || lower.contains("ccd1")
        || lower.contains("core temperatures")
        || lower.contains("cpu (")
        || lower == "cpu"
        || lower == "cpu temperature"
}

fn matches_cpu_power_label(lower: &str) -> bool {
    lower.contains("cpu package power")
        || lower.contains("cpu ppt")
        || lower == "package power"
        || lower == "cpu power"
}

fn matches_gpu_hotspot_label(lower: &str) -> bool {
    lower.contains("hot spot") || lower.contains("hotspot")
}

fn matches_pump_label(lower: &str) -> bool {
    lower.contains("pump") || lower.contains("aio") || lower.contains("water")
}

fn try_read_hwinfo() -> Option<ExternalSensorReadings> {
    let handle = open_readonly_mapping(&["Global\\HWiNFO_SENS_SM2", "Local\\HWiNFO_SENS_SM2"])?;
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    let mut out = ExternalSensorReadings::default();

    if !view.Value.is_null() {
        unsafe {
            let base = view.Value as *const u8;
            // HWiNFO_SENSORS_SHARED_MEM2 header (44 bytes):
            // 0: dwSignature ("HWiS" = 0x53695748)
            // 32: dwOffsetOfReadingSection, 36: dwSizeOfReadingElement, 40: dwNumReadingElements
            let sig = read_u32_le(base, 0);
            if sig == 0x5369_5748 {
                let reading_off = read_u32_le(base, 32) as usize;
                let reading_size = read_u32_le(base, 36) as usize;
                let reading_count = read_u32_le(base, 40) as usize;

                if reading_size >= 292 && reading_count > 0 && reading_count <= 4096 {
                    out.source = Some("HWiNFO64");
                    for i in 0..reading_count {
                        let ptr = base.add(reading_off + i * reading_size);
                        let sensor_type = read_u32_le(ptr, 0); // 1=Temp, 2=Volt, 3=Fan, 5=Power
                        let orig = read_ascii_z(ptr.add(12), 128).to_ascii_lowercase();
                        let user = read_ascii_z(ptr.add(140), 128).to_ascii_lowercase();
                        let value = read_f64_le(ptr, 284) as f32;
                        if !value.is_finite() {
                            continue;
                        }

                        if sensor_type == 1 && value > 0.0 && value < 130.0 {
                            if out.cpu_temp_c.is_none()
                                && (matches_cpu_temp_label(&orig) || matches_cpu_temp_label(&user))
                            {
                                out.cpu_temp_c = Some(value);
                            } else if out.gpu_hotspot_c.is_none()
                                && (matches_gpu_hotspot_label(&orig)
                                    || matches_gpu_hotspot_label(&user))
                            {
                                out.gpu_hotspot_c = Some(value);
                            }
                        } else if sensor_type == 5 && value >= 0.0 && value < 1000.0 {
                            if out.cpu_power_w.is_none()
                                && (matches_cpu_power_label(&orig)
                                    || matches_cpu_power_label(&user))
                            {
                                out.cpu_power_w = Some(value);
                            }
                        } else if sensor_type == 3 && value >= 0.0 && value < 15000.0 {
                            if out.pump_rpm.is_none()
                                && (matches_pump_label(&orig) || matches_pump_label(&user))
                            {
                                out.pump_rpm = Some(value.round() as u32);
                            } else if out.cpu_fan_rpm.is_none()
                                && (orig.contains("cpu") || user.contains("cpu"))
                            {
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

fn try_read_aida64() -> Option<ExternalSensorReadings> {
    let handle = open_readonly_mapping(&["AIDA64_SensorValues", "Global\\AIDA64_SensorValues"])?;
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    let mut parsed = None;

    if !view.Value.is_null() {
        unsafe {
            let base = view.Value as *const u8;
            let xml = read_ascii_z(base, 65_536);
            parsed = parse_aida64_xml(&xml);
            UnmapViewOfFile(view);
        }
    }

    unsafe {
        CloseHandle(handle);
    }
    parsed
}

/// Parses AIDA64 shared-memory XML snippets (`<temp>`, `<pwr>`, `<fan>`).
pub fn parse_aida64_xml(xml: &str) -> Option<ExternalSensorReadings> {
    if xml.trim().is_empty() {
        return None;
    }
    let mut out = ExternalSensorReadings::default();
    let mut found_any = false;

    for tag in ["temp", "pwr", "fan"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let mut cursor = xml;
        while let Some(start) = cursor.find(&open) {
            let after = &cursor[start + open.len()..];
            let Some(end) = after.find(&close) else {
                break;
            };
            let body = &after[..end];
            cursor = &after[end + close.len()..];

            let id = extract_xml_tag(body, "id").unwrap_or("").to_ascii_uppercase();
            let label = extract_xml_tag(body, "label").unwrap_or("").to_ascii_lowercase();
            let Some(val_str) = extract_xml_tag(body, "value") else {
                continue;
            };
            let Ok(value) = val_str.trim().parse::<f32>() else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            found_any = true;

            match tag {
                "temp" if value > 0.0 && value < 130.0 => {
                    if out.cpu_temp_c.is_none()
                        && (matches!(id.as_str(), "TCPUPKG" | "TCPUDIODE" | "TCPU" | "TCPU1" | "TCCD1")
                            || label.contains("tctl")
                            || label.contains("tdie")
                            || label.contains("cpu package")
                            || label.contains("cpu diode")
                            || label == "cpu")
                    {
                        out.cpu_temp_c = Some(value);
                    } else if out.gpu_hotspot_c.is_none()
                        && (matches!(id.as_str(), "TGPU1HOT" | "TGPUHOT")
                            || matches_gpu_hotspot_label(&label))
                    {
                        out.gpu_hotspot_c = Some(value);
                    }
                }
                "pwr" if value >= 0.0 && value < 1000.0 => {
                    if out.cpu_power_w.is_none()
                        && (matches!(id.as_str(), "PCPU" | "PCPUPKG")
                            || matches_cpu_power_label(&label))
                    {
                        out.cpu_power_w = Some(value);
                    }
                }
                "fan" if value >= 0.0 && value < 15000.0 => {
                    if out.pump_rpm.is_none()
                        && (matches!(id.as_str(), "FPUMP" | "FWATER" | "FAIO")
                            || matches_pump_label(&label))
                    {
                        out.pump_rpm = Some(value.round() as u32);
                    } else if out.cpu_fan_rpm.is_none()
                        && (id == "FCPU" || label.contains("cpu"))
                    {
                        out.cpu_fan_rpm = Some(value.round() as u32);
                    }
                }
                _ => {}
            }
        }
    }

    if found_any {
        out.source = Some("AIDA64");
        Some(out)
    } else {
        None
    }
}

fn extract_xml_tag<'a>(body: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = body.find(&open)? + open.len();
    let end = body[start..].find(&close)?;
    Some(&body[start..start + end])
}

fn try_read_afterburner() -> Option<ExternalSensorReadings> {
    let handle = open_readonly_mapping(&["MAHMSharedMemory", "Global\\MAHMSharedMemory"])?;
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    let mut parsed = None;

    if !view.Value.is_null() {
        unsafe {
            let base = view.Value as *const u8;
            let sig = read_u32_le(base, 0);
            if sig == 0x4D41_484D {
                let header_size = read_u32_le(base, 8) as usize;
                let entry_count = read_u32_le(base, 12) as usize;
                let entry_size = read_u32_le(base, 16) as usize;
                if header_size >= 20
                    && header_size <= 1024
                    && entry_size >= 1304
                    && entry_size <= 4096
                    && entry_count <= 512
                {
                    let total_len = header_size.saturating_add(entry_count.saturating_mul(entry_size));
                    let slice = std::slice::from_raw_parts(base, total_len);
                    parsed = parse_mahm_buffer(slice);
                }
            }
            UnmapViewOfFile(view);
        }
    }

    unsafe {
        CloseHandle(handle);
    }
    parsed
}

/// Parses MSI Afterburner `MAHMSharedMemory` binary buffer.
pub fn parse_mahm_buffer(buf: &[u8]) -> Option<ExternalSensorReadings> {
    if buf.len() < 20 {
        return None;
    }
    let sig = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    if sig != 0x4D41_484D {
        return None;
    }
    let header_size = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
    let entry_count = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as usize;
    let entry_size = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]) as usize;

    if header_size < 20 || entry_size < 1304 || entry_count == 0 || entry_count > 512 {
        return None;
    }
    let required = header_size.checked_add(entry_count.checked_mul(entry_size)?)?;
    if buf.len() < required {
        return None;
    }

    let mut out = ExternalSensorReadings {
        source: Some("MSI Afterburner"),
        ..ExternalSensorReadings::default()
    };

    for i in 0..entry_count {
        let off = header_size + i * entry_size;
        let name_slice = &buf[off..off + 260];
        let name_end = name_slice.iter().position(|&b| b == 0).unwrap_or(260);
        let name = String::from_utf8_lossy(&name_slice[..name_end])
            .trim()
            .to_ascii_lowercase();
        let val_bytes = [
            buf[off + 1300],
            buf[off + 1301],
            buf[off + 1302],
            buf[off + 1303],
        ];
        let val = f32::from_le_bytes(val_bytes);
        if !val.is_finite() || val >= 1e15 {
            continue;
        }

        if name == "cpu temperature" && val > 0.0 && val < 130.0 {
            out.cpu_temp_c = Some(val);
        } else if name == "cpu power" && val >= 0.0 && val < 1000.0 {
            out.cpu_power_w = Some(val);
        } else if matches_gpu_hotspot_label(&name) && val > 0.0 && val < 130.0 {
            out.gpu_hotspot_c = Some(val);
        }
    }

    Some(out)
}

fn try_read_lhm_json() -> Option<ExternalSensorReadings> {
    let handle = open_readonly_mapping(&["Global\\LHM_SharedMemory", "Local\\LHM_SharedMemory"])?;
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

fn try_read_lhm_http_throttled() -> Option<ExternalSensorReadings> {
    static LAST_FAIL: Mutex<Option<Instant>> = Mutex::new(None);
    if let Ok(g) = LAST_FAIL.lock() {
        if let Some(ts) = *g {
            if ts.elapsed() < LHM_HTTP_RETRY_INTERVAL {
                return None;
            }
        }
    }

    let addr: SocketAddr = "127.0.0.1:8085".parse().ok()?;
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, LHM_HTTP_CONNECT_TIMEOUT) else {
        if let Ok(mut g) = LAST_FAIL.lock() {
            *g = Some(Instant::now());
        }
        return None;
    };
    let _ = stream.set_read_timeout(Some(LHM_HTTP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(LHM_HTTP_IO_TIMEOUT));
    if stream
        .write_all(b"GET /data.json HTTP/1.0\r\nHost: 127.0.0.1:8085\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return None;
    }

    let mut resp = Vec::with_capacity(32 * 1024);
    let _ = stream.take(2 * 1024 * 1024).read_to_end(&mut resp);
    let body_start = resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)?;
    let body = std::str::from_utf8(&resp[body_start..]).ok()?;
    let parsed = parse_lhm_http_json(body);
    if parsed.is_some() {
        if let Ok(mut g) = LAST_FAIL.lock() {
            *g = None;
        }
    } else if let Ok(mut g) = LAST_FAIL.lock() {
        *g = Some(Instant::now());
    }
    parsed
}

/// Parses LibreHardwareMonitor's built-in HTTP web server tree (`/data.json`).
pub fn parse_lhm_http_json(json_str: &str) -> Option<ExternalSensorReadings> {
    let root: serde_json::Value = serde_json::from_str(json_str).ok()?;
    let mut out = ExternalSensorReadings::default();
    walk_lhm_node(&root, "", &mut out);
    if out.cpu_temp_c.is_some()
        || out.cpu_power_w.is_some()
        || out.cpu_fan_rpm.is_some()
        || out.pump_rpm.is_some()
        || out.gpu_hotspot_c.is_some()
    {
        out.source = Some("LibreHardwareMonitor");
        Some(out)
    } else {
        None
    }
}

fn walk_lhm_node(node: &serde_json::Value, section: &str, out: &mut ExternalSensorReadings) {
    let text = node.get("Text").and_then(|v| v.as_str()).unwrap_or("");
    let lower = text.to_ascii_lowercase();
    let cur_section = match lower.as_str() {
        "temperatures" | "powers" | "fans" => lower.as_str(),
        _ => section,
    };

    if let Some(val_str) = node.get("Value").and_then(|v| v.as_str()) {
        if let Some(val) = parse_leading_f32(val_str) {
            match cur_section {
                "temperatures" if val > 0.0 && val < 130.0 => {
                    if out.cpu_temp_c.is_none() && matches_cpu_temp_label(&lower) {
                        out.cpu_temp_c = Some(val);
                    } else if out.gpu_hotspot_c.is_none() && matches_gpu_hotspot_label(&lower) {
                        out.gpu_hotspot_c = Some(val);
                    }
                }
                "powers" if val >= 0.0 && val < 1000.0 => {
                    if out.cpu_power_w.is_none()
                        && (lower == "package" || matches_cpu_power_label(&lower))
                    {
                        out.cpu_power_w = Some(val);
                    }
                }
                "fans" if val >= 0.0 && val < 15000.0 => {
                    if out.pump_rpm.is_none() && matches_pump_label(&lower) {
                        out.pump_rpm = Some(val.round() as u32);
                    } else if out.cpu_fan_rpm.is_none() && lower.contains("cpu") {
                        out.cpu_fan_rpm = Some(val.round() as u32);
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(children) = node.get("Children").and_then(|v| v.as_array()) {
        for child in children {
            walk_lhm_node(child, cur_section, out);
        }
    }
}

fn parse_leading_f32(s: &str) -> Option<f32> {
    let trimmed = s.trim();
    let token = trimmed.split_whitespace().next()?;
    let normalized = token.replace(',', ".");
    normalized.parse::<f32>().ok().filter(|v| v.is_finite())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_aida64_ryzen_xml() {
        let xml = r#"
            <temp><id>TCPUPKG</id><label>CPU Package</label><value>58</value></temp>
            <temp><id>TGPU1HOT</id><label>GPU Hotspot</label><value>67</value></temp>
            <pwr><id>PCPU</id><label>CPU Package</label><value>64.5</value></pwr>
            <fan><id>FPUMP</id><label>Water Pump</label><value>2650</value></fan>
            <fan><id>FCPU</id><label>CPU</label><value>1180</value></fan>
        "#;
        let r = parse_aida64_xml(xml).expect("parse aida64");
        assert_eq!(r.source, Some("AIDA64"));
        assert_eq!(r.cpu_temp_c, Some(58.0));
        assert_eq!(r.gpu_hotspot_c, Some(67.0));
        assert_eq!(r.cpu_power_w, Some(64.5));
        assert_eq!(r.pump_rpm, Some(2650));
        assert_eq!(r.cpu_fan_rpm, Some(1180));
    }

    #[test]
    fn parse_mahm_synthetic_entries_and_skip_flt_max() {
        let header_size = 32usize;
        let entry_size = 1320usize;
        let count = 3usize;
        let mut buf = vec![0u8; header_size + entry_size * count];
        buf[0..4].copy_from_slice(&0x4D41_484Du32.to_le_bytes());
        buf[8..12].copy_from_slice(&(header_size as u32).to_le_bytes());
        buf[12..16].copy_from_slice(&(count as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&(entry_size as u32).to_le_bytes());

        let write_entry = |b: &mut [u8], idx: usize, name: &str, val: f32| {
            let off = header_size + idx * entry_size;
            b[off..off + name.len()].copy_from_slice(name.as_bytes());
            b[off + 1300..off + 1304].copy_from_slice(&val.to_le_bytes());
        };
        write_entry(&mut buf, 0, "CPU temperature", 61.5);
        write_entry(&mut buf, 1, "CPU power", 72.0);
        write_entry(&mut buf, 2, "GPU hotspot", f32::MAX);

        let r = parse_mahm_buffer(&buf).expect("parse mahm");
        assert_eq!(r.source, Some("MSI Afterburner"));
        assert_eq!(r.cpu_temp_c, Some(61.5));
        assert_eq!(r.cpu_power_w, Some(72.0));
        assert_eq!(r.gpu_hotspot_c, None);
    }

    #[test]
    fn parse_lhm_http_tree_json() {
        let json = r#"{
            "Text": "Sensor",
            "Children": [
                {
                    "Text": "Temperatures",
                    "Children": [
                        { "Text": "Core (Tctl/Tdie)", "Value": "54.3 °C" },
                        { "Text": "GPU Hot Spot", "Value": "62.0 °C" }
                    ]
                },
                {
                    "Text": "Powers",
                    "Children": [
                        { "Text": "Package", "Value": "48.2 W" }
                    ]
                },
                {
                    "Text": "Fans",
                    "Children": [
                        { "Text": "AIO Pump", "Value": "2400 RPM" },
                        { "Text": "CPU Fan", "Value": "980 RPM" }
                    ]
                }
            ]
        }"#;
        let r = parse_lhm_http_json(json).expect("parse lhm");
        assert_eq!(r.source, Some("LibreHardwareMonitor"));
        assert_eq!(r.cpu_temp_c, Some(54.3));
        assert_eq!(r.gpu_hotspot_c, Some(62.0));
        assert_eq!(r.cpu_power_w, Some(48.2));
        assert_eq!(r.pump_rpm, Some(2400));
        assert_eq!(r.cpu_fan_rpm, Some(980));
    }
}
