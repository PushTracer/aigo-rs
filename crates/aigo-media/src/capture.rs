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
    rgb: Vec<u8>,
    mem_dc: HDC,
    bitmap: HBITMAP,
    bgra_buf: Vec<u8>,
}

// SAFETY: Exclusively owned GDI handles used on one render thread at a time.
unsafe impl Send for ScreenCapturer {}

impl ScreenCapturer {
    pub fn new(region: CaptureRegion) -> Result<Self, String> {
        let (w, h) = (region.width, region.height);
        if w == 0
            || h == 0
            || u64::from(w) * u64::from(h) > 33_177_600
            || region.x.checked_add_unsigned(w).is_none()
            || region.y.checked_add_unsigned(h).is_none()
        {
            return Err("invalid capture region".into());
        }
        let (w, h) = (w as i32, h as i32);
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
        // Release common DCs on the acquiring thread, even if ownership moves.
        unsafe {
            ReleaseDC(null_mut(), screen_dc);
        }
        if bitmap.is_null() {
            unsafe {
                DeleteDC(mem_dc);
            }
            return Err("CreateCompatibleBitmap failed".to_string());
        }

        Ok(Self {
            region,
            rgb: Vec::new(),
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
        self.capture_frame(target_w, target_h).map(<[u8]>::to_vec)
    }

    /// Borrowed until the next capture, avoiding a per-frame RGB allocation.
    pub fn capture_frame(&mut self, target_w: u32, target_h: u32) -> Result<&[u8], String> {
        let screen = unsafe { GetDC(null_mut()) };
        if screen.is_null() {
            return Err("GetDC(NULL) failed".into());
        }
        let result = self.read_from(screen, target_w, target_h);
        unsafe {
            ReleaseDC(null_mut(), screen);
        }
        result
    }

    fn read_from(&mut self, source: HDC, target_w: u32, target_h: u32) -> Result<&[u8], String> {
        if target_w == 0 || target_h == 0 || u64::from(target_w) * u64::from(target_h) > 33_177_600
        {
            return Err("invalid capture output size".into());
        }
        let src_w = self.region.width as i32;
        let src_h = self.region.height as i32;
        let old = unsafe { SelectObject(self.mem_dc, self.bitmap) };
        if old.is_null() {
            return Err("select capture bitmap failed".into());
        }

        let ok = unsafe {
            BitBlt(
                self.mem_dc,
                0,
                0,
                src_w,
                src_h,
                source,
                self.region.x,
                self.region.y,
                SRCCOPY,
            )
        };
        // GetDIBits and DeleteObject both require an unselected bitmap.
        if unsafe { SelectObject(self.mem_dc, old) }.is_null() {
            return Err("restoring capture bitmap failed".into());
        }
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
        if lines != src_h {
            return Err("GetDIBits failed".to_string());
        }

        downscale_bgra_to_rgb(
            &mut self.rgb,
            &self.bgra_buf,
            src_w as usize,
            src_h as usize,
            target_w as usize,
            target_h as usize,
        );
        Ok(&self.rgb)
    }
}

impl Drop for ScreenCapturer {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.mem_dc);
            DeleteObject(self.bitmap);
        }
    }
}

fn downscale_bgra_to_rgb(
    out: &mut Vec<u8>,
    src: &[u8],
    sw: usize,
    sh: usize,
    tw: usize,
    th: usize,
) {
    out.resize(tw * th * 3, 0);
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
}

#[test]
fn synthetic_gdi_frames_reuse_storage_without_reading_desktop() {
    use windows_sys::Win32::Graphics::Gdi::{PatBlt, SetPixelV, BLACKNESS};
    let region = CaptureRegion {
        x: 0,
        y: 0,
        width: 16,
        height: 16,
    };
    let src = ScreenCapturer::new(region).unwrap();
    let mut dst = ScreenCapturer::new(region).unwrap();
    // A fully initialized, private memory DC is the only BitBlt source.
    let old = unsafe { SelectObject(src.mem_dc, src.bitmap) };
    assert!(!old.is_null());
    assert_ne!(unsafe { PatBlt(src.mem_dc, 0, 0, 16, 16, BLACKNESS) }, 0);
    let mut first = None;
    for n in 0..100u32 {
        assert_ne!(unsafe { SetPixelV(src.mem_dc, 0, 0, 0x00332200 | n) }, 0);
        let frame = dst.read_from(src.mem_dc, 320, 320).unwrap();
        assert_eq!(frame.len(), 320 * 320 * 3);
        assert_eq!(frame[..3], [n as u8, 0x22, 0x33]);
        assert_eq!(frame[60..63], [0; 3]);
        assert_eq!(*first.get_or_insert(frame.as_ptr()), frame.as_ptr());
    }
    assert!(!unsafe { SelectObject(src.mem_dc, old) }.is_null());
}

#[test]
fn capture_region_budget_and_virtual_coordinates() {
    let mut region = CaptureRegion {
        x: -1920,
        y: -720,
        width: 1920,
        height: 720,
    };
    assert!(ScreenCapturer::new(region).is_ok());
    for (x, w, h) in [
        (0, 0, 320),
        (i32::MAX, 20, 20),
        (0, u32::MAX, u32::MAX),
        (0, 7680, 4321),
    ] {
        region.x = x;
        region.width = w;
        region.height = h;
        assert!(ScreenCapturer::new(region).is_err());
    }
}
