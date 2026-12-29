//! Pure-Rust (`no_std` + `alloc`) protocol implementation for Byyeetek / AIGO USB LCD devices.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod command;
pub mod constants;
pub mod devices;
pub mod error;
pub mod frame;
pub mod tlv;

#[cfg(feature = "serde")]
pub use command::ConnInfo;
pub use command::{Command, ControlRequest, ControlResponse, Method};
pub use constants::*;
pub use devices::{find_device, is_forbidden_bootloader, DeviceOs, DeviceSpec, KNOWN_DEVICES};
pub use error::ProtoError;
pub use frame::{
    compute_checksum, decode_message_frame, encode_message_frame, encode_message_report,
    to_windows_hid_report,
};
pub use tlv::{
    encode_tlv_packets, iter_tlv_packets, parse_tlv_packet, DataFrameTlvPacket,
    DataFrameTlvReassembler,
};

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    #[test]
    fn reject_ambiguous_or_truncated_responses() {
        for response in [
            "1 200\r\n\r\n",
            "2 200\r\nAckNumber=2\r\n\r\n",
            "1 200\r\nAckNumber=2\r\nAckNumber=3\r\n\r\n",
            "1 200\r\nAckNumber=2\r\nContentLength=2\r\n\r\nx",
            "1 200\r\nAckNumber=2\r\nContentLength=0\r\n\r\nx",
            "1 200\r\nAckNumber=x\r\n\r\n",
        ] {
            assert!(ControlResponse::parse(response.as_bytes()).is_err());
        }
    }

    #[test]
    fn control_requests_roundtrip() {
        let requests = [
            ControlRequest::conn(1, 1766669999000),
            ControlRequest::power_resume(2, 1766669999010),
            ControlRequest::heartbeat(3, 1766669999020),
            ControlRequest::realtime_display(4, 1766669999030, true),
            ControlRequest::realtime_display(5, 1766669999040, false),
        ];

        for req in requests {
            let raw_payload = req.to_payload_bytes();
            let report = req.to_hid_payload().expect("encode report");
            let decoded = decode_message_frame(&report).expect("decode report");
            assert_eq!(decoded, raw_payload);

            let win_report = to_windows_hid_report(&report);
            assert_eq!(win_report[0], 0x00);
            assert_eq!(&win_report[1..], &report[..]);
        }
    }

    #[test]
    fn escape_golden_vector_304_bytes() {
        // Matches protocol.zh-CN.md §2 escape example:
        // unescaped payload = 304 bytes containing '[' (0x5B) and 'Z' (0x5A)
        // total_len = 309 (0x0135), wire frame length = 311 bytes.
        let mut payload = Vec::with_capacity(304);
        let header = b"1 200\r\nAckNumber=2\r\nContentType=json\r\nContentLength=239\r\n\r\n{\"sn\":\"BYZL2520\",\"attribute\":[1,2],\"pad\":\"";
        payload.extend_from_slice(header);
        while payload.len() < 302 {
            payload.push(b'a');
        }
        payload.extend_from_slice(b"\"}");
        assert_eq!(payload.len(), 304);
        assert_eq!(payload.iter().filter(|&&b| b == 0x5A).count(), 1);
        assert_eq!(payload.iter().filter(|&&b| b == 0x5B).count(), 1);

        let frame = encode_message_frame(&payload).expect("encode golden frame");
        assert_eq!(frame[0], 0x5A);
        assert_eq!(&frame[1..3], &0x0135u16.to_be_bytes());
        assert_eq!(frame.len(), 311);
        assert_eq!(*frame.last().unwrap(), 0x5A);

        // Verify exact escape pairs appear on the wire.
        assert!(frame.windows(2).any(|w| w == [0x5B, 0x01]));
        assert!(frame.windows(2).any(|w| w == [0x5B, 0x02]));

        // Verify checksum formula.
        let expected_ck = compute_checksum(309, &payload);
        assert_eq!(frame[frame.len() - 2], expected_ck);

        let decoded = decode_message_frame(&frame).expect("decode golden frame");
        assert_eq!(decoded, payload);
    }

    #[test]
    fn checksum_equal_to_delimiter_or_escape_roundtrips() {
        for target_ck in [0x5Au8, 0x5Bu8] {
            let total_len = 6u16; // 1-byte payload
            let [hi, lo] = total_len.to_be_bytes();
            let byte = target_ck.wrapping_sub(hi).wrapping_sub(lo);
            let payload = vec![byte];
            assert_eq!(compute_checksum(total_len, &payload), target_ck);

            let report = encode_message_report(&payload).expect("encode report");
            let decoded = decode_message_frame(&report).expect("decode report");
            assert_eq!(decoded, payload);
        }
    }

    #[test]
    fn control_response_parse_with_escaped_json() {
        let json = r#"{"attribute":[1,2],"OS":"Linux","productId":"C03P05S0273","version":"V1.2.7","space":102400,"brightness":80,"degree":0,"sn":"BYZL2520EXAMPLE00001","osdState":1,"mode":0,"logo":0,"timeout":0}"#;
        let raw_resp = alloc::format!(
            "1 200\r\nAckNumber=2\r\nContentType=json\r\nContentLength={}\r\n\r\n{}",
            json.len(),
            json
        );
        let report = encode_message_report(raw_resp.as_bytes()).expect("encode resp");
        let decoded = decode_message_frame(&report).expect("decode resp");
        let resp = ControlResponse::parse(&decoded).expect("parse resp");

        assert_eq!(resp.protocol_version, 1);
        assert_eq!(resp.status_code, 200);
        assert_eq!(resp.ack_number, Some(2));
        assert_eq!(resp.content_type.as_deref(), Some("json"));
        assert_eq!(resp.content_length, Some(json.len()));

        #[cfg(feature = "serde")]
        {
            let info = resp.parse_conn_info().expect("parse conn json");
            assert_eq!(info.os.as_deref(), Some("Linux"));
            assert_eq!(info.product_id.as_deref(), Some("C03P05S0273"));
            assert_eq!(info.sn.as_deref(), Some("BYZL2520EXAMPLE00001"));
        }
    }

    #[test]
    fn tlv_packet_lengths_and_boundaries() {
        // 19,464-byte sample from protocol.zh-CN.md §4 -> 20 blocks (0x0014)
        let mut fake_jpeg = vec![0x42u8; 19_464];
        fake_jpeg[0] = 0xFF;
        fake_jpeg[1] = 0xD8;
        fake_jpeg[19_462] = 0xFF;
        fake_jpeg[19_463] = 0xD9;

        let packets =
            encode_tlv_packets(&fake_jpeg, 0x21, TLV_MEDIA_REALTIME_JPEG).expect("encode tlv");
        assert_eq!(packets.len(), 20);
        assert_eq!(packets[0][0], 0x5C);
        assert_eq!(&packets[0][1..3], &0x03FDu16.to_be_bytes()); // 1021
        assert_eq!(packets[0][3], 0x21);
        assert_eq!(&packets[0][4..6], &0x0014u16.to_be_bytes()); // 20
        assert_eq!(&packets[0][6..8], &0x0000u16.to_be_bytes());
        assert_eq!(packets[0][8], 0x01);
        assert!(packets[0][9..24].iter().all(|&b| b == 0));

        // Last packet: 464 bytes chunk -> length 485 (0x01E5)
        let last = &packets[19];
        assert_eq!(&last[1..3], &485u16.to_be_bytes());
        assert_eq!(&last[6..8], &19u16.to_be_bytes());
        assert!(last[24 + 464..].iter().all(|&b| b == 0));

        // Exact 1000-byte and 1001-byte boundary checks
        let p1000 = encode_tlv_packets(&vec![1u8; 1000], 0, TLV_MEDIA_REALTIME_JPEG).unwrap();
        assert_eq!(p1000.len(), 1);
        assert_eq!(&p1000[0][1..3], &1021u16.to_be_bytes());

        let p1001 = encode_tlv_packets(&vec![1u8; 1001], 0, TLV_MEDIA_REALTIME_JPEG).unwrap();
        assert_eq!(p1001.len(), 2);
        assert_eq!(&p1001[1][1..3], &22u16.to_be_bytes());

        assert_eq!(
            encode_tlv_packets(&[], 0, TLV_MEDIA_REALTIME_JPEG),
            Err(ProtoError::EmptyImage)
        );
    }

    #[test]
    fn tlv_98_frames_reassemble_stress_test() {
        let mut reassembler = DataFrameTlvReassembler::new();
        for frame_idx in 0..98usize {
            let len = 19_389 + (frame_idx * 17) % (20_536 - 19_389 + 1);
            let mut jpeg = Vec::with_capacity(len);
            jpeg.push(0xFF);
            jpeg.push(0xD8);
            for i in 2..len - 2 {
                jpeg.push(((frame_idx.wrapping_mul(31)) ^ i) as u8);
            }
            jpeg.push(0xFF);
            jpeg.push(0xD9);

            // Simulate seq_sec progressing 0x21..=0x25 across the 98 frames
            let seq_sec = 0x21 + (frame_idx / 20) as u8;
            let packets =
                encode_tlv_packets(&jpeg, seq_sec, TLV_MEDIA_REALTIME_JPEG).expect("encode frame");

            let mut out = None;
            for pkt in &packets {
                let parsed = parse_tlv_packet(pkt).expect("parse packet");
                assert_eq!(parsed.seq_sec, seq_sec);
                out = reassembler.push_packet(parsed).expect("reassemble");
            }
            let assembled = out.expect("complete frame");
            assert_eq!(assembled.len(), len);
            assert_eq!(&assembled[..2], &[0xFF, 0xD8]);
            assert_eq!(&assembled[len - 2..], &[0xFF, 0xD9]);
            assert_eq!(assembled, jpeg);
        }
    }

    #[test]
    fn safety_bootloader_and_device_lookup() {
        assert!(is_forbidden_bootloader(0x33C3, 0x6677));
        assert!(!is_forbidden_bootloader(0x1D6B, 0x011D));
        assert_eq!(find_device(0x33C3, 0x6677), None);

        let r360 = find_device(0x1D6B, 0x011D).expect("find R360");
        assert_eq!(r360.project_code, "C03P05S0273");
        assert_eq!(r360.os, DeviceOs::Linux);
        assert_eq!(r360.width, Some(320));
        assert_eq!(r360.height, Some(320));
        assert_eq!(KNOWN_DEVICES.len(), 10);
    }

    #[test]
    fn phase1_control_builders_and_safety_allowlist() {
        let b = ControlRequest::brightness(1, 1000, 150);
        assert_eq!(b.command, Command::Brightness);
        assert_eq!(b.body, br#"{"value":100}"#);

        let r = ControlRequest::rotate(2, 1000, 270).expect("valid angle");
        assert_eq!(r.command, Command::Rotate);
        assert_eq!(r.body, br#"{"degree":270}"#);
        assert!(matches!(
            ControlRequest::rotate(2, 1000, 45),
            Err(ProtoError::InvalidArgument(_))
        ));

        let t = ControlRequest::timeout(3, 1000, 120);
        assert_eq!(t.command, Command::Timeout);
        assert_eq!(t.body, br#"{"value":120}"#);

        let d_on = ControlRequest::display_in_sleep(4, 1000, true);
        assert_eq!(d_on.command, Command::DisplayInSleep);
        assert_eq!(d_on.body, br#"{"enable":true}"#);

        let d_off = ControlRequest::display_in_sleep(5, 1000, false);
        assert_eq!(d_off.body, br#"{"enable":false}"#);

        let m = ControlRequest::mode(6, 1000, 2);
        assert_eq!(m.command, Command::Mode);
        assert_eq!(m.body, br#"{"value":2}"#);

        for req in [b, r, t, d_on, d_off, m] {
            let report = req.to_hid_payload().expect("encode");
            assert_eq!(
                decode_message_frame(&report).expect("decode"),
                req.to_payload_bytes()
            );
        }

        // Parse helpers
        assert_eq!(Method::from_str_name("post"), Some(Method::Post));
        assert_eq!(Method::from_str_name("STATE"), Some(Method::State));
        assert_eq!(Method::from_str_name("unknown"), None);
        assert_eq!(
            Command::from_str_name("brightness"),
            Some(Command::Brightness)
        );
        assert_eq!(Command::from_str_name("nonexistent"), None);

        // Phase 1 safety allowlist blocks destructive/flashing/fan-write commands
        assert!(Command::Conn.is_phase1_safe());
        assert!(Command::Brightness.is_phase1_safe());
        assert!(Command::Rotate.is_phase1_safe());
        assert!(Command::Timeout.is_phase1_safe());
        assert!(Command::DisplayInSleep.is_phase1_safe());
        assert!(Command::Mode.is_phase1_safe());
        assert!(!Command::Reboot.is_phase1_safe());
        assert!(!Command::Recovery.is_phase1_safe());
        assert!(!Command::SnSet.is_phase1_safe());
        assert!(!Command::MediaDelete.is_phase1_safe());
        assert!(!Command::FanLcdSet.is_phase1_safe());
    }
}
