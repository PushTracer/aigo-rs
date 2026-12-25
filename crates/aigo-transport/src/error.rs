//! Transport layer error types.

use std::fmt;

use aigo_proto::ProtoError;

/// Errors returned by device enumeration, HID I/O, or the worker thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// Safety rule rejected a forbidden device (e.g., bootloader `0x33C3:0x6677`).
    SafetyBlocked(String),
    /// Target USB device was not found.
    DeviceNotFound { vid: u16, pid: u16 },
    /// Device could not be opened due to exclusive lock (e.g., official `AIGO.exe`).
    AccessDenied(String),
    /// Device disconnected during open or I/O (triggers auto-reconnect).
    Disconnected(String),
    /// I/O or control handshake timed out.
    Timeout(String),
    /// Underlying OS/transport I/O error.
    Io(String),
    /// Protocol framing, decoding, or argument error.
    Protocol(ProtoError),
    /// Worker thread has shut down.
    WorkerStopped,
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SafetyBlocked(msg) => write!(f, "SAFETY BLOCK: {msg}"),
            Self::DeviceNotFound { vid, pid } => {
                write!(f, "device not found: VID 0x{vid:04X} / PID 0x{pid:04X}")
            }
            Self::AccessDenied(msg) => write!(f, "access denied: {msg}"),
            Self::Disconnected(msg) => write!(f, "device disconnected: {msg}"),
            Self::Timeout(msg) => write!(f, "timeout: {msg}"),
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Protocol(err) => write!(f, "protocol error: {err}"),
            Self::WorkerStopped => write!(f, "device worker thread has stopped"),
        }
    }
}

impl std::error::Error for TransportError {}

impl From<ProtoError> for TransportError {
    fn from(value: ProtoError) -> Self {
        Self::Protocol(value)
    }
}
