//! Control-plane `MessageFrame` encoding, escaping, checksum, and decoding.

use alloc::vec::Vec;

use crate::constants::{
    ESCAPE_5A, ESCAPE_5B, ESCAPE_PREFIX, FRAME_DELIM, HID_PAYLOAD_LEN, HID_REPORT_ID,
    HID_WINDOWS_REPORT_LEN,
};
use crate::error::ProtoError;

/// Computes the 8-bit frame checksum:
/// `((total_len >> 8) + (total_len & 0xFF) + sum(unescaped_payload)) & 0xFF`.
#[inline]
pub fn compute_checksum(total_len: u16, unescaped_payload: &[u8]) -> u8 {
    let [hi, lo] = total_len.to_be_bytes();
    let mut sum = hi.wrapping_add(lo);
    for &b in unescaped_payload {
        sum = sum.wrapping_add(b);
    }
    sum
}

/// Encodes an unescaped payload into a `MessageFrame`:
/// `[0x5A] [total_len: u16 BE] [escaped(payload)] [checksum: u8] [0x5A]`.
///
/// Only `payload` bytes are escaped (`0x5A -> 0x5B 0x01`, `0x5B -> 0x5B 0x02`).
/// `total_len` is `payload.len() + 5` (excluding escape expansion).
pub fn encode_message_frame(payload: &[u8]) -> Result<Vec<u8>, ProtoError> {
    let total_len_usize = payload
        .len()
        .checked_add(5)
        .ok_or(ProtoError::PayloadTooLarge {
            size: payload.len(),
            max: u16::MAX as usize - 5,
        })?;
    let total_len = u16::try_from(total_len_usize).map_err(|_| ProtoError::PayloadTooLarge {
        size: payload.len(),
        max: u16::MAX as usize - 5,
    })?;

    let checksum = compute_checksum(total_len, payload);
    let mut out = Vec::with_capacity(total_len_usize + 8);
    out.push(FRAME_DELIM);
    out.extend_from_slice(&total_len.to_be_bytes());
    for &b in payload {
        match b {
            FRAME_DELIM => {
                out.push(ESCAPE_PREFIX);
                out.push(ESCAPE_5A);
            }
            ESCAPE_PREFIX => {
                out.push(ESCAPE_PREFIX);
                out.push(ESCAPE_5B);
            }
            _ => out.push(b),
        }
    }
    out.push(checksum);
    out.push(FRAME_DELIM);
    Ok(out)
}

/// Encodes a control payload into a zero-padded 1024-byte HID report payload.
pub fn encode_message_report(payload: &[u8]) -> Result<[u8; HID_PAYLOAD_LEN], ProtoError> {
    let frame = encode_message_frame(payload)?;
    if frame.len() > HID_PAYLOAD_LEN {
        return Err(ProtoError::PayloadTooLarge {
            size: frame.len(),
            max: HID_PAYLOAD_LEN,
        });
    }
    let mut report = [0u8; HID_PAYLOAD_LEN];
    report[..frame.len()].copy_from_slice(&frame);
    Ok(report)
}

/// Prepends Windows HID Report ID `0x00` to produce a 1025-byte write buffer.
#[inline]
pub fn to_windows_hid_report(payload: &[u8; HID_PAYLOAD_LEN]) -> [u8; HID_WINDOWS_REPORT_LEN] {
    let mut buf = [0u8; HID_WINDOWS_REPORT_LEN];
    buf[0] = HID_REPORT_ID;
    buf[1..].copy_from_slice(payload);
    buf
}

/// Decodes a `MessageFrame` and returns the unescaped payload bytes.
///
/// Trailing zero-padding after the closing `0x5A` delimiter is ignored.
/// Uses the declared `total_len` to read exact payload bytes so a checksum byte
/// equal to `0x5A` cannot prematurely terminate decoding.
pub fn decode_message_frame(raw: &[u8]) -> Result<Vec<u8>, ProtoError> {
    if raw.len() < 5 {
        return Err(ProtoError::FrameTooShort {
            actual: raw.len(),
            min: 5,
        });
    }
    if raw[0] != FRAME_DELIM {
        return Err(ProtoError::InvalidDelimiter {
            position: "start",
            actual: raw[0],
        });
    }

    let total_len_u16 = u16::from_be_bytes([raw[1], raw[2]]);
    let total_len = total_len_u16 as usize;
    if total_len < 5 {
        return Err(ProtoError::InvalidTotalLength { total_len });
    }
    let expected_payload_len = total_len - 5;

    let mut payload = Vec::with_capacity(expected_payload_len);
    let mut idx = 3usize;
    while payload.len() < expected_payload_len {
        let byte = *raw.get(idx).ok_or(ProtoError::FrameTooShort {
            actual: raw.len(),
            min: idx + 1,
        })?;
        idx += 1;
        if byte == ESCAPE_PREFIX {
            let esc = *raw.get(idx).ok_or(ProtoError::FrameTooShort {
                actual: raw.len(),
                min: idx + 1,
            })?;
            idx += 1;
            match esc {
                ESCAPE_5A => payload.push(FRAME_DELIM),
                ESCAPE_5B => payload.push(ESCAPE_PREFIX),
                other => return Err(ProtoError::InvalidEscape(other)),
            }
        } else {
            payload.push(byte);
        }
    }

    let actual_checksum = *raw.get(idx).ok_or(ProtoError::FrameTooShort {
        actual: raw.len(),
        min: idx + 2,
    })?;
    idx += 1;

    let end_delim = *raw.get(idx).ok_or(ProtoError::FrameTooShort {
        actual: raw.len(),
        min: idx + 1,
    })?;
    if end_delim != FRAME_DELIM {
        return Err(ProtoError::InvalidDelimiter {
            position: "end",
            actual: end_delim,
        });
    }

    let expected_checksum = compute_checksum(total_len_u16, &payload);
    if actual_checksum != expected_checksum {
        return Err(ProtoError::ChecksumMismatch {
            expected: expected_checksum,
            actual: actual_checksum,
        });
    }

    Ok(payload)
}
