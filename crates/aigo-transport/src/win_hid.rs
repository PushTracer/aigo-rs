//! Pure-Rust Windows HID backend using `windows-sys` (SetupAPI + HidD + overlapped I/O).

use std::ffi::OsString;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStringExt;
use std::ptr::{null, null_mut};
use std::time::Duration;

use aigo_proto::{
    find_device, is_forbidden_bootloader, to_windows_hid_report, HID_PAYLOAD_LEN,
    HID_WINDOWS_REPORT_LEN,
};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE,
    DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetManufacturerString,
    HidD_GetPreparsedData, HidD_GetProductString, HidD_GetSerialNumberString, HidP_GetCaps,
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_NO_MORE_ITEMS,
    ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::error::TransportError;
use crate::traits::{DeviceBackend, DeviceSession, HidDeviceInfo};

/// RAII wrapper for an overlapped Win32 event handle.
struct EventHandle(HANDLE);

impl EventHandle {
    fn new_manual_reset() -> Result<Self, TransportError> {
        let h = unsafe { CreateEventW(null(), 1, 0, null()) };
        if h.is_null() {
            let err = unsafe { GetLastError() };
            return Err(classify_win32_error("CreateEventW", err));
        }
        Ok(Self(h))
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

// CancelIoEx only requests cancellation. Even ERROR_NOT_FOUND can mean that
// the operation completed concurrently. Keep the report, event and OVERLAPPED
// alive until the kernel has finished with this specific request.
fn cancel_and_drain(handle: HANDLE, operation: &OVERLAPPED) {
    let mut transferred = 0;
    unsafe {
        CancelIoEx(handle, operation);
        GetOverlappedResult(handle, operation, &mut transferred, 1);
    }
}

/// Active Windows HID session opened with overlapped I/O.
pub struct WinHidSession {
    handle: HANDLE,
    info: HidDeviceInfo,
}

// SAFETY: A Win32 file/HID HANDLE is safe to transfer across threads when exclusively owned.
unsafe impl Send for WinHidSession {}

impl Drop for WinHidSession {
    fn drop(&mut self) {
        if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

impl DeviceSession for WinHidSession {
    fn info(&self) -> &HidDeviceInfo {
        &self.info
    }

    fn write_payload(
        &mut self,
        payload: &[u8; HID_PAYLOAD_LEN],
        timeout: Duration,
    ) -> Result<(), TransportError> {
        let timeout_ms = duration_to_ms(timeout);
        let report = to_windows_hid_report(payload);
        let event = EventHandle::new_manual_reset()?;
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        overlapped.hEvent = event.0;

        let mut written: u32 = 0;
        let ok = unsafe {
            WriteFile(
                self.handle,
                report.as_ptr(),
                report.len() as u32,
                &mut written,
                &mut overlapped,
            )
        };

        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                return Err(classify_win32_error("WriteFile", err));
            }
            match unsafe { WaitForSingleObject(event.0, timeout_ms) } {
                WAIT_OBJECT_0 => {
                    let res =
                        unsafe { GetOverlappedResult(self.handle, &overlapped, &mut written, 0) };
                    if res == 0 {
                        let res_err = unsafe { GetLastError() };
                        return Err(classify_win32_error(
                            "WriteFile/GetOverlappedResult",
                            res_err,
                        ));
                    }
                }
                WAIT_TIMEOUT => {
                    cancel_and_drain(self.handle, &overlapped);
                    return Err(TransportError::Timeout(format!(
                        "WriteFile timed out after {timeout_ms} ms"
                    )));
                }
                other => {
                    cancel_and_drain(self.handle, &overlapped);
                    return Err(TransportError::Io(format!(
                        "WriteFile WaitForSingleObject returned 0x{other:X}"
                    )));
                }
            }
        }

        if written as usize != HID_WINDOWS_REPORT_LEN {
            return Err(TransportError::Io(format!(
                "short HID write: wrote {written} bytes, expected {HID_WINDOWS_REPORT_LEN}"
            )));
        }

        Ok(())
    }

    fn read_payload(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<[u8; HID_PAYLOAD_LEN]>, TransportError> {
        let timeout_ms = duration_to_ms(timeout);
        let mut buf = [0u8; HID_WINDOWS_REPORT_LEN];
        let event = EventHandle::new_manual_reset()?;
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        overlapped.hEvent = event.0;

        let mut read: u32 = 0;
        let ok = unsafe {
            ReadFile(
                self.handle,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut read,
                &mut overlapped,
            )
        };

        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_IO_PENDING {
                return Err(classify_win32_error("ReadFile", err));
            }
            match unsafe { WaitForSingleObject(event.0, timeout_ms) } {
                WAIT_OBJECT_0 => {
                    let res =
                        unsafe { GetOverlappedResult(self.handle, &overlapped, &mut read, 0) };
                    if res == 0 {
                        let res_err = unsafe { GetLastError() };
                        return Err(classify_win32_error(
                            "ReadFile/GetOverlappedResult",
                            res_err,
                        ));
                    }
                }
                WAIT_TIMEOUT => {
                    cancel_and_drain(self.handle, &overlapped);
                    return Ok(None);
                }
                other => {
                    cancel_and_drain(self.handle, &overlapped);
                    return Err(TransportError::Io(format!(
                        "ReadFile WaitForSingleObject returned 0x{other:X}"
                    )));
                }
            }
        }

        if read as usize != HID_WINDOWS_REPORT_LEN || buf[0] != 0 {
            return Err(TransportError::Io(format!(
                "invalid HID input report: length={read}, id={}",
                buf[0]
            )));
        }
        let mut payload = [0u8; HID_PAYLOAD_LEN];
        payload.copy_from_slice(&buf[1..]);
        Ok(Some(payload))
    }
}

/// Pure-Rust Windows HID backend implementing [`DeviceBackend`].
#[derive(Debug, Default, Clone, Copy)]
pub struct WinHidBackend;

impl DeviceBackend for WinHidBackend {
    fn enumerate(&self) -> Result<Vec<HidDeviceInfo>, TransportError> {
        enumerate_aigo_devices()
    }

    fn open(&self, vid: u16, pid: u16) -> Result<Box<dyn DeviceSession>, TransportError> {
        if is_forbidden_bootloader(vid, pid) {
            return Err(TransportError::SafetyBlocked(
                "Refusing to open bootloader device VID 0x33C3 / PID 0x6677.".to_string(),
            ));
        }
        if find_device(vid, pid).is_none() {
            return Err(TransportError::SafetyBlocked(format!(
                "Unknown device {vid:04X}:{pid:04X}"
            )));
        }

        let devices = enumerate_aigo_entries(Some((vid, pid)))?;
        let matching: Vec<EnumeratedEntry> = devices
            .into_iter()
            .filter(|e| e.info.vid == vid && e.info.pid == pid)
            .collect();

        if matching.is_empty() {
            return Err(TransportError::DeviceNotFound { vid, pid });
        }

        let target = matching
            .iter()
            .find(|e| {
                e.info.output_report_len as usize == HID_WINDOWS_REPORT_LEN
                    && e.info.input_report_len as usize == HID_WINDOWS_REPORT_LEN
            })
            .cloned()
            .ok_or_else(|| {
                let summary: Vec<String> = matching
                    .iter()
                    .map(|e| {
                        format!(
                            "in={}B out={}B usage=0x{:04X}:0x{:04X}",
                            e.info.input_report_len,
                            e.info.output_report_len,
                            e.info.usage_page,
                            e.info.usage
                        )
                    })
                    .collect();
                TransportError::Io(format!(
                    "Found 0x{vid:04X}:0x{pid:04X}, but none has 1025-byte IN/OUT reports: [{}]",
                    summary.join(", ")
                ))
            })?;

        let handle = unsafe {
            CreateFileW(
                target.path_wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE {
            let err = unsafe { GetLastError() };
            if err == ERROR_SHARING_VIOLATION || err == ERROR_ACCESS_DENIED {
                return Err(TransportError::AccessDenied(format!(
                    "Win32 error {err} (sharing/access denied). Official AIGO.exe may hold the device exclusively."
                )));
            }
            return Err(classify_win32_error("CreateFileW", err));
        }

        let session = WinHidSession {
            handle,
            info: target.info,
        };
        if query_identity(handle) != Some((vid, pid)) {
            return Err(TransportError::SafetyBlocked(
                "HID identity changed during open".into(),
            ));
        }
        Ok(Box::new(session))
    }
}

#[derive(Clone)]
struct EnumeratedEntry {
    info: HidDeviceInfo,
    path_wide: Vec<u16>,
}

/// Enumerates all present `VID 0x1D6B` HID interfaces using read-only metadata access.
/// Never opens or returns the forbidden bootloader (`0x33C3:0x6677`).
pub fn enumerate_aigo_devices() -> Result<Vec<HidDeviceInfo>, TransportError> {
    Ok(enumerate_aigo_entries(None)?
        .into_iter()
        .map(|e| e.info)
        .collect())
}

// SetupAPI supplies the PnP instance ID without opening a device handle.
fn allowed_identity(instance: &str, target: Option<(u16, u16)>) -> Option<(u16, u16)> {
    let mut parts = instance.split('\\');
    if !parts.next()?.eq_ignore_ascii_case("HID") {
        return None;
    }
    let hardware = parts.next()?.to_ascii_uppercase();
    if parts.next()?.is_empty() || parts.next().is_some() {
        return None;
    }
    let mut fields = hardware.split('&');
    let parse = |field: &str, prefix: &str| {
        let hex = field.strip_prefix(prefix)?;
        if hex.len() != 4 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u16::from_str_radix(hex, 16).ok()
    };
    let vid = parse(fields.next()?, "VID_")?;
    let pid = parse(fields.next()?, "PID_")?;
    if fields.any(|s| s.starts_with("VID_") || s.starts_with("PID_"))
        || is_forbidden_bootloader(vid, pid)
        || target.is_some_and(|id| id != (vid, pid))
    {
        return None;
    }
    find_device(vid, pid).map(|_| (vid, pid))
}

fn query_identity(handle: HANDLE) -> Option<(u16, u16)> {
    let mut attrs: HIDD_ATTRIBUTES = unsafe { zeroed() };
    attrs.Size = size_of::<HIDD_ATTRIBUTES>() as u32;
    (unsafe { HidD_GetAttributes(handle, &mut attrs) } != 0)
        .then_some((attrs.VendorID, attrs.ProductID))
}

fn enumerate_aigo_entries(
    target: Option<(u16, u16)>,
) -> Result<Vec<EnumeratedEntry>, TransportError> {
    let mut hid_guid: GUID = unsafe { zeroed() };
    unsafe {
        HidD_GetHidGuid(&mut hid_guid);
    }

    let dev_info = unsafe {
        SetupDiGetClassDevsW(
            &hid_guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if dev_info == INVALID_HANDLE_VALUE as isize {
        let err = unsafe { GetLastError() };
        return Err(classify_win32_error("SetupDiGetClassDevsW", err));
    }

    let mut results = Vec::new();
    let mut index: u32 = 0;

    loop {
        let mut iface_data: SP_DEVICE_INTERFACE_DATA = unsafe { zeroed() };
        iface_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;

        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(dev_info, null(), &hid_guid, index, &mut iface_data)
        };
        index += 1;
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_ITEMS {
                break;
            }
            break;
        }

        let mut required_size: u32 = 0;
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                null_mut(),
                0,
                &mut required_size,
                null_mut(),
            );
        }
        if required_size == 0 {
            continue;
        }

        // Use aligned storage and bound the UTF-16 path to the returned buffer.
        let mut detail_buf = vec![0u32; (required_size as usize).div_ceil(4)];
        let detail_ptr = detail_buf
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        let mut node: SP_DEVINFO_DATA = unsafe { zeroed() };
        node.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        let ok = unsafe {
            (*detail_ptr).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            SetupDiGetDeviceInterfaceDetailW(
                dev_info,
                &iface_data,
                detail_ptr,
                required_size,
                null_mut(),
                &mut node,
            )
        };
        if ok == 0 {
            continue;
        }

        let mut instance = [0u16; 256];
        if unsafe {
            SetupDiGetDeviceInstanceIdW(
                dev_info,
                &node,
                instance.as_mut_ptr(),
                instance.len() as u32,
                null_mut(),
            )
        } == 0
        {
            continue;
        }
        let Some(identity) = allowed_identity(&wide_to_string(&instance), target) else {
            continue;
        };
        let offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let units = (required_size as usize).saturating_sub(offset) / 2;
        let raw_path = unsafe {
            std::slice::from_raw_parts(
                detail_buf.as_ptr().cast::<u8>().add(offset).cast::<u16>(),
                units,
            )
        };
        let Some(end) = raw_path.iter().position(|&c| c == 0) else {
            continue;
        };
        let path_wide = raw_path[..=end].to_vec();
        let path = wide_to_string(&path_wide);

        // Open with desired_access = 0 for metadata-only query (safe even while AIGO.exe runs).
        let handle = unsafe {
            CreateFileW(
                path_wide.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            continue;
        }

        if query_identity(handle) == Some(identity) {
            let manufacturer = query_hid_string(handle, HidD_GetManufacturerString);
            let product = query_hid_string(handle, HidD_GetProductString);
            let serial = query_hid_string(handle, HidD_GetSerialNumberString);

            let (mut input_len, mut output_len, mut usage_page, mut usage) = (0, 0, 0, 0);
            let mut preparsed: PHIDP_PREPARSED_DATA = unsafe { zeroed() };
            if unsafe { HidD_GetPreparsedData(handle, &mut preparsed) != 0 } {
                let mut caps: HIDP_CAPS = unsafe { zeroed() };
                if unsafe { HidP_GetCaps(preparsed, &mut caps) } == HIDP_STATUS_SUCCESS {
                    input_len = caps.InputReportByteLength;
                    output_len = caps.OutputReportByteLength;
                    usage_page = caps.UsagePage;
                    usage = caps.Usage;
                }
                unsafe {
                    HidD_FreePreparsedData(preparsed);
                }
            }

            results.push(EnumeratedEntry {
                info: HidDeviceInfo {
                    path,
                    vid: identity.0,
                    pid: identity.1,
                    manufacturer,
                    product,
                    serial,
                    input_report_len: input_len,
                    output_report_len: output_len,
                    usage_page,
                    usage,
                },
                path_wide,
            });
        }

        unsafe {
            CloseHandle(handle);
        }
    }

    unsafe {
        SetupDiDestroyDeviceInfoList(dev_info);
    }

    Ok(results)
}

/// Returns PIDs of any currently running `AIGO.exe` processes.
pub fn running_aigo_pids() -> Vec<u32> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }

    let mut pids = Vec::new();
    let mut entry: PROCESSENTRY32W = unsafe { zeroed() };
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) };
    while ok != 0 {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = OsString::from_wide(&entry.szExeFile[..len])
            .to_string_lossy()
            .to_ascii_lowercase();
        if name == "aigo.exe" {
            pids.push(entry.th32ProcessID);
        }
        ok = unsafe { Process32NextW(snapshot, &mut entry) };
    }

    unsafe {
        CloseHandle(snapshot);
    }

    pids
}

fn classify_win32_error(op: &str, err: u32) -> TransportError {
    match err {
        // ERROR_FILE_NOT_FOUND(2), ERROR_INVALID_HANDLE(6), ERROR_BAD_COMMAND(22),
        // ERROR_GEN_FAILURE(31), ERROR_BROKEN_PIPE(109), ERROR_NO_SUCH_DEVICE(433),
        // ERROR_DEVICE_NOT_CONNECTED(1167)
        2 | 6 | 22 | 31 | 109 | 433 | 1167 => {
            TransportError::Disconnected(format!("{op} failed with Win32 error {err}"))
        }
        5 | 32 => TransportError::AccessDenied(format!("{op} failed with Win32 error {err}")),
        _ => TransportError::Io(format!("{op} failed with Win32 error {err}")),
    }
}

fn duration_to_ms(d: Duration) -> u32 {
    d.as_millis().min(u32::MAX as u128) as u32
}

fn query_hid_string(
    handle: HANDLE,
    func: unsafe extern "system" fn(HANDLE, *mut core::ffi::c_void, u32) -> u8,
) -> Option<String> {
    let mut buf = [0u16; 128];
    let ok = unsafe {
        func(
            handle,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            (buf.len() * 2) as u32,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if len == 0 {
        return None;
    }
    Some(
        OsString::from_wide(&buf[..len])
            .to_string_lossy()
            .into_owned(),
    )
}

fn wide_to_string(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    OsString::from_wide(&wide[..len])
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_drain_pending_windows_io_without_hid() {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_NOTIFY_CHANGE_FILE_NAME,
        };

        // A private empty directory provides cancellable overlapped I/O without a USB device.
        let path = std::env::temp_dir().join(format!("aigo-io-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let dir = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED)
            .open(&path)
            .unwrap();
        let handle = dir.as_raw_handle();
        for _ in 0..8 {
            let event = EventHandle::new_manual_reset().unwrap();
            let mut op: OVERLAPPED = unsafe { zeroed() };
            op.hEvent = event.0;
            let mut data = [0u32; 64];
            let ok = unsafe {
                ReadDirectoryChangesW(
                    handle,
                    data.as_mut_ptr().cast(),
                    std::mem::size_of_val(&data) as u32,
                    0,
                    FILE_NOTIFY_CHANGE_FILE_NAME,
                    null_mut(),
                    &mut op,
                    None,
                )
            };
            assert_ne!(ok, 0);
            cancel_and_drain(handle, &op);
            assert_eq!(unsafe { WaitForSingleObject(event.0, 0) }, WAIT_OBJECT_0);
        }
        drop(dir);
        std::fs::remove_dir(path).unwrap();
    }

    #[test]
    fn filter_before_opening_even_metadata_handles() {
        let target = (aigo_proto::AIGO_VID, aigo_proto::R360_PID);
        let mut opens = 0;
        for instance in [
            r"HID\VID_33C3&PID_6677\1",
            r"hid\vid_33c3&pid_6677&mi_00\2",
            r"HID\VID_1D6B&PID_FFFF\3",
            r"HID\VID_1D6B&PID_011D0\4",
            r"HID\VID_1D6B&PID_011D&PID_6677\5",
            r"HID\VID_1D6B&PID_0103\6",
            r"HID\VID_1D6B&PID_011D",
            "",
        ] {
            if allowed_identity(instance, Some(target)).is_some() {
                opens += 1;
            }
        }
        assert_eq!(opens, 0);
        assert_eq!(allowed_identity(r"HID\VID_33C3&PID_6677\1", None), None);
        assert_eq!(
            allowed_identity(r"hid\vid_1d6b&pid_011d&mi_00&Col01\7", None),
            Some(target)
        );
    }
}
