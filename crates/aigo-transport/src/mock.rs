//! In-memory Mock USB HID backend for testing handshake, control priority,
//! drop-oldest streaming, and disconnect/reconnect recovery without hardware.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use aigo_proto::{
    decode_message_frame, encode_message_report, is_forbidden_bootloader, DataFrameTlvReassembler,
    AIGO_VID, HID_PAYLOAD_LEN, HID_WINDOWS_REPORT_LEN, R360_PID, TLV_TAG,
};

use crate::error::TransportError;
use crate::traits::{DeviceBackend, DeviceSession, HidDeviceInfo};

/// Shared observable state of a simulated Byyeetek / AIGO LCD device.
#[derive(Debug)]
pub struct MockState {
    pub connected: bool,
    pub brightness: u8,
    pub degree: u16,
    pub timeout: u32,
    pub mode: u8,
    pub realtime_enabled: bool,
    pub display_in_sleep: bool,
    pub received_commands: Vec<String>,
    pub received_frames: Vec<Vec<u8>>,
    pub write_delay: Duration,
    pending_responses: VecDeque<[u8; HID_PAYLOAD_LEN]>,
    reassembler: DataFrameTlvReassembler,
}

impl Default for MockState {
    fn default() -> Self {
        Self {
            connected: true,
            brightness: 100,
            degree: 270,
            timeout: 60,
            mode: 0,
            realtime_enabled: false,
            display_in_sleep: false,
            received_commands: Vec::new(),
            received_frames: Vec::new(),
            write_delay: Duration::ZERO,
            pending_responses: VecDeque::new(),
            reassembler: DataFrameTlvReassembler::new(),
        }
    }
}

/// Simulated device backend sharing [`MockState`] with tests.
#[derive(Clone, Default)]
pub struct MockBackend {
    pub state: Arc<Mutex<MockState>>,
}

impl MockBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_connected(&self, connected: bool) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.connected = connected;
        if !connected {
            st.pending_responses.clear();
            st.reassembler.reset();
        }
    }

    pub fn device_info() -> HidDeviceInfo {
        HidDeviceInfo {
            path: "\\\\?\\mock#vid_1d6b&pid_011d".to_string(),
            vid: AIGO_VID,
            pid: R360_PID,
            manufacturer: Some("Aigo Inc.".to_string()),
            product: Some("Mock R360".to_string()),
            serial: Some("MOCK0001".to_string()),
            input_report_len: HID_WINDOWS_REPORT_LEN as u16,
            output_report_len: HID_WINDOWS_REPORT_LEN as u16,
            usage_page: 0x000C,
            usage: 0x0001,
        }
    }
}

impl DeviceBackend for MockBackend {
    fn enumerate(&self) -> Result<Vec<HidDeviceInfo>, TransportError> {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if st.connected {
            Ok(vec![Self::device_info()])
        } else {
            Ok(Vec::new())
        }
    }

    fn open(&self, vid: u16, pid: u16) -> Result<Box<dyn DeviceSession>, TransportError> {
        if is_forbidden_bootloader(vid, pid) {
            return Err(TransportError::SafetyBlocked(
                "bootloader blocked".to_string(),
            ));
        }
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.connected {
            return Err(TransportError::DeviceNotFound { vid, pid });
        }
        Ok(Box::new(MockSession {
            state: Arc::clone(&self.state),
            info: Self::device_info(),
        }))
    }
}

struct MockSession {
    state: Arc<Mutex<MockState>>,
    info: HidDeviceInfo,
}

impl DeviceSession for MockSession {
    fn info(&self) -> &HidDeviceInfo {
        &self.info
    }

    fn write_payload(
        &mut self,
        payload: &[u8; HID_PAYLOAD_LEN],
        _timeout: Duration,
    ) -> Result<(), TransportError> {
        let delay = {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.connected {
                return Err(TransportError::Disconnected("mock unplugged".to_string()));
            }
            st.write_delay
        };
        if !delay.is_zero() {
            thread::sleep(delay);
        }

        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.connected {
            return Err(TransportError::Disconnected("mock unplugged".to_string()));
        }

        if payload[0] == TLV_TAG {
            if let Ok(Some(jpeg)) = st.reassembler.push_raw(payload) {
                st.received_frames.push(jpeg);
            }
            return Ok(());
        }

        let raw = decode_message_frame(payload)?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let mut lines = head.lines();
        let req_line = lines.next().unwrap_or_default().to_string();
        let cmd = req_line.split_whitespace().nth(1).unwrap_or_default();
        let mut seq = 0u32;
        for line in lines {
            if let Some(val) = line.strip_prefix("SeqNumber=") {
                seq = val.trim().parse().unwrap_or(0);
            }
        }
        st.received_commands.push(cmd.to_string());

        let resp_bytes = match cmd {
            "conn" => {
                let json = format!(
                    r#"{{"attribute":["Status","Fan","Pump"],"OS":"Linux","productId":"1","version":{{"app":"V1.0.1","firmware":"V1.2.7","hardware":"V2.0"}},"space":77224,"brightness":{},"degree":{},"sn":"MOCK0001","osdState":0,"mode":{},"logo":3,"timeout":{}}}"#,
                    st.brightness, st.degree, st.mode, st.timeout
                );
                format!(
                    "1 200\r\nAckNumber={}\r\nContentType=json\r\nContentLength={}\r\n\r\n{}",
                    seq + 1,
                    json.len(),
                    json
                )
            }
            "brightness" => {
                if let Some(val) = extract_u64(body, "value") {
                    st.brightness = val.min(100) as u8;
                    format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1)
                } else {
                    format!("1 400\r\nAckNumber={}\r\n\r\n", seq + 1)
                }
            }
            "rotate" => {
                if let Some(val) = extract_u64(body, "degree") {
                    st.degree = val as u16;
                }
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1)
            }
            "timeout" => {
                if let Some(val) = extract_u64(body, "value") {
                    st.timeout = val as u32;
                } else {
                    st.timeout = i32::MAX as u32;
                }
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1)
            }
            "mode" => {
                if let Some(val) = extract_u64(body, "value") {
                    st.mode = val as u8;
                } else {
                    st.mode = 255;
                }
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1)
            }
            "realtimeDisplay" => {
                st.realtime_enabled = body.contains("true");
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1)
            }
            "displayInSleep" => {
                st.display_in_sleep = body.contains("true");
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1)
            }
            _ => format!("1 200\r\nAckNumber={}\r\n\r\n", seq + 1),
        };

        let encoded = encode_message_report(resp_bytes.as_bytes())?;
        st.pending_responses.push_back(encoded);
        Ok(())
    }

    fn read_payload(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<[u8; HID_PAYLOAD_LEN]>, TransportError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.connected {
            return Err(TransportError::Disconnected("mock unplugged".to_string()));
        }
        if let Some(resp) = st.pending_responses.pop_front() {
            return Ok(Some(resp));
        }
        drop(st);
        thread::sleep(timeout.min(Duration::from_millis(20)));
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !st.connected {
            return Err(TransportError::Disconnected("mock unplugged".to_string()));
        }
        Ok(st.pending_responses.pop_front())
    }
}

fn extract_u64(json: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = json[start..].trim_start();
    let digits_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..digits_end].parse::<u64>().ok()
}
