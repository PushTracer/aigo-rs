//! Send one owned frame. Never recycle a partial or interrupted transfer.
use super::*;

pub(super) fn send(
    sess: &mut dyn DeviceSession,
    shared: &SharedState,
    timeout: Duration,
    queued: Instant,
    frame: FramePayload,
) -> Result<(), TransportError> {
    let t0 = Instant::now();
    for packet in iter_tlv_packets(&frame.jpeg, frame.seq_sec, frame.media_type)? {
        if shared.power().paused {
            return Err(TransportError::SafetyBlocked("display paused".into()));
        }
        sess.write_payload(&packet, timeout)?;
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let mut spare = frame.jpeg;
    if spare.capacity() <= 512 * 1024 {
        spare.clear();
        *shared
            .completed_jpeg
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = spare;
    }
    shared.update_status(|s| {
        s.state = ConnectionState::Streaming;
        s.realtime_enabled = true;
        s.frames_sent += 1;
        s.last_frame_ms = elapsed_ms;
        s.last_queue_ms = (t0 - queued).as_secs_f64() * 1000.;
    });

    Ok(())
}

#[test]
fn interrupted_frame_is_neither_counted_nor_recycled() {
    use crate::MockBackend;
    use aigo_proto::HID_PAYLOAD_LEN;
    struct Interrupted<'a> {
        shared: &'a SharedState,
        info: HidDeviceInfo,
        writes: usize,
        pause: bool,
    }
    impl DeviceSession for Interrupted<'_> {
        fn info(&self) -> &HidDeviceInfo {
            &self.info
        }
        fn write_payload(
            &mut self,
            _: &[u8; HID_PAYLOAD_LEN],
            _: Duration,
        ) -> Result<(), TransportError> {
            self.writes += 1;
            if self.pause {
                self.shared.pause(None);
            } else if self.writes == 2 {
                return Err(TransportError::Disconnected("mock disconnect".into()));
            }
            Ok(())
        }
        fn read_payload(
            &mut self,
            _: Duration,
        ) -> Result<Option<[u8; HID_PAYLOAD_LEN]>, TransportError> {
            panic!("no ACKs during a TLV frame")
        }
    }
    let client = DeviceClient::spawn_with_backend(MockBackend::new(), Default::default()).unwrap();
    client.wait_ready(Duration::from_secs(2)).unwrap();
    let shared = &client.shared;
    for pause in [false, true] {
        let mut sess = Interrupted {
            shared,
            info: MockBackend::device_info(),
            writes: 0,
            pause,
        };
        let frame = FramePayload {
            jpeg: vec![63; 3001],
            seq_sec: 1,
            media_type: TLV_MEDIA_REALTIME_JPEG,
        };
        let err = send(
            &mut sess,
            shared,
            Duration::from_millis(100),
            Instant::now(),
            frame,
        )
        .unwrap_err();
        if pause {
            assert!(matches!(err, TransportError::SafetyBlocked(_)));
            assert_eq!(sess.writes, 1);
        } else {
            assert!(matches!(err, TransportError::Disconnected(_)));
            assert_eq!(sess.writes, 2);
        }
        assert_eq!(client.status().frames_sent, 0);
        assert_eq!(shared.completed_jpeg.lock().unwrap().capacity(), 0);
    }
}
