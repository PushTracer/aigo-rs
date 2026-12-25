//! Abstract device backend and session traits for HID, Serial, ADB, or Mock transports.

use std::time::Duration;

use aigo_proto::HID_PAYLOAD_LEN;

use crate::error::TransportError;

/// Metadata for an enumerated LCD device interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidDeviceInfo {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    pub input_report_len: u16,
    pub output_report_len: u16,
    pub usage_page: u16,
    pub usage: u16,
}

/// Active open session to a single device.
pub trait DeviceSession: Send {
    /// Returns metadata for the connected device interface.
    fn info(&self) -> &HidDeviceInfo;

    /// Writes one 1024-byte HID payload (backend prepends platform Report ID if needed).
    fn write_payload(
        &mut self,
        payload: &[u8; HID_PAYLOAD_LEN],
        timeout: Duration,
    ) -> Result<(), TransportError>;

    /// Reads one 1024-byte HID payload (backend strips platform Report ID if present).
    /// Returns `Ok(None)` when `timeout` elapses with no incoming report.
    fn read_payload(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<[u8; HID_PAYLOAD_LEN]>, TransportError>;
}

/// Factory backend capable of enumerating and opening compatible LCD devices.
pub trait DeviceBackend: Send + 'static {
    /// Enumerates currently present compatible devices (excluding forbidden bootloaders).
    fn enumerate(&self) -> Result<Vec<HidDeviceInfo>, TransportError>;

    /// Opens a device session for the given USB VID/PID.
    fn open(&self, vid: u16, pid: u16) -> Result<Box<dyn DeviceSession>, TransportError>;
}
