//! Transport layer for Byyeetek / AIGO USB LCD devices.

pub mod error;
pub mod frame_slot;
pub mod mock;
pub mod traits;
#[cfg(windows)]
pub mod win_hid;
pub mod worker;

pub use error::TransportError;
pub use frame_slot::{FramePayload, LatestFrameSlot};
pub use mock::{MockBackend, MockState};
pub use traits::{DeviceBackend, DeviceSession, HidDeviceInfo};
#[cfg(windows)]
pub use win_hid::{enumerate_aigo_devices, running_aigo_pids, WinHidBackend, WinHidSession};
pub use worker::{ClientConfig, ConnectionState, DeviceClient, DeviceStatusSnapshot};

#[cfg(test)]
mod tests {
    use super::*;
    use aigo_proto::{BOOTLOADER_PID, BOOTLOADER_VID, TLV_MEDIA_REALTIME_JPEG};
    use std::thread;
    use std::time::{Duration, Instant};

    fn test_config() -> ClientConfig {
        ClientConfig {
            heartbeat_interval: Duration::from_millis(250),
            reconnect_interval: Duration::from_millis(50),
            control_timeout: Duration::from_millis(500),
            write_timeout: Duration::from_millis(500),
            auto_enable_realtime: true,
            ..ClientConfig::default()
        }
    }

    #[test]
    fn completed_frame_storage_returns_empty_after_last_packet() {
        let mock = MockBackend::new();
        let client = DeviceClient::spawn_with_backend(mock, test_config()).unwrap();
        client.wait_ready(Duration::from_secs(2)).unwrap();
        let frame = vec![0x42; 31_234];
        let ptr = frame.as_ptr();
        assert_eq!(client.push_jpeg_recycling(frame, 1).capacity(), 0);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().frames_sent == 0 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
        let spare = client.push_jpeg_recycling(vec![1; 1800], 2);
        assert!(spare.is_empty());
        assert_eq!(ptr, spare.as_ptr());
    }

    #[test]
    fn test_handshake_and_conn_info() {
        let mock = MockBackend::new();
        let client = DeviceClient::spawn_with_backend(mock.clone(), test_config()).unwrap();
        let info = client.wait_ready(Duration::from_secs(2)).unwrap();
        assert_eq!(info.sn.as_deref(), Some("MOCK0001"));
        assert_eq!(info.os.as_deref(), Some("Linux"));
        assert_eq!(client.status().state, ConnectionState::Ready);

        let st = mock.state.lock().unwrap();
        assert!(st.received_commands.starts_with(&[
            "conn".to_string(),
            "power".to_string(),
            "all".to_string()
        ]));
    }

    #[test]
    fn test_control_commands_update_mock_state() {
        let mock = MockBackend::new();
        let client = DeviceClient::spawn_with_backend(mock.clone(), test_config()).unwrap();
        client.wait_ready(Duration::from_secs(2)).unwrap();

        assert_eq!(client.set_brightness(75).unwrap().status_code, 200);
        assert_eq!(client.set_rotate(90).unwrap().status_code, 200);
        assert_eq!(client.set_timeout(120).unwrap().status_code, 200);
        assert_eq!(client.set_display_in_sleep(true).unwrap().status_code, 200);
        assert_eq!(client.set_mode(1).unwrap().status_code, 200);

        let conn = client.probe_conn().unwrap();
        assert_eq!(conn.brightness, Some(serde_json::json!(75)));
        assert_eq!(conn.degree, Some(serde_json::json!(90)));
        assert_eq!(conn.timeout, Some(serde_json::json!(120)));
        assert_eq!(conn.mode, Some(serde_json::json!(1)));

        let st = mock.state.lock().unwrap();
        assert!(st.display_in_sleep);
    }

    #[test]
    fn test_latest_frame_slot_drops_stale_frames() {
        let slot = LatestFrameSlot::new();
        for i in 0..50u8 {
            slot.push(FramePayload {
                jpeg: vec![i],
                seq_sec: i,
                media_type: TLV_MEDIA_REALTIME_JPEG,
            });
        }
        assert_eq!(slot.stats(), (50, 49));
        let newest = slot.take().expect("newest frame");
        assert_eq!(newest.jpeg, vec![49]);
        assert!(slot.take().is_none());
    }

    #[test]
    fn test_control_preempts_frame_streaming() {
        let mock = MockBackend::new();
        {
            mock.state.lock().unwrap().write_delay = Duration::from_millis(1);
        }
        let client = DeviceClient::spawn_with_backend(mock.clone(), test_config()).unwrap();
        client.wait_ready(Duration::from_secs(2)).unwrap();

        for i in 0..10u8 {
            client.push_jpeg(vec![0xFF, 0xD8, i, 0xFF, 0xD9], i);
        }
        let t0 = Instant::now();
        let resp = client.set_brightness(42).unwrap();
        assert_eq!(resp.status_code, 200);
        assert!(t0.elapsed() < Duration::from_millis(500));
        assert_eq!(mock.state.lock().unwrap().brightness, 42);
    }

    #[test]
    fn test_disconnect_and_auto_reconnect_restores_streaming() {
        let mock = MockBackend::new();
        let client = DeviceClient::spawn_with_backend(mock.clone(), test_config()).unwrap();
        client.wait_ready(Duration::from_secs(2)).unwrap();

        // Start streaming
        client.push_jpeg(vec![0xFF, 0xD8, 1, 0xFF, 0xD9], 1);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().frames_sent < 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(client.status().realtime_enabled);

        // Simulate USB unplug
        mock.set_connected(false);
        client.push_jpeg(vec![0xFF, 0xD8, 2, 0xFF, 0xD9], 2);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().state != ConnectionState::Disconnected && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(client.status().state, ConnectionState::Disconnected);

        // Simulate USB replug
        mock.set_connected(true);
        let deadline = Instant::now() + Duration::from_millis(1500);
        while client.status().reconnect_count < 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(15));
        }
        let snap = client.status();
        assert!(snap.reconnect_count >= 1);
        assert!(snap.realtime_enabled);
        assert_eq!(snap.state, ConnectionState::Streaming);

        // Verify post-reconnect frames arrive
        let before = mock.state.lock().unwrap().received_frames.len();
        client.push_jpeg(vec![0xFF, 0xD8, 3, 0xFF, 0xD9], 3);
        let deadline = Instant::now() + Duration::from_secs(1);
        while mock.state.lock().unwrap().received_frames.len() <= before
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(mock.state.lock().unwrap().received_frames.len() > before);
    }

    #[test]
    fn test_safety_blocks_bootloader_vid_pid() {
        let mock = MockBackend::new();
        let cfg = ClientConfig {
            vid: BOOTLOADER_VID,
            pid: BOOTLOADER_PID,
            ..test_config()
        };
        let res = DeviceClient::spawn_with_backend(mock, cfg);
        assert!(matches!(res, Err(TransportError::SafetyBlocked(_))));
    }

    #[test]
    fn test_suspend_for_shutdown_stops_streaming_and_powers_off() {
        let mock = MockBackend::new();
        let cfg = ClientConfig {
            initial_display_in_sleep: Some(false),
            initial_timeout_secs: Some(60),
            ..test_config()
        };
        let client = DeviceClient::spawn_with_backend(mock.clone(), cfg).unwrap();
        client.wait_ready(Duration::from_secs(2)).unwrap();

        {
            let st = mock.state.lock().unwrap();
            assert!(!st.display_in_sleep);
            assert_eq!(st.timeout, 60);
        }

        // Start streaming
        client.push_jpeg(vec![0xFF, 0xD8, 1, 0xFF, 0xD9], 1);
        let deadline = Instant::now() + Duration::from_secs(2);
        while client.status().frames_sent < 1 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(client.status().realtime_enabled);

        // Trigger synchronous shutdown suspend sequence
        client.suspend_for_shutdown(false);
        assert!(!client.status().realtime_enabled);

        let frames_before = mock.state.lock().unwrap().received_frames.len();
        client.push_jpeg(vec![0xFF, 0xD8, 2, 0xFF, 0xD9], 2);
        thread::sleep(Duration::from_millis(80));
        let (cmds, frames_after) = {
            let st = mock.state.lock().unwrap();
            (st.received_commands.clone(), st.received_frames.len())
        };
        assert!(cmds.iter().any(|c| c == "realtimeDisplay"));
        assert!(cmds.iter().any(|c| c == "displayInSleep"));
        assert!(cmds.iter().any(|c| c == "power"));
        assert_eq!(
            frames_after, frames_before,
            "late frames must be dropped while paused"
        );

        // Resume restores streaming cleanly
        assert_eq!(client.set_power(true).unwrap().status_code, 200);
        client.push_jpeg(vec![0xFF, 0xD8, 3, 0xFF, 0xD9], 3);
        let deadline = Instant::now() + Duration::from_secs(2);
        while mock.state.lock().unwrap().received_frames.len() <= frames_before
            && Instant::now() < deadline
        {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(mock.state.lock().unwrap().received_frames.len() > frames_before);
    }
}
