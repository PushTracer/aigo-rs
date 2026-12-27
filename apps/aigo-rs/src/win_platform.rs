//! Windows platform integration:
//! - Single-instance mutex (wakes existing tray instance on second launch)
//! - HKCU autostart with `--minimized`
//! - Main HWND icon injection (`WM_SETICON` + `SetClassLongPtrW` from embedded PE icon)
//! - Main HWND subclassing for hide-to-tray on close / minimize
//! - System tray icon with left-click restore & native right-click context menu
//! - Lock-screen sleep / wake power notifications
//! - Zero-dependency native Windows file picker (`comdlg32.dll` `GetOpenFileNameW`)

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use aigo_ui::UiCommand;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT,
    WPARAM,
};
use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallWindowProcW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, EnumThreadWindows, FindWindowW, GetCursorPos, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, IsIconic, IsWindow, IsWindowVisible, LoadIconW,
    LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetClassLongPtrW,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TrackPopupMenu, TranslateMessage,
    GCLP_HICON, GCLP_HICONSM, GWLP_WNDPROC, ICON_BIG, ICON_SMALL, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR,
    MF_SEPARATOR, MF_STRING, MSG, SC_MINIMIZE, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    SW_HIDE, SW_RESTORE, SW_SHOW, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CLOSE,
    WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_POWERBROADCAST, WM_RBUTTONUP,
    WM_SETICON, WM_SYSCOMMAND, WM_USER, WM_WTSSESSION_CHANGE, WNDCLASSW, WNDPROC,
};

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const AUTOSTART_NAME: &str = "AIGO-RS";
const SESSION_CLASS: &str = "AigoRsSessionHost";

const WM_TRAY_ICON: u32 = WM_USER + 100;
const WM_SHOW_MAIN_WINDOW: u32 = WM_USER + 101;

const WM_QUERYENDSESSION: u32 = 0x0011;
const WM_ENDSESSION: u32 = 0x0016;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const PBT_APMSUSPEND: usize = 0x0004;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x12;

const MENU_SHOW: usize = 1001;
const MENU_WAKE: usize = 1002;
const MENU_SLEEP: usize = 1003;
const MENU_EXIT: usize = 1004;

static SESSION_CMD_TX: Mutex<Option<mpsc::Sender<UiCommand>>> = Mutex::new(None);
static POWER_SUSPEND_CB: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);
static SUSPENDED_GUARD: AtomicBool = AtomicBool::new(false);
static SESSION_LOCKED: AtomicBool = AtomicBool::new(false);
static SESSION_SLEEP_ON_LOCK: AtomicBool = AtomicBool::new(true);
static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(true);
static FORCE_QUIT: AtomicBool = AtomicBool::new(false);
static MAIN_HWND: AtomicUsize = AtomicUsize::new(0);
static ORIG_WNDPROC: AtomicUsize = AtomicUsize::new(0);

/// Registers a synchronous suspend callback invoked once on Windows shutdown (`WM_ENDSESSION`)
/// or sleep (`PBT_APMSUSPEND`) before the OS cuts USB power or freezes threads.
pub fn register_power_suspend_handler(cb: Arc<dyn Fn() + Send + Sync>) {
    SUSPENDED_GUARD.store(false, Ordering::SeqCst);
    if let Ok(mut g) = POWER_SUSPEND_CB.lock() {
        *g = Some(cb);
    }
}

fn trigger_sync_suspend() {
    if SUSPENDED_GUARD.swap(true, Ordering::SeqCst) {
        return;
    }
    let cb = POWER_SUSPEND_CB.lock().ok().and_then(|g| g.clone());
    if let Some(f) = cb {
        f();
    }
}

fn sync_session_power() {
    if let Ok(g) = SESSION_CMD_TX.lock() {
        if let Some(ref tx) = *g {
            let _ = tx.send(UiCommand::SyncSessionPower);
        }
    }
}

fn resume_system() {
    // Both windows receive resume broadcasts. Only the first releases sleep.
    if SUSPENDED_GUARD.swap(false, Ordering::SeqCst) {
        sync_session_power();
    }
}

pub fn system_suspended() -> bool {
    SUSPENDED_GUARD.load(Ordering::SeqCst)
}

pub fn locked_for_sleep() -> bool {
    SESSION_LOCKED.load(Ordering::SeqCst) && SESSION_SLEEP_ON_LOCK.load(Ordering::Relaxed)
}

#[cfg(test)]
#[test]
fn resume_broadcasts_are_deduplicated_and_do_not_unlock_the_session() {
    let (tx, rx) = mpsc::channel();
    *SESSION_CMD_TX.lock().unwrap() = Some(tx);
    SESSION_LOCKED.store(true, Ordering::SeqCst);
    SUSPENDED_GUARD.store(true, Ordering::SeqCst);
    resume_system();
    resume_system();
    assert!(matches!(rx.try_recv(), Ok(UiCommand::SyncSessionPower)));
    assert!(rx.try_recv().is_err());
    assert!(!system_suspended());
    assert!(locked_for_sleep());
    SESSION_LOCKED.store(false, Ordering::SeqCst);
    *SESSION_CMD_TX.lock().unwrap() = None;
}

/// Attaches stdout/stderr to the parent terminal when a GUI-subsystem binary is
/// invoked with CLI flags (e.g., `--headless-demo`, `--export-preview`, `--help`).
pub fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

pub fn set_minimize_to_tray_flag(enabled: bool) {
    MINIMIZE_TO_TRAY.store(enabled, Ordering::Relaxed);
}

pub fn set_sleep_on_lock_flag(enabled: bool) {
    SESSION_SLEEP_ON_LOCK.store(enabled, Ordering::Relaxed);
}

/// Returns `true` when the main window is visible and not minimized to the taskbar/tray.
pub fn is_main_window_visible() -> bool {
    let raw = MAIN_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return true;
    }
    let hwnd = raw as HWND;
    unsafe { IsWindow(hwnd) != 0 && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
}

/// Opens a directory in Windows File Explorer (creating it if it doesn't exist yet).
pub fn open_folder_in_explorer(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}

/// Wakes and focuses an already-running (possibly tray-hidden) instance of AIGO-RS.
pub fn wake_existing_instance() {
    let class_w: Vec<u16> = format!("{SESSION_CLASS}\0").encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(class_w.as_ptr(), null());
        if !hwnd.is_null() {
            let _ = PostMessageW(hwnd, WM_SHOW_MAIN_WINDOW, 0, 0);
        }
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

/// Enables or disables Windows login autostart via `HKCU\...\Run` (launches `--minimized`).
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
        let quoted = format!("\"{}\" --minimized", exe.display());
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

/// Must be called on the main UI thread immediately after `winit` creates the window:
/// injects the embedded PE icon into titlebar/taskbar/Alt+Tab and installs hide-to-tray
/// window subclassing (`WM_CLOSE` and `SC_MINIMIZE`).
pub fn attach_main_window_on_ui_thread(start_minimized: bool, minimize_to_tray: bool) {
    MINIMIZE_TO_TRAY.store(minimize_to_tray, Ordering::Relaxed);
    FORCE_QUIT.store(false, Ordering::Relaxed);

    unsafe {
        let mut found: HWND = null_mut();
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(enum_main_hwnd_cb),
            &mut found as *mut HWND as LPARAM,
        );
        if found.is_null() {
            return;
        }
        MAIN_HWND.store(found as usize, Ordering::Relaxed);

        let hinst = GetModuleHandleW(null());
        let big_w = GetSystemMetrics(SM_CXICON).max(32);
        let big_h = GetSystemMetrics(SM_CYICON).max(32);
        let sm_w = GetSystemMetrics(SM_CXSMICON).max(16);
        let sm_h = GetSystemMetrics(SM_CYSMICON).max(16);

        let big_icon = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, big_w, big_h, LR_DEFAULTCOLOR);
        let sm_icon = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, sm_w, sm_h, LR_DEFAULTCOLOR);

        if !big_icon.is_null() {
            SendMessageW(found, WM_SETICON, ICON_BIG as WPARAM, big_icon as LPARAM);
            SetClassLongPtrW(found, GCLP_HICON, big_icon as isize);
        }
        if !sm_icon.is_null() {
            SendMessageW(found, WM_SETICON, ICON_SMALL as WPARAM, sm_icon as LPARAM);
            SetClassLongPtrW(found, GCLP_HICONSM, sm_icon as isize);
        }

        // Install subclass proc to intercept Close & Minimize -> hide to tray when enabled.
        let prev = SetWindowLongPtrW(
            found,
            GWLP_WNDPROC,
            main_window_subclass_proc as *const () as isize,
        );
        if prev != 0 {
            ORIG_WNDPROC.store(prev as usize, Ordering::Relaxed);
        }

        if start_minimized {
            ShowWindow(found, SW_HIDE);
        }
    }
}

unsafe extern "system" fn enum_main_hwnd_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = lparam as *mut HWND;
    if !out.is_null() && (*out).is_null() && IsWindow(hwnd) != 0 {
        // Pick the visible top-level window owned by the UI thread.
        let style = GetWindowLongPtrW(hwnd, -16); // GWL_STYLE
        const WS_CAPTION: isize = 0x00C0_0000;
        if (style & WS_CAPTION) != 0 {
            *out = hwnd;
            return 0; // stop enumerating
        }
    }
    1
}

unsafe extern "system" fn main_window_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_QUERYENDSESSION {
        return 1; // Allow Windows shutdown immediately.
    }
    if msg == WM_ENDSESSION {
        if wparam != 0 {
            trigger_sync_suspend();
        }
        return 0;
    }
    if msg == WM_POWERBROADCAST {
        if wparam == PBT_APMSUSPEND {
            trigger_sync_suspend();
            return 1;
        }
        if wparam == PBT_APMRESUMEAUTOMATIC || wparam == PBT_APMRESUMESUSPEND {
            resume_system();
            return 1;
        }
    }
    if msg == WM_CLOSE && MINIMIZE_TO_TRAY.load(Ordering::Relaxed) && !FORCE_QUIT.load(Ordering::Relaxed)
    {
        ShowWindow(hwnd, SW_HIDE);
        return 0;
    }
    if msg == WM_SYSCOMMAND
        && ((wparam & 0xFFF0) == SC_MINIMIZE as usize)
        && MINIMIZE_TO_TRAY.load(Ordering::Relaxed)
    {
        ShowWindow(hwnd, SW_HIDE);
        return 0;
    }

    let orig = ORIG_WNDPROC.load(Ordering::Relaxed);
    if orig != 0 {
        let proc: WNDPROC = std::mem::transmute(orig);
        CallWindowProcW(proc, hwnd, msg, wparam, lparam)
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn restore_main_window() {
    let raw = MAIN_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    let hwnd = raw as HWND;
    unsafe {
        if IsWindow(hwnd) != 0 {
            ShowWindow(hwnd, SW_SHOW);
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}

fn request_force_quit() {
    FORCE_QUIT.store(true, Ordering::Relaxed);
    let raw = MAIN_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(raw as HWND, WM_CLOSE, 0, 0);
        }
    }
}

/// Hidden Win32 message-window host managing the system tray icon, context menu,
/// and lock-screen / power-resume notifications.
pub struct PlatformSessionHost {
    hwnd_raw: usize,
    thread: Option<JoinHandle<()>>,
}

impl PlatformSessionHost {
    pub fn spawn(cmd_tx: mpsc::Sender<UiCommand>, sleep_on_lock: bool) -> Self {
        SESSION_SLEEP_ON_LOCK.store(sleep_on_lock, Ordering::Relaxed);
        if let Ok(mut g) = SESSION_CMD_TX.lock() {
            *g = Some(cmd_tx);
        }

        let (ready_tx, ready_rx) = mpsc::channel::<usize>();
        let thread = thread::Builder::new()
            .name("aigo-win-session".to_string())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(null());
                let class_name: Vec<u16> = format!("{SESSION_CLASS}\0").encode_utf16().collect();
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(session_wnd_proc),
                    hInstance: hinst,
                    lpszClassName: class_name.as_ptr(),
                    ..zeroed()
                };
                RegisterClassW(&wc);

                // CRITICAL: Use a top-level hidden window (hWndParent = null), NOT HWND_MESSAGE,
                // because Windows does not deliver WM_QUERYENDSESSION / WM_ENDSESSION /
                // WM_POWERBROADCAST broadcast messages to message-only windows!
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    hinst,
                    null(),
                );

                if hwnd.is_null() {
                    let _ = ready_tx.send(0);
                    return;
                }

                let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);

                let sm_w = GetSystemMetrics(SM_CXSMICON).max(16);
                let sm_h = GetSystemMetrics(SM_CYSMICON).max(16);
                let mut hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON =
                    LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, sm_w, sm_h, LR_DEFAULTCOLOR);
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
                let tip: Vec<u16> = "AIGO-RS - 冰魄 R360 水冷屏控制台\0".encode_utf16().collect();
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

unsafe fn show_tray_context_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let show_w: Vec<u16> = "显示主界面\0".encode_utf16().collect();
    let wake_w: Vec<u16> = "唤醒冷头屏\0".encode_utf16().collect();
    let sleep_w: Vec<u16> = "休眠息屏\0".encode_utf16().collect();
    let exit_w: Vec<u16> = "退出 AIGO-RS\0".encode_utf16().collect();

    AppendMenuW(menu, MF_STRING, MENU_SHOW, show_w.as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_WAKE, wake_w.as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_SLEEP, sleep_w.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, exit_w.as_ptr());

    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);

    match cmd as usize {
        MENU_SHOW => restore_main_window(),
        MENU_WAKE => {
            if let Ok(g) = SESSION_CMD_TX.lock() {
                if let Some(ref tx) = *g {
                    let _ = tx.send(UiCommand::SetPower(true));
                }
            }
        }
        MENU_SLEEP => {
            if let Ok(g) = SESSION_CMD_TX.lock() {
                if let Some(ref tx) = *g {
                    let _ = tx.send(UiCommand::SetPower(false));
                }
            }
        }
        MENU_EXIT => request_force_quit(),
        _ => {}
    }
}

unsafe extern "system" fn session_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SHOW_MAIN_WINDOW => {
            restore_main_window();
            0
        }
        WM_TRAY_ICON => {
            let ev = (lparam as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                restore_main_window();
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_tray_context_menu(hwnd);
            }
            0
        }
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wparam != 0 {
                trigger_sync_suspend();
            }
            0
        }
        WM_WTSSESSION_CHANGE => {
            if matches!(wparam, WTS_SESSION_LOCK | WTS_SESSION_UNLOCK) {
                let locked = wparam == WTS_SESSION_LOCK;
                if SESSION_LOCKED.swap(locked, Ordering::SeqCst) != locked
                    && SESSION_SLEEP_ON_LOCK.load(Ordering::Relaxed)
                {
                    sync_session_power();
                }
            }
            0
        }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMSUSPEND {
                trigger_sync_suspend();
            } else if wparam == PBT_APMRESUMEAUTOMATIC || wparam == PBT_APMRESUMESUSPEND {
                resume_system();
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

/// Opens a native Windows Save dialog for exporting a theme JSON file.
pub fn pick_theme_save_file(default_dir: &std::path::Path, default_name: &str) -> Option<PathBuf> {
    let _ = std::fs::create_dir_all(default_dir);
    pick_file_dialog(
        true,
        "主题 JSON 文件 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0\0",
        "导出主题 JSON 文件\0",
        Some(default_dir),
        Some(default_name),
        Some("json"),
    )
}

/// Opens a native Windows Open dialog for importing a theme JSON file.
pub fn pick_theme_open_file(default_dir: &std::path::Path) -> Option<PathBuf> {
    pick_file_dialog(
        false,
        "主题 JSON 文件 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0\0",
        "导入主题 JSON 文件\0",
        Some(default_dir),
        None,
        Some("json"),
    )
}

/// Opens a native Windows file dialog for picking an image/GIF or video file (`comdlg32.dll`).
/// Safe to invoke on a dedicated helper thread so UI & rendering never block.
pub fn pick_media_file(video: bool) -> Option<PathBuf> {
    let filter = if video {
        "视频文件 (*.mp4;*.mov;*.mkv;*.avi;*.wmv;*.webm)\0*.mp4;*.mov;*.mkv;*.avi;*.wmv;*.webm\0所有文件 (*.*)\0*.*\0\0"
    } else {
        "图片 / GIF (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif\0所有文件 (*.*)\0*.*\0\0"
    };
    let title = if video {
        "选择要投放并自动循环播放的视频\0"
    } else {
        "选择要投放到冷头屏的图片或 GIF\0"
    };
    pick_file_dialog(false, filter, title, None, None, None)
}

fn pick_file_dialog(
    save_mode: bool,
    filter_str: &str,
    title_str: &str,
    initial_dir: Option<&std::path::Path>,
    default_name: Option<&str>,
    def_ext: Option<&str>,
) -> Option<PathBuf> {
    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: HWND,
        h_instance: *mut c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }
    type FnFileDialogW = unsafe extern "system" fn(*mut OpenFileNameW) -> BOOL;

    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let filter: Vec<u16> = filter_str.encode_utf16().collect();
    let title: Vec<u16> = title_str.encode_utf16().collect();
    let init_dir_w: Option<Vec<u16>> =
        initial_dir.map(|p| p.to_string_lossy().encode_utf16().chain(Some(0)).collect());
    let def_ext_w: Option<Vec<u16>> =
        def_ext.map(|e| e.encode_utf16().chain(Some(0)).collect());

    unsafe {
        let dll_w: Vec<u16> = "comdlg32.dll\0".encode_utf16().collect();
        let hmod = LoadLibraryW(dll_w.as_ptr());
        if hmod.is_null() {
            return None;
        }
        let sym = if save_mode {
            c"GetSaveFileNameW"
        } else {
            c"GetOpenFileNameW"
        };
        let Some(proc) = GetProcAddress(hmod, sym.as_ptr() as *const u8) else {
            return None;
        };
        let dlg_fn: FnFileDialogW = std::mem::transmute_copy(&proc);

        let mut file_buf = vec![0u16; 1024];
        if let Some(name) = default_name {
            let name_w: Vec<u16> = name.encode_utf16().collect();
            let copy_len = name_w.len().min(file_buf.len() - 1);
            file_buf[..copy_len].copy_from_slice(&name_w[..copy_len]);
        }
        let owner = MAIN_HWND.load(Ordering::Relaxed) as HWND;
        let mut ofn: OpenFileNameW = zeroed();
        ofn.l_struct_size = size_of::<OpenFileNameW>() as u32;
        ofn.hwnd_owner = if !owner.is_null() && IsWindow(owner) != 0 {
            owner
        } else {
            null_mut()
        };
        ofn.lpstr_filter = filter.as_ptr();
        ofn.n_filter_index = 1;
        ofn.lpstr_file = file_buf.as_mut_ptr();
        ofn.n_max_file = file_buf.len() as u32;
        ofn.lpstr_initial_dir = init_dir_w
            .as_ref()
            .map(|v| v.as_ptr())
            .unwrap_or(null());
        ofn.lpstr_title = title.as_ptr();
        ofn.lpstr_def_ext = def_ext_w
            .as_ref()
            .map(|v| v.as_ptr())
            .unwrap_or(null());
        ofn.flags = if save_mode {
            OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER
        } else {
            OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER
        };

        if dlg_fn(&mut ofn) != 0 {
            let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            if end > 0 {
                return Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])));
            }
        }
        None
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
