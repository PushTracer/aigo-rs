//! Protocol constants for Byyeetek / AIGO USB HID LCD devices.

/// Vendor ID shared by Byyeetek / AIGO USB LCD devices (reused Linux Foundation VID).
pub const AIGO_VID: u16 = 0x1D6B;

/// Product ID for AIGO Bingpo R360 (C03P05S0273, 320x320, embedded Linux).
pub const R360_PID: u16 = 0x011D;

/// Bootloader / firmware flashing Vendor ID (libusbK "Byyeetek Device").
///
/// SAFETY: Never open or send display protocol frames to this VID:PID.
pub const BOOTLOADER_VID: u16 = 0x33C3;

/// Bootloader / firmware flashing Product ID.
///
/// SAFETY: Never open or send display protocol frames to this VID:PID.
pub const BOOTLOADER_PID: u16 = 0x6677;

/// USB Interrupt OUT/IN report payload length (excluding Windows Report ID byte).
pub const HID_PAYLOAD_LEN: usize = 1024;

/// Windows HID report buffer length including leading Report ID `0x00`.
pub const HID_WINDOWS_REPORT_LEN: usize = 1025;

/// Leading Report ID byte used by Windows HID stack.
pub const HID_REPORT_ID: u8 = 0x00;

/// Control-plane `MessageFrame` start/end delimiter.
pub const FRAME_DELIM: u8 = 0x5A;

/// Control-plane escape prefix byte.
pub const ESCAPE_PREFIX: u8 = 0x5B;

/// Escaped second byte representing literal `0x5A`.
pub const ESCAPE_5A: u8 = 0x01;

/// Escaped second byte representing literal `0x5B`.
pub const ESCAPE_5B: u8 = 0x02;

/// Data-plane `DataFrameTLV` start tag.
pub const TLV_TAG: u8 = 0x5C;

/// Fixed header length before JPEG chunk bytes (`tag` + `length` + 21-byte header).
pub const TLV_HEADER_LEN: usize = 24;

/// Value-header length included in the TLV `length` field (`21 + chunk_len`).
pub const TLV_VALUE_HEADER_LEN: usize = 21;

/// Maximum JPEG payload bytes carried in a single `DataFrameTLV` packet.
pub const TLV_MAX_CHUNK_LEN: usize = 1000;

/// `media_type` value for realtime JPEG streaming frames.
pub const TLV_MEDIA_REALTIME_JPEG: u8 = 0x01;

/// Default screen width in pixels for Bingpo R360.
pub const R360_WIDTH: u16 = 320;

/// Default screen height in pixels for Bingpo R360.
pub const R360_HEIGHT: u16 = 320;
