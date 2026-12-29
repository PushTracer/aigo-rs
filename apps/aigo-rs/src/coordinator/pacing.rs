//! Interruptible phase-locked waits shared by the renderer and the offline pacing probe.
use std::{sync::mpsc, time::Duration};

pub(super) fn wait<T>(
    rx: &mpsc::Receiver<T>,
    remaining: Duration,
) -> Result<T, mpsc::RecvTimeoutError> {
    rx.recv_timeout(remaining.min(Duration::from_millis(100)))
}

#[cfg(windows)]
pub(super) struct HighResTimer {
    module: windows_sys::Win32::Foundation::HMODULE,
    begin_fn: Option<unsafe extern "system" fn(u32) -> u32>,
    end_fn: Option<unsafe extern "system" fn(u32) -> u32>,
    active: bool,
}

#[cfg(windows)]
impl HighResTimer {
    pub(super) fn new() -> Self {
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        };
        let wide: Vec<u16> = "winmm.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: the DLL name is NUL-terminated. Only resolve the two documented
        // winmm timer exports, and keep the system library loaded until drop.
        unsafe {
            let h = LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if h.is_null() {
                return Self {
                    module: h,
                    begin_fn: None,
                    end_fn: None,
                    active: false,
                };
            }
            let begin_fn = GetProcAddress(h, c"timeBeginPeriod".as_ptr() as *const u8)
                .map(|p| std::mem::transmute_copy::<_, unsafe extern "system" fn(u32) -> u32>(&p));
            let end_fn = GetProcAddress(h, c"timeEndPeriod".as_ptr() as *const u8)
                .map(|p| std::mem::transmute_copy::<_, unsafe extern "system" fn(u32) -> u32>(&p));
            Self {
                module: h,
                begin_fn,
                end_fn,
                active: false,
            }
        }
    }

    pub(super) fn set_active(&mut self, want: bool) {
        if want == self.active {
            return;
        }
        let (Some(begin), Some(end)) = (self.begin_fn, self.end_fn) else {
            return;
        };
        // SAFETY: both functions are valid for this object's lifetime.
        let status = unsafe {
            if want {
                begin(1)
            } else {
                end(1)
            }
        };
        if status == 0 {
            self.active = want;
        }
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        self.set_active(false);
        if !self.module.is_null() {
            // SAFETY: this is the single reference acquired by LoadLibraryExW.
            unsafe {
                windows_sys::Win32::Foundation::FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(not(windows))]
pub(super) struct HighResTimer;

#[cfg(not(windows))]
impl HighResTimer {
    pub(super) fn new() -> Self {
        Self
    }
    pub(super) fn set_active(&mut self, _want: bool) {}
}
