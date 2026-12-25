//! Win32 monitor enumeration and reusable GDI `BitBlt` region screen capturer.

use std::mem::{size_of, zeroed};
use std::ptr::null_mut;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{BOOL, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HMONITOR, MONITORINFOEXW, SRCCOPY,
};

/// Information about a connected display monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

/// Rectangular desktop region in virtual screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureRegion {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Default for CaptureRegion {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 640,
            height: 640,
        }
    }
}

/// Enumerates all active Windows display monitors.
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors: Vec<MonitorInfo> = Vec::new();
    unsafe extern "system" fn callback(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        let list = &mut *(data as *mut Vec<MonitorInfo>);
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(hmon, &mut info as *mut _ as *mut _) != 0 {
            let r = info.monitorInfo.rcMonitor;
            let name_len = info
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.szDevice.len());
            let name = String::from_utf16_lossy(&info.szDevice[..name_len]);
            list.push(MonitorInfo {
                index: list.len(),
                name,
                x: r.left,
                y: r.top,
                width: (r.right - r.left).max(1),
                height: (r.bottom - r.top).max(1),
                is_primary: (info.monitorInfo.dwFlags & 1) != 0,
            });
        }
        1
    }

    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null_mut(),
            Some(callback),
            &mut monitors as *mut _ as LPARAM,
        );
    }
    monitors
}

/// Reusable Win32 GDI screen capturer scaling any region cleanly into `target_w x target_h` RGB888.
pub struct ScreenCapturer {
    region: CaptureRegion,
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    bgra_buf: Vec<u8>,
}

// SAFETY: Exclusively owned GDI handles used on one render thread at a time.
unsafe impl Send for ScreenCapturer {}

impl ScreenCapturer {
    pub fn new(region: CaptureRegion) -> Result<Self, String> {
        let w = region.width.max(1) as i32;
        let h = region.height.max(1) as i32;
        let screen_dc = unsafe { GetDC(null_mut()) };
        if screen_dc.is_null() {
            return Err("GetDC(NULL) failed".to_string());
        }
        let mem_dc = unsafe { CreateCompatibleDC(screen_dc) };
        if mem_dc.is_null() {
            unsafe { ReleaseDC(null_mut(), screen_dc) };
            return Err("CreateCompatibleDC failed".to_string());
        }
        let bitmap = unsafe { CreateCompatibleBitmap(screen_dc, w, h) };
        if bitmap.is_null() {
            unsafe {
                DeleteDC(mem_dc);
                ReleaseDC(null_mut(), screen_dc);
            }
            return Err("CreateCompatibleBitmap failed".to_string());
        }
        unsafe { SelectObject(mem_dc, bitmap as *mut _) };

        Ok(Self {
            region,
            screen_dc,
            mem_dc,
            bitmap,
            bgra_buf: vec![0u8; (w * h * 4) as usize],
        })
    }

    pub fn region(&self) -> CaptureRegion {
        self.region
    }

    /// Captures the configured region and scales it to `target_w x target_h` RGB888.
    pub fn capture_rgb(&mut self, target_w: u32, target_h: u32) -> Result<Vec<u8>, String> {
        let src_w = self.region.width.max(1) as i32;
        let src_h = self.region.height.max(1) as i32;

        let ok = unsafe {
            BitBlt(
                self.mem_dc,
                0,
                0,
                src_w,
                src_h,
                self.screen_dc,
                self.region.x,
                self.region.y,
                SRCCOPY,
            )
        };
        if ok == 0 {
            return Err("BitBlt screen capture failed".to_string());
        }

        let mut bmi: BITMAPINFO = unsafe { zeroed() };
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = src_w;
        bmi.bmiHeader.biHeight = -src_h; // top-down DIB
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let lines = unsafe {
            GetDIBits(
                self.mem_dc,
                self.bitmap,
                0,
                src_h as u32,
                self.bgra_buf.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        if lines == 0 {
            return Err("GetDIBits failed".to_string());
        }

        Ok(downscale_bgra_to_rgb(
            &self.bgra_buf,
            src_w as usize,
            src_h as usize,
            target_w.max(1) as usize,
            target_h.max(1) as usize,
        ))
    }
}

impl Drop for ScreenCapturer {
    fn drop(&mut self) {
        unsafe {
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap as *mut _);
            }
            if !self.mem_dc.is_null() {
                DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.is_null() {
                ReleaseDC(null_mut(), self.screen_dc);
            }
        }
    }
}

fn downscale_bgra_to_rgb(
    src: &[u8],
    sw: usize,
    sh: usize,
    tw: usize,
    th: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; tw * th * 3];
    for ty in 0..th {
        let sy = (ty * sh) / th;
        for tx in 0..tw {
            let sx = (tx * sw) / tw;
            let si = (sy * sw + sx) * 4;
            let di = (ty * tw + tx) * 3;
            out[di] = src[si + 2]; // R
            out[di + 1] = src[si + 1]; // G
            out[di + 2] = src[si]; // B
        }
    }
    out
}
