//! Protocol error types.

use core::fmt;

/// Errors returned while encoding, decoding, or validating protocol data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoError {
    /// Payload or encoded frame exceeds the protocol/HID report limit.
    PayloadTooLarge { size: usize, max: usize },
    /// Frame is shorter than the minimum valid length.
    FrameTooShort { actual: usize, min: usize },
    /// Missing or mismatched `0x5A` frame delimiter.
    InvalidDelimiter { position: &'static str, actual: u8 },
    /// Declared `total_length` in `MessageFrame` is invalid (e.g., `< 5`).
    InvalidTotalLength { total_len: usize },
    /// Encountered an unrecognized byte following escape prefix `0x5B`.
    InvalidEscape(u8),
    /// Calculated checksum does not match received checksum byte.
    ChecksumMismatch { expected: u8, actual: u8 },
    /// Failed to parse HTTP-like control response text.
    InvalidResponse,
    /// `DataFrameTLV` tag byte was not `0x5C`.
    InvalidTlvTag(u8),
    /// `DataFrameTLV` declared length is invalid for packet size or chunk length.
    InvalidTlvLength { declared: usize, chunk_len: usize },
    /// `DataFrameTLV` block index or total block count is invalid/out of order.
    InvalidTlvBlockIndex,
    /// Attempted to encode an empty image payload into TLV packets.
    EmptyImage,
    /// Invalid argument passed to a protocol request builder.
    InvalidArgument(&'static str),
    /// Attempted to target the forbidden firmware bootloader device (`0x33C3:0x6677`).
    ForbiddenBootloaderDevice,
}

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLarge { size, max } => {
                write!(f, "payload too large: {size} bytes (max {max})")
            }
            Self::FrameTooShort { actual, min } => {
                write!(f, "frame too short: {actual} bytes (min {min})")
            }
            Self::InvalidDelimiter { position, actual } => {
                write!(
                    f,
                    "invalid frame delimiter at {position}: expected 0x5A, got 0x{actual:02X}"
                )
            }
            Self::InvalidTotalLength { total_len } => {
                write!(f, "invalid frame total_len: {total_len} (must be >= 5)")
            }
            Self::InvalidEscape(byte) => {
                write!(f, "invalid escape sequence: 0x5B 0x{byte:02X}")
            }
            Self::ChecksumMismatch { expected, actual } => {
                write!(
                    f,
                    "checksum mismatch: expected 0x{expected:02X}, got 0x{actual:02X}"
                )
            }
            Self::InvalidResponse => write!(f, "invalid control response format"),
            Self::InvalidTlvTag(tag) => {
                write!(f, "invalid TLV tag: expected 0x5C, got 0x{tag:02X}")
            }
            Self::InvalidTlvLength {
                declared,
                chunk_len,
            } => {
                write!(
                    f,
                    "invalid TLV length: declared {declared}, chunk_len {chunk_len}"
                )
            }
            Self::InvalidTlvBlockIndex => write!(f, "invalid or out-of-order TLV block index"),
            Self::EmptyImage => write!(f, "image buffer is empty"),
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
            Self::ForbiddenBootloaderDevice => {
                write!(
                    f,
                    "refusing to access bootloader device VID 0x33C3 / PID 0x6677"
                )
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for ProtoError {}
