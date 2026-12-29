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
    pub powered_on: bool,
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
            powered_on: false,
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
                    seq.wrapping_add(1),
                    json.len(),
                    json
                )
            }
            "power" => {
                st.powered_on = body == r#"{"event":"resume"}"#;
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
            }
            "brightness" => {
                if let Some(val) = extract_u64(body, "value") {
                    st.brightness = val.min(100) as u8;
                    format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
                } else {
                    format!("1 400\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
                }
            }
            "rotate" => {
                if let Some(val) = extract_u64(body, "degree") {
                    st.degree = val as u16;
                }
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
            }
            "timeout" => {
                if let Some(val) = extract_u64(body, "value") {
                    st.timeout = val as u32;
                } else {
                    st.timeout = i32::MAX as u32;
                }
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
            }
            "mode" => {
                if let Some(val) = extract_u64(body, "value") {
                    st.mode = val as u8;
                } else {
                    st.mode = 255;
                }
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
            }
            "realtimeDisplay" => {
                st.realtime_enabled = body.contains("true");
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
            }
            "displayInSleep" => {
                st.display_in_sleep = body.contains("true");
                format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1))
            }
            _ => format!("1 200\r\nAckNumber={}\r\n\r\n", seq.wrapping_add(1)),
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

#[cfg(test)]
mod safety_tests {
    use super::*;
    use crate::{ClientConfig, DeviceClient};
    use aigo_proto::{Command, ControlRequest, Method};
    use std::time::Instant;

    fn ready() -> (MockBackend, DeviceClient) {
        let mock = MockBackend::new();
        let cfg = ClientConfig {
            heartbeat_interval: Duration::from_secs(60),
            reconnect_interval: Duration::from_millis(20),
            ..ClientConfig::default()
        };
        let client = DeviceClient::spawn_with_backend(mock.clone(), cfg).unwrap();
        client.wait_ready(Duration::from_secs(2)).unwrap();
        (mock, client)
    }

    #[test]
    fn reject_stale_ack_and_device_error() {
        let (mock, client) = ready();
        // After conn, power, heartbeat the next request has sequence 4.
        let mut st = mock.state.lock().unwrap();
        for response in [
            "1 200\r\nAckNumber=4\r\n\r\n",
            "1 400\r\nAckNumber=5\r\n\r\n",
        ] {
            st.pending_responses
                .push_back(encode_message_report(response.as_bytes()).unwrap());
        }
        drop(st);
        assert!(client
            .set_brightness(20)
            .unwrap_err()
            .to_string()
            .contains("400"));
        // The late success for sequence 4 must not satisfy sequence 5 either.
        assert_eq!(client.set_timeout(120).unwrap().ack_number, Some(6));
    }

    #[test]
    fn invalid_and_expired_requests_never_reach_transport() {
        let (mock, client) = ready();
        let before = mock.state.lock().unwrap().received_commands.len();
        for cmd in [Command::Timeout, Command::Reboot, Command::FanLcdSet] {
            let req = ControlRequest::json(Method::Post, cmd, 0, 0, b"{}");
            assert!(client.send_request(req).is_err());
        }
        let req = ControlRequest::brightness(0, 0, 7);
        assert!(client.send_request_timeout(req, Duration::ZERO).is_err());
        client.probe_conn().unwrap();
        let st = mock.state.lock().unwrap();
        assert_eq!(&st.received_commands[before..], &["conn"]);
        assert_eq!(st.brightness, 100);
    }

    #[test]
    fn rejected_realtime_does_not_send_a_frame() {
        let (mock, client) = ready();
        mock.state
            .lock()
            .unwrap()
            .pending_responses
            .push_back(encode_message_report(b"1 400\r\nAckNumber=5\r\n\r\n").unwrap());
        client.push_jpeg(vec![1, 2, 3], 0);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().last_error.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(client.status().last_error.is_some());
        client.probe_conn().unwrap();
        assert_eq!(client.status().frames_sent, 0);
        assert!(mock.state.lock().unwrap().received_frames.is_empty());
    }

    #[test]
    fn explicit_wake_while_unplugged_resumes_after_handshake() {
        let (mock, client) = ready();
        client.suspend_for_shutdown(false);
        mock.set_connected(false);
        assert!(client.set_power(true).is_err());
        mock.set_connected(true);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().reconnect_count == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(client.status().reconnect_count > 0);
        assert!(mock.state.lock().unwrap().powered_on);
        client.set_realtime_display(true).unwrap();
    }

    #[test]
    fn desired_brightness_offline_is_coalesced() {
        let (mock, client) = ready();
        mock.set_connected(false);
        assert!(client.probe_conn().is_err());
        for val in 1..=99 {
            client
                .request_setting(ControlRequest::brightness(0, 0, val))
                .unwrap();
        }
        assert!(client
            .request_setting(ControlRequest::power_resume(0, 0))
            .is_err());
        mock.set_connected(true);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && mock.state.lock().unwrap().brightness != 99 {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(mock.state.lock().unwrap().brightness, 99);
    }

    #[test]
    fn reconnect_respects_suspend_and_latest_settings() {
        let (mock, client) = ready();
        client.set_timeout(123).unwrap();
        client.set_brightness(42).unwrap();
        client.set_rotate(270).unwrap();
        client.set_display_in_sleep(true).unwrap();
        client.set_realtime_display(true).unwrap();
        client.set_power(false).unwrap();
        assert!(client.set_realtime_display(true).is_err());
        mock.set_connected(false);
        assert!(client.probe_conn().is_err());
        {
            let mut st = mock.state.lock().unwrap();
            st.timeout = 0;
            st.degree = 0;
            st.brightness = 100;
            st.display_in_sleep = false;
            st.powered_on = true;
        }
        mock.set_connected(true);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().reconnect_count == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(client.status().reconnect_count > 0);
        let st = mock.state.lock().unwrap();
        assert_eq!(st.timeout, 123);
        assert_eq!((st.brightness, st.degree), (42, 270));
        assert!(st.display_in_sleep);
        assert!(!st.powered_on);
        assert!(!st.realtime_enabled);
        drop(st);
        client.set_power(true).unwrap();
        assert!(mock.state.lock().unwrap().powered_on);
    }
}
