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
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
    MEMORY_BASIC_INFORMATION, MEMORY_MAPPED_VIEW_ADDRESS, MEM_COMMIT, PAGE_READONLY,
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
    pub ssd_temp_c: Option<f32>,
    pub game_fps: Option<u32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_usage_pct: Option<f32>,
    pub source: Option<&'static str>,
    pub stale: Vec<&'static str>,
    pub choices: Vec<(&'static str, String)>,
    pub selected: Vec<(&'static str, String)>,
    pub sources: Vec<(&'static str, &'static str)>,
}

/// Attempts to read HWiNFO64, AIDA64, MSI Afterburner, or LibreHardwareMonitor in read-only mode.
pub type SourcePreferences = std::collections::BTreeMap<String, String>;

pub fn read_external_sensors() -> ExternalSensorReadings {
    read_preferred(&SourcePreferences::default())
}

pub(crate) fn read_preferred(preferences: &SourcePreferences) -> ExternalSensorReadings {
    let mut out = ExternalSensorReadings::default();
    if let Some(hw) = try_read_hwinfo(preferences) {
        out.merge(hw, preferences);
    }
    for read in [
        try_read_aida64,
        try_read_afterburner,
        try_read_lhm_json,
        try_read_lhm_http_throttled,
    ] {
        if let Some(next) = read() {
            out.merge(next, preferences);
        }
        if out.sources.len() == 9 && preferences.is_empty() {
            break;
        }
    }
    out
}

impl ExternalSensorReadings {
    fn merge(&mut self, other: Self, preferences: &SourcePreferences) {
        self.stale.extend(other.stale);
        self.choices.extend(other.choices);
        let Some(source) = other.source else { return };
        macro_rules! fill {
            ($($field:ident),*)=>{$({
                let key=stringify!($field);
                let binding=other.selected.iter().find(|(k,_)|*k==key);
                let preferred=preferences.get(key).is_some_and(|value|value==source || binding.is_some_and(|(_,id)|id==value));
                if other.$field.is_some() && (self.$field.is_none() || preferred && !self.sources.contains(&(key,source))){
                    self.$field=other.$field;
                    self.source.get_or_insert(source);
                    self.sources.retain(|(name,_)|*name!=key);
                    self.sources.push((key,source));
                    self.selected.retain(|(name,_)|*name!=key);
                    if let Some(id)=binding{self.selected.push(id.clone());}
                }
            })*}
        }
        fill!(
            cpu_temp_c,
            cpu_power_w,
            cpu_fan_rpm,
            pump_rpm,
            gpu_hotspot_c,
            ssd_temp_c,
            game_fps,
            gpu_temp_c,
            gpu_usage_pct
        );
    }
}

#[test]
fn merge_sensors_by_field() {
    let mut out = ExternalSensorReadings::default();
    out.merge(
        ExternalSensorReadings {
            source: Some("HWiNFO"),
            cpu_temp_c: Some(51.),
            ..Default::default()
        },
        &Default::default(),
    );
    out.merge(
        ExternalSensorReadings {
            source: Some("AIDA64"),
            cpu_temp_c: Some(99.),
            pump_rpm: Some(1750),
            ..Default::default()
        },
        &Default::default(),
    );
    out.merge(
        ExternalSensorReadings {
            source: Some("MSI"),
            gpu_hotspot_c: Some(72.),
            ..Default::default()
        },
        &Default::default(),
    );
    assert_eq!(
        (out.cpu_temp_c, out.pump_rpm, out.gpu_hotspot_c),
        (Some(51.), Some(1750), Some(72.))
    );
    assert_eq!(out.sources.len(), 3);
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

struct ReadView(MEMORY_MAPPED_VIEW_ADDRESS);

impl Drop for ReadView {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0);
        }
    }
}

// Never build a Rust slice borrowing memory that another process can mutate.
// Bound the copy by this mapping's committed region, not the producer's header.
fn snapshot(names: &[&str], limit: usize, header: usize) -> Option<Vec<u8>> {
    let handle = open_readonly_mapping(names)?;
    let raw = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    unsafe {
        CloseHandle(handle);
    }
    if raw.Value.is_null() {
        return None;
    }
    let view = ReadView(raw);
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info);
    if unsafe { VirtualQuery(view.0.Value, &mut info, size) } != size
        || info.BaseAddress != view.0.Value
        || info.State != MEM_COMMIT
        || info.Protect != PAGE_READONLY
    {
        return None;
    }
    let len = info.RegionSize.min(limit);
    if len < header {
        return None;
    }
    let mut buf = vec![0u8; len];
    let base = view.0.Value.cast::<u8>();
    // SAFETY: ReadView keeps the verified read-only region mapped until the
    // copy and header recheck finish. All subsequent offsets use owned bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(base, buf.as_mut_ptr(), len);
        for (i, &byte) in buf[..header].iter().enumerate() {
            if base.add(i).read_volatile() != byte {
                return None;
            }
        }
    }
    Some(buf)
}

fn read_u32_le(buf: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        buf.get(offset..)?.get(..4)?.try_into().ok()?,
    ))
}

/// Only producers with a documented poll timestamp participate. A constant
/// temperature alone never implies that a shared memory source has stalled.
fn fresh(stamp: u64, now: u64) -> bool {
    stamp != 0 && stamp <= now.saturating_add(5) && now.saturating_sub(stamp) <= 30
}
fn utc() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub const SENSOR_FIELDS: &[(&str, &str, &[&str])] = &[
    (
        "cpu_temp_c",
        "cpu_temp",
        &[
            "HWiNFO64",
            "AIDA64",
            "MSI Afterburner",
            "LibreHardwareMonitor",
        ],
    ),
    (
        "cpu_power_w",
        "cpu_power",
        &[
            "HWiNFO64",
            "AIDA64",
            "MSI Afterburner",
            "LibreHardwareMonitor",
        ],
    ),
    (
        "cpu_fan_rpm",
        "cpu_fan",
        &["HWiNFO64", "AIDA64", "LibreHardwareMonitor"],
    ),
    (
        "pump_rpm",
        "pump_rpm",
        &["HWiNFO64", "AIDA64", "LibreHardwareMonitor"],
    ),
    (
        "gpu_temp_c",
        "gpu_temp",
        &["HWiNFO64", "MSI Afterburner", "LibreHardwareMonitor"],
    ),
    (
        "gpu_usage_pct",
        "gpu_usage",
        &["MSI Afterburner", "LibreHardwareMonitor"],
    ),
    (
        "gpu_hotspot_c",
        "gpu_hotspot",
        &[
            "HWiNFO64",
            "AIDA64",
            "MSI Afterburner",
            "LibreHardwareMonitor",
        ],
    ),
    (
        "ssd_temp_c",
        "ssd_temp",
        &["HWiNFO64", "LibreHardwareMonitor"],
    ),
    ("game_fps", "fps", &["MSI Afterburner"]),
];

pub fn valid_source(value: &str) -> bool {
    if matches!(
        value,
        "HWiNFO64" | "AIDA64" | "MSI Afterburner" | "LibreHardwareMonitor"
    ) {
        return true;
    }
    value.strip_prefix("HWiNFO64#").is_some_and(|id| {
        id.len() == 24
            && id
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
    })
}

// Bind by the producer's sensor ID + instance + reading ID. Array positions
// can change after devices are removed or the producer restarts.
fn hw_binding(buf: &[u8], row: &[u8]) -> Option<String> {
    let base = read_u32_le(buf, 20)? as usize;
    let stride = read_u32_le(buf, 24)? as usize;
    let index = read_u32_le(row, 4)? as usize;
    if base < 44 || stride < 8 || index >= read_u32_le(buf, 28)? as usize {
        return None;
    }
    let sensor = buf
        .get(base.checked_add(index.checked_mul(stride)?)?..)?
        .get(..8)?;
    Some(format!(
        "HWiNFO64#{:08X}{:08X}{:08X}",
        read_u32_le(sensor, 0)?,
        read_u32_le(sensor, 4)?,
        read_u32_le(row, 8)?
    ))
}

fn try_read_hwinfo(preferences: &SourcePreferences) -> Option<ExternalSensorReadings> {
    let buf = snapshot(
        &["Global\\HWiNFO_SENS_SM2", "Local\\HWiNFO_SENS_SM2"],
        8 * 1024 * 1024,
        44,
    )?;
    if read_u32_le(&buf, 0)? != 0x5369_5748 {
        return None;
    }
    let timestamp = u64::from_le_bytes(buf.get(12..20)?.try_into().ok()?);
    if !fresh(timestamp, utc()) {
        return Some(ExternalSensorReadings {
            stale: vec!["HWiNFO64"],
            ..Default::default()
        });
    }
    parse_hwinfo_selected(&buf, preferences)
}

#[cfg(test)]
fn parse_hwinfo(buf: &[u8]) -> Option<ExternalSensorReadings> {
    parse_hwinfo_selected(buf, &Default::default())
}

fn parse_hwinfo_selected(
    buf: &[u8],
    preferences: &SourcePreferences,
) -> Option<ExternalSensorReadings> {
    if read_u32_le(buf, 0)? != 0x5369_5748 {
        return None;
    }
    let offset = read_u32_le(buf, 32)? as usize;
    let stride = read_u32_le(buf, 36)? as usize;
    let count = read_u32_le(buf, 40)? as usize;
    if offset < 44 || stride < 292 || !(1..=4096).contains(&count) {
        return None;
    }
    let end = offset.checked_add(stride.checked_mul(count)?)?;
    let mut out = ExternalSensorReadings {
        source: Some("HWiNFO64"),
        ..Default::default()
    };
    for row in buf.get(offset..end)?.chunks_exact(stride) {
        let sensor_type = read_u32_le(row, 0)?;
        let orig = read_ascii_z(&row[12..140]).to_ascii_lowercase();
        let user = read_ascii_z(&row[140..268]).to_ascii_lowercase();
        let value = f64::from_le_bytes(row[284..292].try_into().ok()?) as f32;
        if !value.is_finite() {
            continue;
        }

        macro_rules! choose {
            ($field:ident,$value:expr) => {{
                let key = stringify!($field);
                let id = hw_binding(buf, row);
                if let Some(ref name) = id {
                    if out.choices.len() < 64 {
                        out.choices.push((key, name.clone()));
                    }
                }
                if out.$field.is_none()
                    || id
                        .as_ref()
                        .is_some_and(|name| preferences.get(key) == Some(name))
                {
                    out.$field = Some($value);
                    if let Some(name) = id {
                        out.selected.retain(|(k, _)| *k != key);
                        out.selected.push((key, name));
                    }
                }
            }};
        }
        let either = |f: fn(&str) -> bool| f(&orig) || f(&user);
        if sensor_type == 1 && value > 0. && value < 130. {
            if either(|s| {
                s.contains("drive temperature") || s.contains("ssd temp") || s.contains("nvme temp")
            }) {
                choose!(ssd_temp_c, value);
            } else if either(matches_cpu_temp_label) {
                choose!(cpu_temp_c, value);
            } else if either(matches_gpu_hotspot_label) {
                choose!(gpu_hotspot_c, value);
            } else if either(|s| s == "gpu temperature" || s == "gpu core temperature") {
                choose!(gpu_temp_c, value);
            }
        } else if sensor_type == 5
            && (0.0..1000.).contains(&value)
            && either(matches_cpu_power_label)
        {
            choose!(cpu_power_w, value);
        } else if sensor_type == 3 && (0.0..15000.).contains(&value) {
            if either(matches_pump_label) {
                choose!(pump_rpm, value.round() as u32);
            } else if either(|s| s.contains("cpu")) {
                choose!(cpu_fan_rpm, value.round() as u32);
            }
        }
    }
    Some(out)
}

fn try_read_aida64() -> Option<ExternalSensorReadings> {
    let buf = snapshot(
        &["AIDA64_SensorValues", "Global\\AIDA64_SensorValues"],
        65_536,
        0,
    )?;
    let end = buf.iter().position(|&b| b == 0)?;
    parse_aida64_xml(&String::from_utf8_lossy(&buf[..end]))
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

            let id = extract_xml_tag(body, "id")
                .unwrap_or("")
                .to_ascii_uppercase();
            let label = extract_xml_tag(body, "label")
                .unwrap_or("")
                .to_ascii_lowercase();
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
                        && (matches!(
                            id.as_str(),
                            "TCPUPKG" | "TCPUDIODE" | "TCPU" | "TCPU1" | "TCCD1"
                        ) || label.contains("tctl")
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
                "pwr" if (0.0..1000.0).contains(&value) => {
                    if out.cpu_power_w.is_none()
                        && (matches!(id.as_str(), "PCPU" | "PCPUPKG")
                            || matches_cpu_power_label(&label))
                    {
                        out.cpu_power_w = Some(value);
                    }
                }
                "fan" if (0.0..15000.0).contains(&value) => {
                    if out.pump_rpm.is_none()
                        && (matches!(id.as_str(), "FPUMP" | "FWATER" | "FAIO")
                            || matches_pump_label(&label))
                    {
                        out.pump_rpm = Some(value.round() as u32);
                    } else if out.cpu_fan_rpm.is_none() && (id == "FCPU" || label.contains("cpu")) {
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
    let buf = snapshot(
        &["MAHMSharedMemory", "Global\\MAHMSharedMemory"],
        1024 + 512 * 4096,
        24,
    )?;
    if read_u32_le(&buf, 0)? != 0x4D41_484D {
        return None;
    }
    if read_u32_le(&buf, 8)? >= 24 && !fresh(read_u32_le(&buf, 20)?.into(), utc()) {
        return Some(ExternalSensorReadings {
            stale: vec!["MSI Afterburner"],
            ..Default::default()
        });
    }
    parse_mahm_buffer(&buf)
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

    if !(20..=1024).contains(&header_size)
        || !(1304..=4096).contains(&entry_size)
        || !(1..=512).contains(&entry_count)
    {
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

        if matches!(name.as_str(), "framerate" | "frame rate") && (0.0..=2000.).contains(&val) {
            out.game_fps = Some(val.round() as u32);
        } else if name == "gpu temperature" && (0.0..130.).contains(&val) {
            out.gpu_temp_c.get_or_insert(val);
        } else if name == "gpu usage" && (0.0..=100.).contains(&val) {
            out.gpu_usage_pct.get_or_insert(val);
        } else if name == "cpu temperature" && val > 0.0 && val < 130.0 {
            out.cpu_temp_c = Some(val);
        } else if name == "cpu power" && (0.0..1000.0).contains(&val) {
            out.cpu_power_w = Some(val);
        } else if matches_gpu_hotspot_label(&name) && val > 0.0 && val < 130.0 {
            out.gpu_hotspot_c = Some(val);
        }
    }

    Some(out)
}

fn try_read_lhm_json() -> Option<ExternalSensorReadings> {
    let buf = snapshot(
        &["Global\\LHM_SharedMemory", "Local\\LHM_SharedMemory"],
        65_540,
        4,
    )?;
    parse_lhm_mapping(&buf)
}

fn parse_lhm_mapping(buf: &[u8]) -> Option<ExternalSensorReadings> {
    let len = read_u32_le(buf, 0)? as usize;
    if !(3..65_536).contains(&len) {
        return None;
    }
    let val = serde_json::from_slice::<serde_json::Value>(buf.get(4..4 + len)?).ok()?;
    let obj = val.as_object()?;
    let number = |key: &str| {
        let value = obj.get(key)?.as_f64()? as f32;
        value.is_finite().then_some(value)
    };
    let rpm = |key: &str| {
        u32::try_from(obj.get(key)?.as_u64()?)
            .ok()
            .filter(|v| *v < 15000)
    };
    Some(ExternalSensorReadings {
        source: Some("LibreHardwareMonitor"),
        gpu_temp_c: number("gpu_temp").filter(|v| (0.0..130.0).contains(v)),
        gpu_usage_pct: number("gpu_usage").filter(|v| (0.0..=100.0).contains(v)),
        cpu_temp_c: number("cpu_temp").filter(|v| (0.0..130.0).contains(v)),
        cpu_power_w: number("cpu_power").filter(|v| (0.0..1000.).contains(v)),
        cpu_fan_rpm: rpm("cpu_fan_rpm"),
        pump_rpm: rpm("pump_rpm"),
        gpu_hotspot_c: number("gpu_hotspot").filter(|v| (0.0..130.).contains(v)),
        ssd_temp_c: number("ssd_temp").filter(|v| (0.0..130.).contains(v)),
        ..Default::default()
    })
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
    let start = Instant::now();
    let mut chunk = [0u8; 8192];
    loop {
        if start.elapsed() > LHM_HTTP_IO_TIMEOUT {
            return None;
        }
        let count = stream.read(&mut chunk).ok()?;
        if count == 0 {
            break;
        }
        if resp.len() + count > 2 * 1024 * 1024 {
            return None;
        }
        resp.extend_from_slice(&chunk[..count]);
    }
    if !resp.starts_with(b"HTTP/1.0 200 ") && !resp.starts_with(b"HTTP/1.1 200 ") {
        return None;
    }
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
        || out.ssd_temp_c.is_some()
        || out.gpu_temp_c.is_some()
        || out.gpu_usage_pct.is_some()
        || out.ssd_temp_c.is_some()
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
        "temperatures" | "powers" | "fans" | "load" => lower.as_str(),
        _ => section,
    };

    if let Some(val_str) = node.get("Value").and_then(|v| v.as_str()) {
        if let Some(val) = parse_leading_f32(val_str) {
            match cur_section {
                "load"
                    if (0.0..=100.0).contains(&val)
                        && matches!(lower.as_str(), "gpu core" | "gpu load") =>
                {
                    out.gpu_usage_pct.get_or_insert(val);
                }
                "temperatures" if val > 0.0 && val < 130.0 => {
                    if lower.contains("ssd temp")
                        || lower.contains("nvme temp")
                        || lower == "drive temperature"
                    {
                        out.ssd_temp_c.get_or_insert(val);
                    } else if lower == "gpu core" || lower == "gpu temperature" {
                        out.gpu_temp_c.get_or_insert(val);
                    } else if out.cpu_temp_c.is_none() && matches_cpu_temp_label(&lower) {
                        out.cpu_temp_c = Some(val);
                    } else if out.gpu_hotspot_c.is_none() && matches_gpu_hotspot_label(&lower) {
                        out.gpu_hotspot_c = Some(val);
                    }
                }
                "powers" if (0.0..1000.0).contains(&val) => {
                    if out.cpu_power_w.is_none()
                        && (lower == "package" || matches_cpu_power_label(&lower))
                    {
                        out.cpu_power_w = Some(val);
                    }
                }
                "fans" if (0.0..15000.0).contains(&val) => {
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

fn read_ascii_z(slice: &[u8]) -> String {
    let len = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..len]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_mapped_sensor_records() {
        let mut hw = vec![0u8; 44 + 292];
        for (i, n) in [(0, 0x5369_5748u32), (32, 44), (36, 292), (40, 1), (44, 1)] {
            hw[i..i + 4].copy_from_slice(&n.to_le_bytes());
        }
        hw[56..59].copy_from_slice(b"CPU");
        hw[328..].copy_from_slice(&60.0f64.to_le_bytes());
        assert_eq!(parse_hwinfo(&hw).unwrap().cpu_temp_c, Some(60.0));
        for n in 0..hw.len() {
            assert!(parse_hwinfo(&hw[..n]).is_none());
        }
        for offset in [32, 36, 40] {
            let mut bad = hw.clone();
            bad[offset..offset + 4].fill(0xff);
            assert!(parse_hwinfo(&bad).is_none());
        }
        assert_eq!(read_ascii_z(b"abc"), "abc");
        assert!(parse_lhm_mapping(&[0xff; 4]).is_none());
        assert!(parse_lhm_mapping(&[8, 0, 0, 0, b'{']).is_none());
        let json = br#"{"pump_rpm":1800}"#;
        let mut data = (json.len() as u32).to_le_bytes().to_vec();
        data.extend(json);
        assert_eq!(parse_lhm_mapping(&data).unwrap().pump_rpm, Some(1800));
    }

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

#[test]
fn explicit_source_overrides_only_requested_fields() {
    let prefs = SourcePreferences::from([("cpu_temp_c".into(), "AIDA64".into())]);
    for present in [true, false, true] {
        let mut values = ExternalSensorReadings::default();
        values.merge(
            ExternalSensorReadings {
                source: Some("HWiNFO64"),
                cpu_temp_c: Some(41.),
                pump_rpm: Some(1800),
                ..Default::default()
            },
            &prefs,
        );
        if present {
            values.merge(
                ExternalSensorReadings {
                    source: Some("AIDA64"),
                    cpu_temp_c: Some(48.),
                    pump_rpm: Some(900),
                    ..Default::default()
                },
                &prefs,
            );
        }
        assert_eq!(values.cpu_temp_c, Some(if present { 48. } else { 41. }));
        assert_eq!(values.pump_rpm, Some(1800));
        assert_eq!(values.sources.len(), 2);
    }
}

#[test]
fn poll_expiry_and_recovery() {
    assert!(fresh(70, 100));
    assert!(!fresh(69, 100));
    assert!(!fresh(106, 100));
    assert!(!fresh(0, 100));
    assert!(fresh(101, 101));
    let mut out = ExternalSensorReadings::default();
    out.merge(
        ExternalSensorReadings {
            stale: vec!["HWiNFO64"],
            ..Default::default()
        },
        &Default::default(),
    );
    out.merge(
        parse_aida64_xml("<temp><label>CPU</label><value>52</value></temp>").unwrap(),
        &Default::default(),
    );
    assert_eq!(out.cpu_temp_c, Some(52.));
    assert_eq!(out.stale, ["HWiNFO64"]);
}

#[test]
fn hwinfo_identical_labels_survive_row_reordering() {
    let mut buf = vec![0u8; 60 + 292 * 2];
    for (i, n) in [
        (0, 0x5369_5748u32),
        (20, 44),
        (24, 8),
        (28, 2),
        (32, 60),
        (36, 292),
        (40, 2),
        (44, 71),
        (52, 72),
    ] {
        buf[i..i + 4].copy_from_slice(&n.to_le_bytes());
    }
    for i in 0..2 {
        let row = &mut buf[60 + 292 * i..];
        row[0] = 1;
        row[4] = i as u8;
        row[8] = 5;
        row[12..29].copy_from_slice(b"Drive Temperature");
        row[284..292].copy_from_slice(&(45. + i as f64).to_le_bytes());
    }
    let air = parse_hwinfo(&buf).unwrap();
    assert_eq!(air.ssd_temp_c, Some(45.));
    let id = air.choices[1].1.clone();
    assert!(valid_source(&id));
    let prefs = SourcePreferences::from([("ssd_temp_c".into(), id)]);
    for _ in 0..2 {
        let chosen = parse_hwinfo_selected(&buf, &prefs).unwrap();
        assert_eq!(chosen.ssd_temp_c, Some(46.));
        buf[60..].rotate_left(292);
    }
}
