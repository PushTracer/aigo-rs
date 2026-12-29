//! Known Byyeetek / AIGO USB LCD device matrix and bootloader safety guards.

use crate::constants::{AIGO_VID, BOOTLOADER_PID, BOOTLOADER_VID, R360_HEIGHT, R360_WIDTH};

/// Operating system running inside the LCD controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceOs {
    Linux,
    Rtos,
}

impl DeviceOs {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "Linux",
            Self::Rtos => "RTOS",
        }
    }
}

/// Static metadata for a supported Byyeetek / AIGO `0x1D6B` device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceSpec {
    pub project_code: &'static str,
    pub vid: u16,
    pub pid: u16,
    pub os: DeviceOs,
    pub width: Option<u16>,
    pub height: Option<u16>,
    pub description: &'static str,
}

/// Complete list of 10 known `VID 0x1D6B` devices from the compatibility matrix.
pub const KNOWN_DEVICES: &[DeviceSpec] = &[
    DeviceSpec {
        project_code: "C03P02S1099",
        vid: AIGO_VID,
        pid: 0x0103,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0103)",
    },
    DeviceSpec {
        project_code: "C03P04S0600",
        vid: AIGO_VID,
        pid: 0x0113,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0113)",
    },
    DeviceSpec {
        project_code: "C03P05S0273",
        vid: AIGO_VID,
        pid: 0x011D,
        os: DeviceOs::Linux,
        width: Some(R360_WIDTH),
        height: Some(R360_HEIGHT),
        description: "AIGO Bingpo R360 (320x320, verified)",
    },
    DeviceSpec {
        project_code: "C03P06S0340",
        vid: AIGO_VID,
        pid: 0x0120,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0120)",
    },
    DeviceSpec {
        project_code: "C03P07S0599",
        vid: AIGO_VID,
        pid: 0x0136,
        os: DeviceOs::Rtos,
        width: None,
        height: None,
        description: "Byyeetek/AIGO RTOS LCD 1:2 (0x0136)",
    },
    DeviceSpec {
        project_code: "C03P08S0400",
        vid: AIGO_VID,
        pid: 0x0137,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0137)",
    },
    DeviceSpec {
        project_code: "C03P09S0273",
        vid: AIGO_VID,
        pid: 0x0138,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0138)",
    },
    DeviceSpec {
        project_code: "C03P0AS0340",
        vid: AIGO_VID,
        pid: 0x0139,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0139)",
    },
    DeviceSpec {
        project_code: "C03P0ES1099",
        vid: AIGO_VID,
        pid: 0x0171,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0171)",
    },
    DeviceSpec {
        project_code: "C03P0FS0600",
        vid: AIGO_VID,
        pid: 0x0172,
        os: DeviceOs::Linux,
        width: None,
        height: None,
        description: "Byyeetek/AIGO Linux LCD (0x0172)",
    },
];

/// Returns `true` if the VID:PID matches the firmware flashing bootloader (`0x33C3:0x6677`).
#[inline]
pub const fn is_forbidden_bootloader(vid: u16, pid: u16) -> bool {
    vid == BOOTLOADER_VID && pid == BOOTLOADER_PID
}

/// Looks up a known device specification by USB VID and PID.
pub fn find_device(vid: u16, pid: u16) -> Option<&'static DeviceSpec> {
    if is_forbidden_bootloader(vid, pid) {
        return None;
    }
    KNOWN_DEVICES
        .iter()
        .find(|dev| dev.vid == vid && dev.pid == pid)
}

/// Values verified on a production device. Catalog-only PIDs have no implicit display defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayCapabilities {
    pub size: (u16, u16),
    pub rotations: [u16; 4],
    pub report_len: usize,
    pub realtime_jpeg: bool,
    pub firmware: &'static str,
}
impl DeviceSpec {
    pub fn verified_display(&self) -> Option<DisplayCapabilities> {
        (self.vid == AIGO_VID && self.pid == crate::R360_PID).then_some(DisplayCapabilities {
            size: (R360_WIDTH, R360_HEIGHT),
            rotations: [0, 90, 180, 270],
            report_len: crate::HID_WINDOWS_REPORT_LEN,
            realtime_jpeg: true,
            firmware: "V1.2.7",
        })
    }
}

#[test]
fn only_r360_has_verified_capabilities() {
    let mut all = KNOWN_DEVICES
        .iter()
        .filter_map(DeviceSpec::verified_display);
    let spec = all.next().unwrap();
    assert_eq!(spec.size, (320, 320));
    assert_eq!(spec.report_len, 1025);
    assert!(all.next().is_none());
    assert!(find_device(BOOTLOADER_VID, BOOTLOADER_PID).is_none());
}
