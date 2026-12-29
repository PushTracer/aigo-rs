//! HTTP/1-like text control protocol requests, responses, and known commands.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt::Write as _;

use crate::constants::HID_PAYLOAD_LEN;
use crate::error::ProtoError;
use crate::frame::encode_message_report;

/// Control request method verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Post,
    State,
    Get,
}

impl Method {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Post => "POST",
            Self::State => "STATE",
            Self::Get => "GET",
        }
    }

    pub fn from_str_name(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("POST") {
            Some(Self::Post)
        } else if s.eq_ignore_ascii_case("STATE") {
            Some(Self::State)
        } else if s.eq_ignore_ascii_case("GET") {
            Some(Self::Get)
        } else {
            None
        }
    }
}

/// Complete enumeration of all 18 identified Byyeetek / AIGO control commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Handshake and device info query (verified).
    Conn,
    /// Power / wake / suspend control (verified).
    Power,
    /// Heartbeat and status sync (verified).
    All,
    /// Enable or disable realtime JPEG streaming (verified).
    RealtimeDisplay,
    Brightness,
    Rotate,
    Mode,
    Timeout,
    Reboot,
    Recovery,
    DisplayInSleep,
    SysinfoDisplay,
    Config,
    WaterBlockScreen,
    WaterBlockScreenId,
    FanLcdSet,
    MediaDelete,
    SnSet,
}

impl Command {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Conn => "conn",
            Self::Power => "power",
            Self::All => "all",
            Self::RealtimeDisplay => "realtimeDisplay",
            Self::Brightness => "brightness",
            Self::Rotate => "rotate",
            Self::Mode => "mode",
            Self::Timeout => "timeout",
            Self::Reboot => "reboot",
            Self::Recovery => "recovery",
            Self::DisplayInSleep => "displayInSleep",
            Self::SysinfoDisplay => "sysinfoDisplay",
            Self::Config => "config",
            Self::WaterBlockScreen => "waterBlockScreen",
            Self::WaterBlockScreenId => "waterBlockScreenId",
            Self::FanLcdSet => "fanLCDSet",
            Self::MediaDelete => "mediaDelete",
            Self::SnSet => "snSet",
        }
    }

    pub fn from_str_name(s: &str) -> Option<Self> {
        match s {
            "conn" => Some(Self::Conn),
            "power" => Some(Self::Power),
            "all" => Some(Self::All),
            "realtimeDisplay" => Some(Self::RealtimeDisplay),
            "brightness" => Some(Self::Brightness),
            "rotate" => Some(Self::Rotate),
            "mode" => Some(Self::Mode),
            "timeout" => Some(Self::Timeout),
            "reboot" => Some(Self::Reboot),
            "recovery" => Some(Self::Recovery),
            "displayInSleep" => Some(Self::DisplayInSleep),
            "sysinfoDisplay" => Some(Self::SysinfoDisplay),
            "config" => Some(Self::Config),
            "waterBlockScreen" => Some(Self::WaterBlockScreen),
            "waterBlockScreenId" => Some(Self::WaterBlockScreenId),
            "fanLCDSet" => Some(Self::FanLcdSet),
            "mediaDelete" => Some(Self::MediaDelete),
            "snSet" => Some(Self::SnSet),
            _ => None,
        }
    }

    /// Returns `true` only for safe display/config commands allowed in Phase 1 CLI/transport.
    /// Blocks destructive, flashing, or fan-write commands (`reboot`, `recovery`, `snSet`,
    /// `mediaDelete`, `fanLCDSet`, etc.).
    pub const fn is_phase1_safe(self) -> bool {
        matches!(
            self,
            Self::Conn
                | Self::Power
                | Self::All
                | Self::RealtimeDisplay
                | Self::Brightness
                | Self::Rotate
                | Self::Timeout
                | Self::DisplayInSleep
                | Self::Mode
        )
    }
}

/// Structured HTTP/1-like control request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlRequest {
    pub method: Method,
    pub command: Command,
    pub seq_number: u32,
    pub date_ms: u64,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

impl ControlRequest {
    /// Creates a `POST conn 1` handshake request.
    pub fn conn(seq_number: u32, date_ms: u64) -> Self {
        Self {
            method: Method::Post,
            command: Command::Conn,
            seq_number,
            date_ms,
            content_type: None,
            body: Vec::new(),
        }
    }

    /// Creates a `POST power 1` request with `{"event":"resume"}`.
    pub fn power_resume(seq_number: u32, date_ms: u64) -> Self {
        Self::json(
            Method::Post,
            Command::Power,
            seq_number,
            date_ms,
            br#"{"event":"resume"}"#,
        )
    }

    /// Creates a `POST power 1` request with `{"event":"suspend"}`.
    pub fn power_suspend(seq_number: u32, date_ms: u64) -> Self {
        Self::json(
            Method::Post,
            Command::Power,
            seq_number,
            date_ms,
            br#"{"event":"suspend"}"#,
        )
    }

    /// Creates a `STATE all 1` heartbeat request with `{"heartbeat":1}`.
    pub fn heartbeat(seq_number: u32, date_ms: u64) -> Self {
        Self::json(
            Method::State,
            Command::All,
            seq_number,
            date_ms,
            br#"{"heartbeat":1}"#,
        )
    }

    /// Creates a `POST realtimeDisplay 1` request toggling realtime JPEG streaming.
    pub fn realtime_display(seq_number: u32, date_ms: u64, enable: bool) -> Self {
        let body: &[u8] = if enable {
            br#"{"enable":true}"#
        } else {
            br#"{"enable":false}"#
        };
        Self::json(
            Method::Post,
            Command::RealtimeDisplay,
            seq_number,
            date_ms,
            body,
        )
    }

    /// Creates a `POST brightness 1` request (clamps `level` to `0..=100`).
    /// Verified on R360 firmware V1.2.7: uses JSON key `"value"`.
    pub fn brightness(seq_number: u32, date_ms: u64, level: u8) -> Self {
        let clamped = level.min(100);
        let body = alloc::format!(r#"{{"value":{clamped}}}"#);
        Self::json(
            Method::Post,
            Command::Brightness,
            seq_number,
            date_ms,
            body.as_bytes(),
        )
    }

    /// Creates a `POST rotate 1` request for `0 | 90 | 180 | 270` degrees.
    /// Verified on R360 firmware V1.2.7: uses JSON key `"degree"`.
    pub fn rotate(seq_number: u32, date_ms: u64, degree: u16) -> Result<Self, ProtoError> {
        if !matches!(degree, 0 | 90 | 180 | 270) {
            return Err(ProtoError::InvalidArgument(
                "rotation degree must be 0, 90, 180, or 270",
            ));
        }
        let body = alloc::format!(r#"{{"degree":{degree}}}"#);
        Ok(Self::json(
            Method::Post,
            Command::Rotate,
            seq_number,
            date_ms,
            body.as_bytes(),
        ))
    }

    /// Creates a `POST timeout 1` request setting screen timeout in seconds.
    /// Verified on R360 firmware V1.2.7: uses JSON key `"value"`.
    pub fn timeout(seq_number: u32, date_ms: u64, seconds: u32) -> Self {
        let body = alloc::format!(r#"{{"value":{seconds}}}"#);
        Self::json(
            Method::Post,
            Command::Timeout,
            seq_number,
            date_ms,
            body.as_bytes(),
        )
    }

    /// Creates a `POST displayInSleep 1` request.
    pub fn display_in_sleep(seq_number: u32, date_ms: u64, enable: bool) -> Self {
        let body: &[u8] = if enable {
            br#"{"enable":true}"#
        } else {
            br#"{"enable":false}"#
        };
        Self::json(
            Method::Post,
            Command::DisplayInSleep,
            seq_number,
            date_ms,
            body,
        )
    }

    /// Creates a `POST mode 1` request setting display mode.
    /// Verified on R360 firmware V1.2.7: uses JSON key `"value"`.
    pub fn mode(seq_number: u32, date_ms: u64, mode: u8) -> Self {
        let body = alloc::format!(r#"{{"value":{mode}}}"#);
        Self::json(
            Method::Post,
            Command::Mode,
            seq_number,
            date_ms,
            body.as_bytes(),
        )
    }

    /// Helper for building a request with a JSON body.
    pub fn json(
        method: Method,
        command: Command,
        seq_number: u32,
        date_ms: u64,
        json_body: &[u8],
    ) -> Self {
        Self {
            method,
            command,
            seq_number,
            date_ms,
            content_type: Some("json".to_string()),
            body: json_body.to_vec(),
        }
    }

    /// Rebuild a caller-supplied command from its typed wire schema. An externally
    /// tagged enum accepts exactly one JSON key, including duplicate-key checks.
    #[cfg(feature = "serde")]
    pub fn checked(&self) -> Result<Self, ProtoError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Field {
            Value(u32),
            Degree(u16),
            Enable(bool),
            Event(String),
            Heartbeat(u8),
        }
        let invalid = ProtoError::InvalidArgument("invalid method, command or JSON fields");
        let (seq, date) = (self.seq_number, self.date_ms);
        if !self.command.is_phase1_safe() {
            return Err(ProtoError::InvalidArgument(
                "command outside safe allowlist",
            ));
        }
        if self.command == Command::Conn {
            return if self.method == Method::Post
                && self.content_type.is_none()
                && self.body.is_empty()
            {
                Ok(Self::conn(seq, date))
            } else {
                Err(invalid)
            };
        }
        if self.content_type.as_deref() != Some("json") || self.body.len() > HID_PAYLOAD_LEN {
            return Err(invalid);
        }
        let field: Field = serde_json::from_slice(&self.body).map_err(|_| invalid.clone())?;
        match (self.method, self.command, field) {
            (Method::State, Command::All, Field::Heartbeat(1)) => Ok(Self::heartbeat(seq, date)),
            (Method::Post, Command::Power, Field::Event(event)) => match event.as_str() {
                "resume" => Ok(Self::power_resume(seq, date)),
                "suspend" => Ok(Self::power_suspend(seq, date)),
                _ => Err(invalid),
            },
            (Method::Post, Command::Brightness, Field::Value(n @ 0..=100)) => {
                Ok(Self::brightness(seq, date, n as u8))
            }
            (Method::Post, Command::Rotate, Field::Degree(n)) => Self::rotate(seq, date, n),
            (Method::Post, Command::Mode, Field::Value(n @ 0..=255)) => {
                Ok(Self::mode(seq, date, n as u8))
            }
            (Method::Post, Command::Timeout, Field::Value(n)) => Ok(Self::timeout(seq, date, n)),
            (Method::Post, Command::DisplayInSleep, Field::Enable(on)) => {
                Ok(Self::display_in_sleep(seq, date, on))
            }
            (Method::Post, Command::RealtimeDisplay, Field::Enable(on)) => {
                Ok(Self::realtime_display(seq, date, on))
            }
            _ => Err(invalid),
        }
    }

    /// Serializes this request into raw unescaped text payload bytes.
    pub fn to_payload_bytes(&self) -> Vec<u8> {
        let mut header = String::with_capacity(96);
        let _ = write!(
            header,
            "{} {} 1\r\nSeqNumber={}\r\nDate={}\r\n",
            self.method.as_str(),
            self.command.as_str(),
            self.seq_number,
            self.date_ms
        );
        if let Some(ref ct) = self.content_type {
            let _ = write!(header, "ContentType={ct}\r\n");
        }
        if !self.body.is_empty() || self.content_type.is_some() {
            let _ = write!(header, "ContentLength={}\r\n", self.body.len());
        }
        header.push_str("\r\n");

        let mut bytes = header.into_bytes();
        bytes.extend_from_slice(&self.body);
        bytes
    }

    /// Encodes this request as a framed, zero-padded 1024-byte HID payload.
    pub fn to_hid_payload(&self) -> Result<[u8; HID_PAYLOAD_LEN], ProtoError> {
        if !self.command.is_phase1_safe() {
            return Err(ProtoError::InvalidArgument(
                "command outside safe allowlist",
            ));
        }
        #[cfg(feature = "serde")]
        let request = self.checked()?;
        #[cfg(not(feature = "serde"))]
        let request = self;
        encode_message_report(&request.to_payload_bytes())
    }
}

/// Parsed HTTP/1-like control response from the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlResponse {
    pub protocol_version: u8,
    pub status_code: u16,
    pub ack_number: Option<u32>,
    pub content_type: Option<String>,
    pub content_length: Option<usize>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl ControlResponse {
    /// Parses an unescaped `MessageFrame` payload into a `ControlResponse`.
    pub fn parse(bytes: &[u8]) -> Result<Self, ProtoError> {
        let (head, raw_body) = split_header_body(bytes).ok_or(ProtoError::InvalidResponse)?;
        let head_str = core::str::from_utf8(head).map_err(|_| ProtoError::InvalidResponse)?;

        let mut lines = head_str.lines();
        let status_line = lines.next().ok_or(ProtoError::InvalidResponse)?.trim();
        let mut status_parts = status_line.split_whitespace();
        let version_str = status_parts.next().ok_or(ProtoError::InvalidResponse)?;
        let code_str = status_parts.next().ok_or(ProtoError::InvalidResponse)?;

        let protocol_version = version_str
            .parse::<u8>()
            .map_err(|_| ProtoError::InvalidResponse)?;
        let status_code = code_str
            .parse::<u16>()
            .map_err(|_| ProtoError::InvalidResponse)?;

        if protocol_version != 1 || !(100..=599).contains(&status_code) {
            return Err(ProtoError::InvalidResponse);
        }
        let mut ack_number = None;
        let mut content_type = None;
        let mut content_length = None;
        let mut headers = Vec::new();

        for line in lines {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("AckNumber") {
                if ack_number.is_some() {
                    return Err(ProtoError::InvalidResponse);
                }
                ack_number = Some(
                    val.parse::<u32>()
                        .map_err(|_| ProtoError::InvalidResponse)?,
                );
            } else if key.eq_ignore_ascii_case("ContentType") {
                content_type = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("ContentLength") {
                if content_length.is_some() {
                    return Err(ProtoError::InvalidResponse);
                }
                content_length = Some(
                    val.parse::<usize>()
                        .map_err(|_| ProtoError::InvalidResponse)?,
                );
            }
            headers.push((key.to_string(), val.to_string()));
        }

        if ack_number.is_none() || content_length.is_some_and(|len| len != raw_body.len()) {
            return Err(ProtoError::InvalidResponse);
        }
        let body = raw_body.to_vec();

        Ok(Self {
            protocol_version,
            status_code,
            ack_number,
            content_type,
            content_length,
            headers,
            body,
        })
    }

    /// Returns the response body as UTF-8 text if valid.
    pub fn body_str(&self) -> Option<&str> {
        core::str::from_utf8(&self.body).ok()
    }

    /// Parses the JSON body of a `POST conn 1` response into `ConnInfo`.
    #[cfg(feature = "serde")]
    pub fn parse_conn_info(&self) -> Result<ConnInfo, serde_json::Error> {
        serde_json::from_slice(&self.body)
    }
}

fn split_header_body(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some((&bytes[..pos], &bytes[pos + 4..]));
    }
    if let Some(pos) = bytes.windows(2).position(|w| w == b"\n\n") {
        return Some((&bytes[..pos], &bytes[pos + 2..]));
    }
    None
}

/// Device metadata returned by `POST conn 1`.
#[cfg(feature = "serde")]
#[derive(Debug, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct ConnInfo {
    pub attribute: Option<serde_json::Value>,
    #[serde(rename = "OS")]
    pub os: Option<String>,
    #[serde(rename = "productId")]
    pub product_id: Option<String>,
    pub version: Option<serde_json::Value>,
    pub space: Option<serde_json::Value>,
    pub brightness: Option<serde_json::Value>,
    pub degree: Option<serde_json::Value>,
    pub sn: Option<String>,
    #[serde(rename = "osdState")]
    pub osd_state: Option<serde_json::Value>,
    pub mode: Option<serde_json::Value>,
    pub logo: Option<serde_json::Value>,
    pub timeout: Option<serde_json::Value>,
}
