//! Windows platform integration: single-instance mutex, console attachment,
//! HKCU autostart, system tray icon (using embedded PE icon), and lock-screen /
//! sleep-resume session watcher.

use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::sync::Mutex;
use std::thread::{self, JoinHandle};

use aigo_ui::UiCommand;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, LoadIconW,
    PostMessageW, PostQuitMessage, RegisterClassW, TranslateMessage, HWND_MESSAGE, IDI_APPLICATION,
    MSG, WM_CLOSE, WM_DESTROY, WM_POWERBROADCAST, WM_USER, WM_WTSSESSION_CHANGE, WNDCLASSW,
};

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const AUTOSTART_NAME: &str = "AIGO-RS";
const WM_TRAY_ICON: u32 = WM_USER + 100;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const PBT_APMRESUMEAUTOMATIC: usize = 0x12;

static SESSION_CMD_TX: Mutex<Option<mpsc::Sender<UiCommand>>> = Mutex::new(None);
static SESSION_SLEEP_ON_LOCK: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

/// Attaches stdout/stderr to the parent terminal when a GUI-subsystem binary is
/// invoked with CLI flags (e.g., `--headless-demo`, `--export-preview`, `--help`).
pub fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Single-instance mutex guard ensuring only one desktop client runs at a time.
pub struct SingleInstanceGuard(HANDLE);

impl SingleInstanceGuard {
    pub fn acquire(name: &str) -> Option<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let h = unsafe { CreateMutexW(null(), 0, wide.as_ptr()) };
        if h.is_null() {
            return None;
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(h) };
            return None;
        }
        Some(Self(h))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Checks whether AIGO-RS is registered under `HKCU\...\Run`.
pub fn is_autostart_enabled() -> bool {
    let sub_w: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let val_w: Vec<u16> = AUTOSTART_NAME.encode_utf16().chain(Some(0)).collect();
    let mut hkey: HKEY = null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) } != 0 {
        return false;
    }
    let mut data_len = 0u32;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut data_len,
        )
    };
    unsafe { RegCloseKey(hkey) };
    rc == 0
}

/// Enables or disables Windows login autostart via `HKCU\...\Run`.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let sub_w: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let val_w: Vec<u16> = AUTOSTART_NAME.encode_utf16().chain(Some(0)).collect();
    let mut hkey: HKEY = null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_WRITE, &mut hkey) };
    if rc != 0 {
        return Err(format!("RegOpenKeyExW failed with error {rc}"));
    }

    let result = if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
        let quoted = format!("\"{}\"", exe.display());
        let data: Vec<u16> = quoted.encode_utf16().chain(Some(0)).collect();
        let rc = unsafe {
            RegSetValueExW(
                hkey,
                val_w.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * size_of::<u16>()) as u32,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("RegSetValueExW failed with error {rc}"))
        }
    } else {
        let _ = unsafe { RegDeleteValueW(hkey, val_w.as_ptr()) };
        Ok(())
    };

    unsafe { RegCloseKey(hkey) };
    result
}

/// Hidden Win32 message-window host managing the system tray icon and
/// lock-screen / power-resume notifications (`WM_WTSSESSION_CHANGE` + `WM_POWERBROADCAST`).
pub struct PlatformSessionHost {
    hwnd_raw: usize,
    thread: Option<JoinHandle<()>>,
}

impl PlatformSessionHost {
    pub fn spawn(cmd_tx: mpsc::Sender<UiCommand>, sleep_on_lock: bool) -> Self {
        SESSION_SLEEP_ON_LOCK.store(sleep_on_lock, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut g) = SESSION_CMD_TX.lock() {
            *g = Some(cmd_tx);
        }

        let (ready_tx, ready_rx) = mpsc::channel::<usize>();
        let thread = thread::Builder::new()
            .name("aigo-win-session".to_string())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(null());
                let class_name: Vec<u16> = "AigoRsSessionHost\0".encode_utf16().collect();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(session_wnd_proc),
                    hInstance: hinst,
                    lpszClassName: class_name.as_ptr(),
                    ..zeroed()
                };
                RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    hinst,
                    null(),
                );

                if hwnd.is_null() {
                    let _ = ready_tx.send(0);
                    return;
                }

                // Register lock/unlock notifications.
                let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);

                // Register system tray icon using embedded RT_GROUP_ICON id 1 (fallback IDI_APPLICATION).
                let mut hicon = LoadIconW(hinst, 1usize as *const u16);
                if hicon.is_null() {
                    hicon = LoadIconW(null_mut(), IDI_APPLICATION);
                }
                let mut nid: NOTIFYICONDATAW = zeroed();
                nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = 1;
                nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
                nid.uCallbackMessage = WM_TRAY_ICON;
                nid.hIcon = hicon;
                let tip: Vec<u16> = "AIGO-RS v1.0.0 - Bingpo R360\0".encode_utf16().collect();
                let copy_len = tip.len().min(nid.szTip.len());
                nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);

                let _ = ready_tx.send(hwnd as usize);

                let mut msg: MSG = zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = WTSUnRegisterSessionNotification(hwnd);
            })
            .ok();

        let hwnd_raw = ready_rx.recv().unwrap_or(0);
        Self { hwnd_raw, thread }
    }
}

impl Drop for PlatformSessionHost {
    fn drop(&mut self) {
        if self.hwnd_raw != 0 {
            unsafe {
                PostMessageW(self.hwnd_raw as HWND, WM_CLOSE, 0, 0);
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Ok(mut g) = SESSION_CMD_TX.lock() {
            *g = None;
        }
    }
}

unsafe extern "system" fn session_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_WTSSESSION_CHANGE => {
            if wparam == WTS_SESSION_LOCK {
                if SESSION_SLEEP_ON_LOCK.load(std::sync::atomic::Ordering::Relaxed) {
                    if let Ok(g) = SESSION_CMD_TX.lock() {
                        if let Some(ref tx) = *g {
                            let _ = tx.send(UiCommand::SetPower(false));
                        }
                    }
                }
            } else if wparam == WTS_SESSION_UNLOCK {
                if let Ok(g) = SESSION_CMD_TX.lock() {
                    if let Some(ref tx) = *g {
                        let _ = tx.send(UiCommand::SetPower(true));
                    }
                }
            }
            0
        }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMRESUMEAUTOMATIC {
                if let Ok(g) = SESSION_CMD_TX.lock() {
                    if let Some(ref tx) = *g {
                        let _ = tx.send(UiCommand::SetPower(true));
                    }
                }
            }
            1
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Returns a brief platform status summary line for logs.
pub fn init_platform_summary() -> String {
    format!(
        "AIGO-RS v{} ready (autostart={})",
        env!("CARGO_PKG_VERSION"),
        is_autostart_enabled()
    )
}
