//! Pure-Rust zero-dependency Windows Media Foundation auto-looping video decoder.
//!
//! Uses a process-wide `OnceLock` for Media Foundation DLLs & `MFStartup`, per-thread
//! `CoInitializeEx`, audio stream deselection, `MF_LOW_LATENCY`, aspect-preserving
//! downscaled RGB32 output (with automatic fallback), `IMF2DBuffer::Lock2D` exact
//! row pitch, `MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED` refresh, minimum display
//! aperture cropping, and `MF_MT_VIDEO_ROTATION` handling.

use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::Instant;

use crate::crop::{CropSetting, FitMode};

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

// Verified Media Foundation GUIDs
const GUID_NULL: GUID = GUID {
    data1: 0,
    data2: 0,
    data3: 0,
    data4: [0; 8],
};
const IID_IMF2DBUFFER: GUID = GUID {
    data1: 0x7dc9d5f9,
    data2: 0x9ed9,
    data3: 0x44ec,
    data4: [0x9b, 0xbf, 0x06, 0x00, 0xbb, 0x58, 0x9f, 0xbb],
};
const MF_MT_MAJOR_TYPE: GUID = GUID {
    data1: 0x48eba18e,
    data2: 0xf8c9,
    data3: 0x4687,
    data4: [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f],
};
const MF_MT_SUBTYPE: GUID = GUID {
    data1: 0xf7e34c9a,
    data2: 0x42e8,
    data3: 0x4714,
    data4: [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
};
const MF_MT_FRAME_SIZE: GUID = GUID {
    data1: 0x1652c33d,
    data2: 0xd6b2,
    data3: 0x4012,
    data4: [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
};
const MF_MT_DEFAULT_STRIDE: GUID = GUID {
    data1: 0x644b4e48,
    data2: 0x1e02,
    data3: 0x4516,
    data4: [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6],
};
const MF_MT_FRAME_RATE: GUID = GUID {
    data1: 0xc459a2e8,
    data2: 0x3d2c,
    data3: 0x4e44,
    data4: [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0],
};
const MF_MT_MINIMUM_DISPLAY_APERTURE: GUID = GUID {
    data1: 0xd7388766,
    data2: 0x18fe,
    data3: 0x48c6,
    data4: [0xa1, 0x77, 0xee, 0x89, 0x48, 0x67, 0xc8, 0xc4],
};
const MF_MT_VIDEO_ROTATION: GUID = GUID {
    data1: 0xc380465d,
    data2: 0x2271,
    data3: 0x428c,
    data4: [0x9b, 0x83, 0xec, 0xea, 0x3b, 0x4a, 0x85, 0xc1],
};
const MF_MEDIA_TYPE_VIDEO: GUID = GUID {
    data1: 0x73646976,
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71],
};
const MF_VIDEO_FORMAT_RGB32: GUID = GUID {
    data1: 0x00000016,
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71],
};
const MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING: GUID = GUID {
    data1: 0xfb394f3d,
    data2: 0xccf1,
    data3: 0x42ee,
    data4: [0xbb, 0xb3, 0xf9, 0xb8, 0x45, 0xd5, 0x68, 0x1d],
};
const MF_LOW_LATENCY: GUID = GUID {
    data1: 0x9c27891a,
    data2: 0xed7a,
    data3: 0x40e1,
    data4: [0x88, 0xe8, 0xb2, 0x27, 0x27, 0xa0, 0x24, 0xee],
};

const MF_VERSION: u32 = 0x0002_0070;
const MFSTARTUP_LITE: u32 = 1;
const MF_SOURCE_READER_ALL_STREAMS: u32 = 0xFFFF_FFFE;
const MF_SOURCE_READER_FIRST_VIDEO_STREAM: u32 = 0xFFFF_FFFC;
const MF_SOURCE_READERF_ENDOFSTREAM: u32 = 0x0000_0002;
const MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED: u32 = 0x0000_0010;
const MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED: u32 = 0x0000_0020;
const COINIT_MULTITHREADED: u32 = 0;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106u32 as i32;
const VT_I8: u16 = 20;

// COM vtable slots (IUnknown = 0..=2)
const SLOT_QUERY_INTERFACE: usize = 0;
const SLOT_RELEASE: usize = 2;

// IMFAttributes (inherits IUnknown, 3..=32)
const ATTR_GET_UINT32: usize = 7;
const ATTR_GET_UINT64: usize = 8;
const ATTR_GET_BLOB: usize = 15;
const ATTR_SET_UINT32: usize = 21;
const ATTR_SET_UINT64: usize = 22;
const ATTR_SET_GUID: usize = 24;

// IMFSample (inherits IMFAttributes, 33..=46)
const SAMPLE_GET_BUFFER_COUNT: usize = 39;
const SAMPLE_GET_BUFFER_BY_INDEX: usize = 40;
const SAMPLE_CONVERT_TO_CONTIGUOUS_BUFFER: usize = 41;
#[cfg(test)]
const SAMPLE_ADD_BUFFER: usize = 42;

// IMFMediaBuffer (inherits IUnknown, 3..=7)
const BUF_LOCK: usize = 3;
const BUF_UNLOCK: usize = 4;
#[cfg(test)]
const BUF_SET_CURRENT_LENGTH: usize = 6;

// IMF2DBuffer (inherits IUnknown, 3..=11)
const BUF2D_LOCK_2D: usize = 3;
const BUF2D_UNLOCK_2D: usize = 4;

// IMFSourceReader (inherits IUnknown, 3..=11)
const READER_SET_STREAM_SELECTION: usize = 4;
const READER_GET_CURRENT_MEDIA_TYPE: usize = 6;
const READER_SET_CURRENT_MEDIA_TYPE: usize = 7;
const READER_SET_CURRENT_POSITION: usize = 8;
const READER_READ_SAMPLE: usize = 9;

#[repr(C)]
struct PropVariantI8 {
    vt: u16,
    reserved1: u16,
    reserved2: u16,
    reserved3: u16,
    val: i64,
    pad: u64,
}

type FnCoInitializeEx = unsafe extern "system" fn(*const c_void, u32) -> i32;
type FnMFStartup = unsafe extern "system" fn(u32, u32) -> i32;
type FnMFCreateAttributes = unsafe extern "system" fn(*mut *mut c_void, u32) -> i32;
type FnMFCreateMediaType = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type FnMFCreateSourceReaderFromURL =
    unsafe extern "system" fn(*const u16, *mut c_void, *mut *mut c_void) -> i32;

#[cfg(test)]
type FnMFCreateSample = unsafe extern "system" fn(*mut *mut c_void) -> i32;
#[cfg(test)]
type FnMFCreateMemoryBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> i32;
#[cfg(test)]
type FnMFCreate2DMediaBuffer = unsafe extern "system" fn(u32, u32, u32, i32, *mut *mut c_void) -> i32;

struct MfRuntime {
    fn_co_init: FnCoInitializeEx,
    #[cfg(test)]
    mfplat: HMODULE,
    fn_create_attributes: FnMFCreateAttributes,
    fn_create_media_type: FnMFCreateMediaType,
    fn_create_reader_url: FnMFCreateSourceReaderFromURL,
}

// SAFETY: Function pointers loaded from Windows system DLLs are valid for the process lifetime.
unsafe impl Send for MfRuntime {}
unsafe impl Sync for MfRuntime {}

fn mf_runtime() -> Result<&'static MfRuntime, String> {
    static RUNTIME: OnceLock<Result<MfRuntime, String>> = OnceLock::new();
    let res = RUNTIME.get_or_init(|| unsafe {
        let ole32 = load_dll("ole32.dll")?;
        let mfplat = load_dll("mfplat.dll")?;
        let mfreadwrite = load_dll("mfreadwrite.dll")?;

        let fn_co_init: FnCoInitializeEx = load_sym(ole32, c"CoInitializeEx")?;
        let hr_co = fn_co_init(null(), COINIT_MULTITHREADED);
        if hr_co < 0 && hr_co != RPC_E_CHANGED_MODE {
            return Err(format!("CoInitializeEx failed: 0x{:08X}", hr_co as u32));
        }

        let fn_mf_startup: FnMFStartup = load_sym(mfplat, c"MFStartup")?;
        let hr_mf = fn_mf_startup(MF_VERSION, MFSTARTUP_LITE);
        if hr_mf < 0 {
            return Err(format!("MFStartup failed: 0x{:08X}", hr_mf as u32));
        }

        Ok(MfRuntime {
            fn_co_init,
            #[cfg(test)]
            mfplat,
            fn_create_attributes: load_sym(mfplat, c"MFCreateAttributes")?,
            fn_create_media_type: load_sym(mfplat, c"MFCreateMediaType")?,
            fn_create_reader_url: load_sym(mfreadwrite, c"MFCreateSourceReaderFromURL")?,
        })
    });
    res.as_ref().map_err(Clone::clone)
}

fn ensure_thread_com(rt: &MfRuntime) -> Result<(), String> {
    let hr = unsafe { (rt.fn_co_init)(null(), COINIT_MULTITHREADED) };
    if hr < 0 && hr != RPC_E_CHANGED_MODE {
        Err(format!("CoInitializeEx failed: 0x{:08X}", hr as u32))
    } else {
        Ok(())
    }
}

struct ComPtr(*mut c_void);

impl ComPtr {
    #[inline]
    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    vtbl_fn(self.0, SLOT_RELEASE);
                let _ = release(self.0);
            }
            self.0 = null_mut();
        }
    }
}

#[derive(Clone, Copy)]
struct VideoFormatInfo {
    src_w: u32,
    src_h: u32,
    stride: i32,
    vis_x: u32,
    vis_y: u32,
    vis_w: u32,
    vis_h: u32,
    rotation_ccw: u16,
    fps: u8,
}

/// Streaming auto-looping video player backed by native Windows Media Foundation.
pub struct LoopingVideoPlayer {
    reader: ComPtr,
    fmt: VideoFormatInfo,
    init_vis_w: u32,
    init_vis_h: u32,
    crop: CropSetting,
    target_w: u32,
    target_h: u32,
    playback_start: Instant,
    first_pts_100ns: Option<i64>,
    last_pts_100ns: i64,
    crop_dirty: bool,
    rgb_buf: Vec<u8>,
    has_frame: bool,
}

// SAFETY: Used exclusively inside the single `aigo-render` worker thread.
unsafe impl Send for LoopingVideoPlayer {}

impl LoopingVideoPlayer {
    /// Opens a local video file (MP4/MOV/MKV/AVI/WMV/WebM) for seamless looping RGB888 output.
    pub fn open(path: &Path, target_w: u32, target_h: u32) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("video file not found: {}", path.display()));
        }
        let target_w = target_w.max(1);
        let target_h = target_h.max(1);
        let rt = mf_runtime()?;
        ensure_thread_com(rt)?;

        let mut attrs_raw: *mut c_void = null_mut();
        let hr = unsafe { (rt.fn_create_attributes)(&mut attrs_raw, 2) };
        if hr < 0 || attrs_raw.is_null() {
            return Err(format!("MFCreateAttributes failed: 0x{:08X}", hr as u32));
        }
        let attrs = ComPtr(attrs_raw);
        unsafe {
            let hr1 = attr_set_u32(attrs.raw(), &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
            if hr1 < 0 {
                return Err(format!(
                    "SetUINT32(ENABLE_VIDEO_PROCESSING) failed: 0x{:08X}",
                    hr1 as u32
                ));
            }
            // Hint low-latency decoding to minimize reorder buffer memory on 1080p/4K videos.
            let _ = attr_set_u32(attrs.raw(), &MF_LOW_LATENCY, 1);
        }

        let wide_path: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut reader_raw: *mut c_void = null_mut();
        let hr = unsafe {
            (rt.fn_create_reader_url)(wide_path.as_ptr(), attrs.raw(), &mut reader_raw)
        };
        if hr < 0 || reader_raw.is_null() {
            return Err(format!(
                "MFCreateSourceReaderFromURL failed (0x{:08X}) for {}",
                hr as u32,
                path.display()
            ));
        }
        let reader = ComPtr(reader_raw);

        // Deselect audio/subtitle streams so we neither decode nor buffer them.
        unsafe {
            let _ = reader_set_stream_selection(reader.raw(), MF_SOURCE_READER_ALL_STREAMS, 0);
            let hr_sel =
                reader_set_stream_selection(reader.raw(), MF_SOURCE_READER_FIRST_VIDEO_STREAM, 1);
            if hr_sel < 0 {
                return Err(format!(
                    "SetStreamSelection(video) failed: 0x{:08X}",
                    hr_sel as u32
                ));
            }
        }

        // Inspect native frame size to compute an aspect-preserving small output size if possible.
        let native_size = read_media_frame_size(&reader);
        let desired_size = native_size.and_then(|(nw, nh)| {
            let short = nw.min(nh);
            let target_edge = target_w.max(target_h).max(16);
            if short <= target_edge {
                return None;
            }
            let scale = target_edge as f64 / short as f64;
            let dw = ((nw as f64 * scale).round() as u32).max(16) & !1;
            let dh = ((nh as f64 * scale).round() as u32).max(16) & !1;
            Some((dw, dh))
        });

        // Try downscaled RGB32 first (dramatically reduces RAM on 1080p/4K), fallback to native RGB32.
        let configured = if let Some((dw, dh)) = desired_size {
            try_set_rgb32_output(rt, &reader, Some((dw, dh))).is_ok()
        } else {
            false
        };
        if !configured {
            try_set_rgb32_output(rt, &reader, None)?;
        }

        let (init_vis_w, init_vis_h) = native_size.unwrap_or((0, 0));
        let fmt = query_format_info(&reader, init_vis_w, init_vis_h)?;

        let mut player = Self {
            reader,
            fmt,
            init_vis_w,
            init_vis_h,
            crop: CropSetting::default(),
            target_w,
            target_h,
            playback_start: Instant::now(),
            first_pts_100ns: None,
            last_pts_100ns: 0,
            crop_dirty: false,
            rgb_buf: vec![0u8; (target_w * target_h * 3) as usize],
            has_frame: false,
        };
        player.decode_to_target_pts(0, true)?;
        Ok(player)
    }

    pub fn set_crop(&mut self, crop: CropSetting) {
        self.crop = crop;
        self.crop_dirty = true;
    }

    pub fn crop(&self) -> CropSetting {
        self.crop.clone()
    }

    pub fn target_fps(&self) -> u8 {
        self.fmt.fps
    }

    pub fn source_size(&self) -> (u32, u32) {
        (self.fmt.src_w, self.fmt.src_h)
    }

    /// Returns the current decoded RGB888 frame, synced to real-time wall-clock PTS and auto-looping seamlessly on EOF.
    pub fn next_frame(&mut self) -> Result<&[u8], String> {
        if !self.has_frame {
            self.decode_to_target_pts(0, true)?;
            self.crop_dirty = false;
            return Ok(&self.rgb_buf);
        }
        let elapsed_100ns = (self.playback_start.elapsed().as_nanos() / 100) as i64;
        if !self.crop_dirty {
            if let Some(first_pts) = self.first_pts_100ns {
                let cur_rel = self.last_pts_100ns.saturating_sub(first_pts);
                // Current frame is still >5 ms ahead of real-time wall clock; reuse it to prevent fast-forward.
                if cur_rel > elapsed_100ns + 50_000 {
                    return Ok(&self.rgb_buf);
                }
            }
        }
        self.decode_to_target_pts(elapsed_100ns, false)?;
        self.crop_dirty = false;
        Ok(&self.rgb_buf)
    }

    fn refresh_media_type(&mut self) {
        if let Ok(info) = query_format_info(&self.reader, self.init_vis_w, self.init_vis_h) {
            self.fmt = info;
        }
    }

    fn decode_to_target_pts(&mut self, target_elapsed_100ns: i64, first: bool) -> Result<(), String> {
        const MAX_SKIP: usize = 8;
        let mut looped_once = false;
        let mut prev_ts = self.last_pts_100ns;
        let mut best_sample: Option<(ComPtr, i64)> = None;

        for _attempt in 0..MAX_SKIP {
            let mut stream_idx = 0u32;
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample_raw: *mut c_void = null_mut();
            let hr = unsafe {
                reader_read_sample(
                    self.reader.raw(),
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM,
                    0,
                    &mut stream_idx,
                    &mut flags,
                    &mut timestamp,
                    &mut sample_raw,
                )
            };
            if hr < 0 {
                return Err(format!("ReadSample failed: 0x{:08X}", hr as u32));
            }

            // CRITICAL: H.264 macroblock decoders emit NATIVEMEDIATYPECHANGED (0x20) on frame 0
            // when switching e.g. 1080x1080 (stride 4320) -> 1088x1088 (stride 4352)!
            if !self.has_frame
                || (flags
                    & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED
                        | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED))
                    != 0
            {
                self.refresh_media_type();
            }

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0 {
                if !sample_raw.is_null() {
                    let _ = ComPtr(sample_raw);
                }
                if !looped_once {
                    looped_once = true;
                    let hr_seek = unsafe { reader_seek_zero(self.reader.raw()) };
                    if hr_seek < 0 {
                        return Err(format!("loop seek failed: 0x{:08X}", hr_seek as u32));
                    }
                    self.playback_start = Instant::now();
                    self.first_pts_100ns = None;
                    self.last_pts_100ns = 0;
                    prev_ts = 0;
                    best_sample = None;
                    continue;
                }
                break;
            }

            if sample_raw.is_null() {
                continue;
            }

            let sample = ComPtr(sample_raw);
            if self.first_pts_100ns.is_none() {
                self.first_pts_100ns = Some(timestamp);
                self.playback_start = Instant::now();
                best_sample = Some((sample, timestamp));
                break;
            }

            let rel_pts = timestamp.saturating_sub(self.first_pts_100ns.unwrap_or(0));
            best_sample = Some((sample, timestamp));

            if first
                || rel_pts >= target_elapsed_100ns.saturating_sub(50_000)
                || timestamp == prev_ts
            {
                break;
            }
            prev_ts = timestamp;
        }

        let Some((sample, ts)) = best_sample else {
            return if first && !self.has_frame {
                Err("video stream did not deliver an initial frame".to_string())
            } else {
                Ok(())
            };
        };

        let buf = acquire_sample_buffer(&sample)?;

        // Preferred path: IMF2DBuffer::Lock2D returns exact top-row pointer & exact signed pitch!
        let mut buf2d_raw: *mut c_void = null_mut();
        let qi_hr = unsafe { query_interface(buf.raw(), &IID_IMF2DBUFFER, &mut buf2d_raw) };
        if qi_hr >= 0 && !buf2d_raw.is_null() {
            let buf2d = ComPtr(buf2d_raw);
            let mut scanline0: *mut u8 = null_mut();
            let mut pitch: i32 = 0;
            let hr_lock = unsafe { buf2d_lock_2d(buf2d.raw(), &mut scanline0, &mut pitch) };
            if hr_lock >= 0 && !scanline0.is_null() && pitch != 0 {
                unsafe {
                    convert_rgb32_2d_cropped_rgb24(
                        scanline0,
                        pitch,
                        self.fmt.vis_x,
                        self.fmt.vis_y,
                        self.fmt.vis_w,
                        self.fmt.vis_h,
                        self.fmt.rotation_ccw,
                        &self.crop,
                        &mut self.rgb_buf,
                        self.target_w,
                        self.target_h,
                    );
                    let _ = buf2d_unlock_2d(buf2d.raw());
                }
                self.last_pts_100ns = ts;
                self.has_frame = true;
                return Ok(());
            }
        }

        // Fallback path: contiguous 1D IMFMediaBuffer::Lock with verified row stride.
        let mut data_ptr: *mut u8 = null_mut();
        let mut max_len = 0u32;
        let mut cur_len = 0u32;
        let hr_lock =
            unsafe { buffer_lock(buf.raw(), &mut data_ptr, &mut max_len, &mut cur_len) };
        if hr_lock < 0 || data_ptr.is_null() {
            return Err(format!("IMFMediaBuffer::Lock failed: 0x{:08X}", hr_lock as u32));
        }

        let src_w = self.fmt.src_w as usize;
        let src_h = self.fmt.src_h as usize;
        let min_row_bytes = src_w * 4;
        let cur_usize = cur_len as usize;
        let meta_abs = self.fmt.stride.unsigned_abs() as usize;
        let abs_stride = if src_h > 0
            && cur_usize >= src_h * min_row_bytes
            && cur_usize % src_h == 0
            && (meta_abs < min_row_bytes || cur_usize / src_h != meta_abs)
        {
            cur_usize / src_h
        } else if meta_abs >= min_row_bytes {
            meta_abs
        } else {
            min_row_bytes
        };

        if src_h > 0 && cur_usize >= abs_stride * (src_h - 1) + min_row_bytes {
            let (scanline0, pitch) = if self.fmt.stride < 0 {
                // Bottom-up DIB: row 0 (visual top) lives at the last row in memory.
                unsafe {
                    (
                        data_ptr.add((src_h - 1) * abs_stride),
                        -(abs_stride as i32),
                    )
                }
            } else {
                (data_ptr, abs_stride as i32)
            };
            unsafe {
                convert_rgb32_2d_cropped_rgb24(
                    scanline0,
                    pitch,
                    self.fmt.vis_x,
                    self.fmt.vis_y,
                    self.fmt.vis_w,
                    self.fmt.vis_h,
                    self.fmt.rotation_ccw,
                    &self.crop,
                    &mut self.rgb_buf,
                    self.target_w,
                    self.target_h,
                );
            }
        }
        unsafe {
            let _ = buffer_unlock(buf.raw());
        }

        self.last_pts_100ns = ts;
        self.has_frame = true;
        Ok(())
    }
}

fn acquire_sample_buffer(sample: &ComPtr) -> Result<ComPtr, String> {
    let mut count = 0u32;
    let hr_cnt = unsafe { sample_get_buffer_count(sample.raw(), &mut count) };
    if hr_cnt >= 0 && count == 1 {
        let mut buf_raw: *mut c_void = null_mut();
        let hr_get = unsafe { sample_get_buffer_by_index(sample.raw(), 0, &mut buf_raw) };
        if hr_get >= 0 && !buf_raw.is_null() {
            return Ok(ComPtr(buf_raw));
        }
    }
    let mut buf_raw: *mut c_void = null_mut();
    let hr_buf = unsafe { sample_convert_to_contiguous(sample.raw(), &mut buf_raw) };
    if hr_buf < 0 || buf_raw.is_null() {
        return Err(format!(
            "ConvertToContiguousBuffer failed: 0x{:08X}",
            hr_buf as u32
        ));
    }
    Ok(ComPtr(buf_raw))
}

fn try_set_rgb32_output(
    rt: &MfRuntime,
    reader: &ComPtr,
    frame_size: Option<(u32, u32)>,
) -> Result<(), String> {
    let mut out_type_raw: *mut c_void = null_mut();
    let hr = unsafe { (rt.fn_create_media_type)(&mut out_type_raw) };
    if hr < 0 || out_type_raw.is_null() {
        return Err(format!("MFCreateMediaType failed: 0x{:08X}", hr as u32));
    }
    let out_type = ComPtr(out_type_raw);
    unsafe {
        let hr1 = attr_set_guid(out_type.raw(), &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO);
        let hr2 = attr_set_guid(out_type.raw(), &MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_RGB32);
        if hr1 < 0 || hr2 < 0 {
            return Err("failed to configure RGB32 media type".to_string());
        }
        if let Some((w, h)) = frame_size {
            let packed = ((w as u64) << 32) | (h as u64);
            let _ = attr_set_u64(out_type.raw(), &MF_MT_FRAME_SIZE, packed);
        }
        let hr3 = reader_set_current_media_type(
            reader.raw(),
            MF_SOURCE_READER_FIRST_VIDEO_STREAM,
            out_type.raw(),
        );
        if hr3 < 0 {
            return Err(format!(
                "SetCurrentMediaType(RGB32) failed: 0x{:08X}",
                hr3 as u32
            ));
        }
    }
    Ok(())
}

fn read_media_frame_size(reader: &ComPtr) -> Option<(u32, u32)> {
    let mut cur_type_raw: *mut c_void = null_mut();
    let hr = unsafe {
        reader_get_current_media_type(
            reader.raw(),
            MF_SOURCE_READER_FIRST_VIDEO_STREAM,
            &mut cur_type_raw,
        )
    };
    if hr < 0 || cur_type_raw.is_null() {
        return None;
    }
    let cur_type = ComPtr(cur_type_raw);
    let mut packed = 0u64;
    if unsafe { attr_get_u64(cur_type.raw(), &MF_MT_FRAME_SIZE, &mut packed) } >= 0 && packed != 0 {
        let w = (packed >> 32) as u32;
        let h = (packed & 0xFFFF_FFFF) as u32;
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

fn query_format_info(
    reader: &ComPtr,
    init_vis_w: u32,
    init_vis_h: u32,
) -> Result<VideoFormatInfo, String> {
    let mut cur_type_raw: *mut c_void = null_mut();
    let hr = unsafe {
        reader_get_current_media_type(
            reader.raw(),
            MF_SOURCE_READER_FIRST_VIDEO_STREAM,
            &mut cur_type_raw,
        )
    };
    if hr < 0 || cur_type_raw.is_null() {
        return Err(format!("GetCurrentMediaType failed: 0x{:08X}", hr as u32));
    }
    let cur_type = ComPtr(cur_type_raw);

    let mut packed_size = 0u64;
    let hr = unsafe { attr_get_u64(cur_type.raw(), &MF_MT_FRAME_SIZE, &mut packed_size) };
    if hr < 0 || packed_size == 0 {
        return Err("failed to query video frame size".to_string());
    }
    let src_w = (packed_size >> 32) as u32;
    let src_h = (packed_size & 0xFFFF_FFFF) as u32;
    if src_w == 0 || src_h == 0 {
        return Err(format!("invalid video dimensions {src_w}x{src_h}"));
    }

    let mut stride_u32 = 0u32;
    let stride = if unsafe {
        attr_get_u32(cur_type.raw(), &MF_MT_DEFAULT_STRIDE, &mut stride_u32)
    } >= 0
        && stride_u32 != 0
    {
        stride_u32 as i32
    } else {
        (src_w * 4) as i32
    };

    // Parse optional 16-byte MFVideoArea for minimum display aperture.
    let mut vis_x = 0u32;
    let mut vis_y = 0u32;
    let mut vis_w = if init_vis_w > 0 && init_vis_w <= src_w {
        init_vis_w
    } else {
        src_w
    };
    let mut vis_h = if init_vis_h > 0 && init_vis_h <= src_h {
        init_vis_h
    } else {
        src_h
    };
    let mut area_blob = [0u8; 16];
    let mut blob_size = 0u32;
    if unsafe {
        attr_get_blob(
            cur_type.raw(),
            &MF_MT_MINIMUM_DISPLAY_APERTURE,
            area_blob.as_mut_ptr(),
            16,
            &mut blob_size,
        )
    } >= 0
        && blob_size == 16
    {
        // MFVideoArea: OffsetX (MFOffset: fract u16, value i16), OffsetY, Area (SIZE: cx i32, cy i32)
        let ox = i16::from_le_bytes([area_blob[2], area_blob[3]]).max(0) as u32;
        let oy = i16::from_le_bytes([area_blob[6], area_blob[7]]).max(0) as u32;
        let aw = i32::from_le_bytes([area_blob[8], area_blob[9], area_blob[10], area_blob[11]]);
        let ah = i32::from_le_bytes([area_blob[12], area_blob[13], area_blob[14], area_blob[15]]);
        if aw > 0 && ah > 0 && ox + aw as u32 <= src_w && oy + ah as u32 <= src_h {
            vis_x = ox;
            vis_y = oy;
            vis_w = aw as u32;
            vis_h = ah as u32;
        }
    }

    let mut rot_u32 = 0u32;
    let rotation_ccw = if unsafe {
        attr_get_u32(cur_type.raw(), &MF_MT_VIDEO_ROTATION, &mut rot_u32)
    } >= 0
    {
        match rot_u32 % 360 {
            90 => 90,
            180 => 180,
            270 => 270,
            _ => 0,
        }
    } else {
        0
    };

    let mut packed_fps = 0u64;
    let fps = if unsafe { attr_get_u64(cur_type.raw(), &MF_MT_FRAME_RATE, &mut packed_fps) } >= 0 {
        let num = (packed_fps >> 32) as f64;
        let den = (packed_fps & 0xFFFF_FFFF) as f64;
        if num > 0.0 && den > 0.0 {
            (num / den).round().clamp(1.0, 60.0) as u8
        } else {
            24
        }
    } else {
        24
    };

    Ok(VideoFormatInfo {
        src_w,
        src_h,
        stride,
        vis_x,
        vis_y,
        vis_w,
        vis_h,
        rotation_ccw,
        fps,
    })
}

/// Maps a 2D BGRA/BGRX buffer `(scanline0, pitch)` (always top-row first; `pitch` may be
/// negative for bottom-up DIBs) into a tightly packed RGB888 destination buffer, honoring
/// visible aperture, decoder rotation metadata, and interactive `CropSetting` (fit/zoom/pan/rotate).
#[allow(clippy::too_many_arguments)]
unsafe fn convert_rgb32_2d_cropped_rgb24(
    scanline0: *const u8,
    pitch: i32,
    vis_x: u32,
    vis_y: u32,
    vis_w: u32,
    vis_h: u32,
    mf_rotation_ccw: u16,
    crop: &CropSetting,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
) {
    if vis_w == 0 || vis_h == 0 || dst_w == 0 || dst_h == 0 || pitch == 0 {
        return;
    }
    let pitch_isize = pitch as isize;
    // Convert user clockwise rotation into equivalent counter-clockwise degrees and combine.
    let user_ccw = (360 - (crop.rotation % 360)) % 360;
    let rot_ccw = (mf_rotation_ccw + user_ccw) % 360;
    let (disp_w, disp_h) = match rot_ccw {
        90 | 270 => (vis_h as f32, vis_w as f32),
        _ => (vis_w as f32, vis_h as f32),
    };

    let zoom = crop.zoom.clamp(0.5, 4.0);
    let dw = dst_w as f32;
    let dh = dst_h as f32;
    let (scale_x, scale_y) = match crop.fit {
        FitMode::Cover => {
            let s = (dw / disp_w).max(dh / disp_h) * zoom;
            (s, s)
        }
        FitMode::Contain => {
            let s = (dw / disp_w).min(dh / disp_h) * zoom;
            (s, s)
        }
        FitMode::Stretch => ((dw / disp_w) * zoom, (dh / disp_h) * zoom),
    };

    let pan_x = crop.offset_x * dw.max(disp_w * scale_x) * 0.35;
    let pan_y = crop.offset_y * dh.max(disp_h * scale_y) * 0.35;
    let max_vx = (vis_w - 1) as isize;
    let max_vy = (vis_h - 1) as isize;
    let half_dw = dw * 0.5 + pan_x;
    let half_dh = dh * 0.5 + pan_y;
    let half_vw = disp_w * 0.5;
    let half_vh = disp_h * 0.5;

    // Fast integer fixed-point path for the 99% common case (rot_ccw == 0).
    if rot_ccw == 0 {
        let mut x_lut: Vec<(isize, isize, u32, bool)> = Vec::with_capacity(dst_w as usize);
        let max_vx_f = max_vx as f32;
        let vis_x_isize = vis_x as isize;
        for dx in 0..dst_w {
            let ux = (dx as f32 + 0.5 - half_dw) / scale_x + half_vw - 0.5;
            if ux < -0.5 || ux > disp_w - 0.5 {
                x_lut.push((0, 0, 0, false));
                continue;
            }
            let fx = ux.clamp(0.0, max_vx_f);
            let x0 = fx.floor() as isize;
            let x1 = (x0 + 1).min(max_vx);
            let wx = ((fx - x0 as f32) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
            x_lut.push(((vis_x_isize + x0) * 4, (vis_x_isize + x1) * 4, wx, true));
        }

        let max_vy_f = max_vy as f32;
        let vis_y_isize = vis_y as isize;
        let dst_row_bytes = dst_w as usize * 3;
        for dy in 0..dst_h {
            let uy = (dy as f32 + 0.5 - half_dh) / scale_y + half_vh - 0.5;
            let dst_row = dy as usize * dst_row_bytes;
            if uy < -0.5 || uy > disp_h - 0.5 {
                dst[dst_row..dst_row + dst_row_bytes].fill(0);
                continue;
            }
            let fy = uy.clamp(0.0, max_vy_f);
            let y0 = fy.floor() as isize;
            let y1 = (y0 + 1).min(max_vy);
            let wy = ((fy - y0 as f32) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
            let inv_wy = 256 - wy;
            let row0 = scanline0.offset((vis_y_isize + y0) * pitch_isize);
            let row1 = scanline0.offset((vis_y_isize + y1) * pitch_isize);

            for (dx, &(ox0, ox1, wx, ok)) in x_lut.iter().enumerate() {
                let di = dst_row + dx * 3;
                if !ok {
                    dst[di] = 0;
                    dst[di + 1] = 0;
                    dst[di + 2] = 0;
                    continue;
                }
                let inv_wx = 256 - wx;
                let p00 = row0.offset(ox0);
                let p10 = row0.offset(ox1);
                let p01 = row1.offset(ox0);
                let p11 = row1.offset(ox1);

                let b = ((*p00 as u32 * inv_wx + *p10 as u32 * wx) * inv_wy
                    + (*p01 as u32 * inv_wx + *p11 as u32 * wx) * wy
                    + 32_768)
                    >> 16;
                let g = ((*p00.add(1) as u32 * inv_wx + *p10.add(1) as u32 * wx) * inv_wy
                    + (*p01.add(1) as u32 * inv_wx + *p11.add(1) as u32 * wx) * wy
                    + 32_768)
                    >> 16;
                let r = ((*p00.add(2) as u32 * inv_wx + *p10.add(2) as u32 * wx) * inv_wy
                    + (*p01.add(2) as u32 * inv_wx + *p11.add(2) as u32 * wx) * wy
                    + 32_768)
                    >> 16;

                dst[di] = r as u8;
                dst[di + 1] = g as u8;
                dst[di + 2] = b as u8;
            }
        }
        return;
    }

    for dy in 0..dst_h {
        let uy = (dy as f32 + 0.5 - half_dh) / scale_y + half_vh - 0.5;
        let dst_row = dy as usize * dst_w as usize * 3;
        for dx in 0..dst_w {
            let ux = (dx as f32 + 0.5 - half_dw) / scale_x + half_vw - 0.5;
            let di = dst_row + dx as usize * 3;
            if ux < -0.5 || ux > disp_w - 0.5 || uy < -0.5 || uy > disp_h - 0.5 {
                dst[di] = 0;
                dst[di + 1] = 0;
                dst[di + 2] = 0;
                continue;
            }
            let (fx, fy) = match rot_ccw {
                90 => (vis_w as f32 - 1.0 - uy, ux),
                180 => (vis_w as f32 - 1.0 - ux, vis_h as f32 - 1.0 - uy),
                270 => (uy, vis_h as f32 - 1.0 - ux),
                _ => (ux, uy),
            };
            let fx = fx.clamp(0.0, max_vx as f32);
            let fy = fy.clamp(0.0, max_vy as f32);
            let x0 = fx.floor() as isize;
            let y0 = fy.floor() as isize;
            let x1 = (x0 + 1).min(max_vx);
            let y1 = (y0 + 1).min(max_vy);
            let wx = fx - x0 as f32;
            let wy = fy - y0 as f32;
            let inv_wx = 1.0 - wx;
            let inv_wy = 1.0 - wy;

            let row0 = scanline0.offset((vis_y as isize + y0) * pitch_isize);
            let row1 = scanline0.offset((vis_y as isize + y1) * pitch_isize);
            let off_x0 = (vis_x as isize + x0) * 4;
            let off_x1 = (vis_x as isize + x1) * 4;

            let p00 = row0.offset(off_x0);
            let p10 = row0.offset(off_x1);
            let p01 = row1.offset(off_x0);
            let p11 = row1.offset(off_x1);

            let b_top = *p00 as f32 * inv_wx + *p10 as f32 * wx;
            let b_bot = *p01 as f32 * inv_wx + *p11 as f32 * wx;
            let g_top = *p00.add(1) as f32 * inv_wx + *p10.add(1) as f32 * wx;
            let g_bot = *p01.add(1) as f32 * inv_wx + *p11.add(1) as f32 * wx;
            let r_top = *p00.add(2) as f32 * inv_wx + *p10.add(2) as f32 * wx;
            let r_bot = *p01.add(2) as f32 * inv_wx + *p11.add(2) as f32 * wx;

            dst[di] = (r_top * inv_wy + r_bot * wy).round() as u8;
            dst[di + 1] = (g_top * inv_wy + g_bot * wy).round() as u8;
            dst[di + 2] = (b_top * inv_wy + b_bot * wy).round() as u8;
        }
    }
}

unsafe fn vtbl_fn<T: Copy>(obj: *mut c_void, slot: usize) -> T {
    let vtbl = *(obj as *const *const *const c_void);
    let fp = *vtbl.add(slot);
    std::mem::transmute_copy::<*const c_void, T>(&fp)
}

unsafe fn query_interface(obj: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, SLOT_QUERY_INTERFACE);
    f(obj, iid, out)
}

unsafe fn attr_get_u32(obj: *mut c_void, key: *const GUID, out: *mut u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut u32) -> i32 =
        vtbl_fn(obj, ATTR_GET_UINT32);
    f(obj, key, out)
}

unsafe fn attr_get_u64(obj: *mut c_void, key: *const GUID, out: *mut u64) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut u64) -> i32 =
        vtbl_fn(obj, ATTR_GET_UINT64);
    f(obj, key, out)
}

unsafe fn attr_get_blob(
    obj: *mut c_void,
    key: *const GUID,
    buf: *mut u8,
    buf_len: u32,
    out_len: *mut u32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut u8, u32, *mut u32) -> i32 =
        vtbl_fn(obj, ATTR_GET_BLOB);
    f(obj, key, buf, buf_len, out_len)
}

unsafe fn attr_set_u32(obj: *mut c_void, key: *const GUID, val: u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, u32) -> i32 =
        vtbl_fn(obj, ATTR_SET_UINT32);
    f(obj, key, val)
}

unsafe fn attr_set_u64(obj: *mut c_void, key: *const GUID, val: u64) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, u64) -> i32 =
        vtbl_fn(obj, ATTR_SET_UINT64);
    f(obj, key, val)
}

unsafe fn attr_set_guid(obj: *mut c_void, key: *const GUID, val: *const GUID) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *const GUID) -> i32 =
        vtbl_fn(obj, ATTR_SET_GUID);
    f(obj, key, val)
}

unsafe fn sample_get_buffer_count(obj: *mut c_void, out: *mut u32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
        vtbl_fn(obj, SAMPLE_GET_BUFFER_COUNT);
    f(obj, out)
}

unsafe fn sample_get_buffer_by_index(
    obj: *mut c_void,
    index: u32,
    out: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, SAMPLE_GET_BUFFER_BY_INDEX);
    f(obj, index, out)
}

unsafe fn sample_convert_to_contiguous(obj: *mut c_void, out: *mut *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, SAMPLE_CONVERT_TO_CONTIGUOUS_BUFFER);
    f(obj, out)
}

unsafe fn buffer_lock(
    obj: *mut c_void,
    ptr: *mut *mut u8,
    max_len: *mut u32,
    cur_len: *mut u32,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> i32 =
        vtbl_fn(obj, BUF_LOCK);
    f(obj, ptr, max_len, cur_len)
}

unsafe fn buffer_unlock(obj: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = vtbl_fn(obj, BUF_UNLOCK);
    f(obj)
}

unsafe fn buf2d_lock_2d(obj: *mut c_void, scanline0: *mut *mut u8, pitch: *mut i32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut i32) -> i32 =
        vtbl_fn(obj, BUF2D_LOCK_2D);
    f(obj, scanline0, pitch)
}

unsafe fn buf2d_unlock_2d(obj: *mut c_void) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = vtbl_fn(obj, BUF2D_UNLOCK_2D);
    f(obj)
}

unsafe fn reader_set_stream_selection(obj: *mut c_void, stream: u32, selected: i32) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, i32) -> i32 =
        vtbl_fn(obj, READER_SET_STREAM_SELECTION);
    f(obj, stream, selected)
}

unsafe fn reader_get_current_media_type(
    obj: *mut c_void,
    stream: u32,
    out: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 =
        vtbl_fn(obj, READER_GET_CURRENT_MEDIA_TYPE);
    f(obj, stream, out)
}

unsafe fn reader_set_current_media_type(
    obj: *mut c_void,
    stream: u32,
    media_type: *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut c_void) -> i32 =
        vtbl_fn(obj, READER_SET_CURRENT_MEDIA_TYPE);
    f(obj, stream, null_mut(), media_type)
}

unsafe fn reader_seek_zero(obj: *mut c_void) -> i32 {
    let pv = PropVariantI8 {
        vt: VT_I8,
        reserved1: 0,
        reserved2: 0,
        reserved3: 0,
        val: 0,
        pad: 0,
    };
    let f: unsafe extern "system" fn(*mut c_void, *const GUID, *const PropVariantI8) -> i32 =
        vtbl_fn(obj, READER_SET_CURRENT_POSITION);
    f(obj, &GUID_NULL, &pv)
}

unsafe fn reader_read_sample(
    obj: *mut c_void,
    stream: u32,
    ctrl_flags: u32,
    actual_stream: *mut u32,
    stream_flags: *mut u32,
    timestamp: *mut i64,
    sample: *mut *mut c_void,
) -> i32 {
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        *mut u32,
        *mut u32,
        *mut i64,
        *mut *mut c_void,
    ) -> i32 = vtbl_fn(obj, READER_READ_SAMPLE);
    f(
        obj,
        stream,
        ctrl_flags,
        actual_stream,
        stream_flags,
        timestamp,
        sample,
    )
}

unsafe fn load_dll(name: &str) -> Result<HMODULE, String> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let h = LoadLibraryW(wide.as_ptr());
    if h.is_null() {
        Err(format!("failed to load {name}"))
    } else {
        Ok(h)
    }
}

unsafe fn load_sym<T: Copy>(h: HMODULE, sym: &std::ffi::CStr) -> Result<T, String> {
    let proc = GetProcAddress(h, sym.as_ptr() as *const u8)
        .ok_or_else(|| format!("missing export {:?}", sym))?;
    Ok(std::mem::transmute_copy::<_, T>(&proc))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mf_com_vtable_and_2d_buffer_lock() {
        let rt = mf_runtime().expect("Media Foundation available on Windows");
        ensure_thread_com(rt).unwrap();

        // IMFAttributes / IMFMediaType
        let mut mt_raw: *mut c_void = null_mut();
        assert!(unsafe { (rt.fn_create_media_type)(&mut mt_raw) } >= 0);
        let mt = ComPtr(mt_raw);
        assert!(unsafe { attr_set_guid(mt.raw(), &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO) } >= 0);
        assert!(unsafe { attr_set_u32(mt.raw(), &MF_MT_DEFAULT_STRIDE, 1280) } >= 0);
        let mut got = 0u32;
        assert!(unsafe { attr_get_u32(mt.raw(), &MF_MT_DEFAULT_STRIDE, &mut got) } >= 0);
        assert_eq!(got, 1280);

        // IMFSample + IMFMediaBuffer
        let fn_create_sample: FnMFCreateSample =
            unsafe { load_sym(rt.mfplat, c"MFCreateSample") }.expect("MFCreateSample");
        let fn_create_buf: FnMFCreateMemoryBuffer =
            unsafe { load_sym(rt.mfplat, c"MFCreateMemoryBuffer") }.expect("MFCreateMemoryBuffer");
        let fn_create_2d: FnMFCreate2DMediaBuffer =
            unsafe { load_sym(rt.mfplat, c"MFCreate2DMediaBuffer") }.expect("MFCreate2DMediaBuffer");

        let mut sample_raw: *mut c_void = null_mut();
        assert!(unsafe { fn_create_sample(&mut sample_raw) } >= 0);
        let sample = ComPtr(sample_raw);
        let mut buf_raw: *mut c_void = null_mut();
        assert!(unsafe { fn_create_buf(64, &mut buf_raw) } >= 0);
        let buf = ComPtr(buf_raw);
        unsafe {
            let set_len: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                vtbl_fn(buf.raw(), BUF_SET_CURRENT_LENGTH);
            assert!(set_len(buf.raw(), 16) >= 0);
            let add_buf: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                vtbl_fn(sample.raw(), SAMPLE_ADD_BUFFER);
            assert!(add_buf(sample.raw(), buf.raw()) >= 0);
        }
        let contig = acquire_sample_buffer(&sample).expect("acquire_sample_buffer");
        let mut p: *mut u8 = null_mut();
        let mut max_l = 0u32;
        let mut cur_l = 0u32;
        assert!(unsafe { buffer_lock(contig.raw(), &mut p, &mut max_l, &mut cur_l) } >= 0);
        assert_eq!(cur_l, 16);
        assert!(unsafe { buffer_unlock(contig.raw()) } >= 0);

        // Live IMF2DBuffer::Lock2D / Unlock2D verification (D3DFMT_X8R8G8B8 = 22)
        let mut b2d_mb_raw: *mut c_void = null_mut();
        assert!(unsafe { fn_create_2d(16, 16, 22, 0, &mut b2d_mb_raw) } >= 0);
        let b2d_mb = ComPtr(b2d_mb_raw);
        let mut b2d_raw: *mut c_void = null_mut();
        let qi_hr = unsafe { query_interface(b2d_mb.raw(), &IID_IMF2DBUFFER, &mut b2d_raw) };
        assert!(qi_hr >= 0 && !b2d_raw.is_null(), "QI(IMF2DBuffer) hr=0x{:08X}", qi_hr as u32);
        let b2d = ComPtr(b2d_raw);
        let mut scan0: *mut u8 = null_mut();
        let mut pitch: i32 = 0;
        assert!(unsafe { buf2d_lock_2d(b2d.raw(), &mut scan0, &mut pitch) } >= 0);
        assert!(!scan0.is_null() && pitch.unsigned_abs() >= 64);
        assert!(unsafe { buf2d_unlock_2d(b2d.raw()) } >= 0);

        assert!(LoopingVideoPlayer::open(Path::new("C:\\nonexistent_aigo_video.mp4"), 320, 320).is_err());
    }

    #[test]
    fn padded_and_negative_stride_keep_vertical_stripes_straight() {
        let w = 16usize;
        let h = 16usize;
        let abs_pitch = w * 4 + 64; // padded stride!
        let mut buf = vec![0xAAu8; h * abs_pitch];
        for y in 0..h {
            for x in 0..w {
                let off = y * abs_pitch + x * 4;
                let red = if x < w / 2 { 255u8 } else { 0u8 };
                let blue = if x < w / 2 { 0u8 } else { 255u8 };
                buf[off] = blue; // B
                buf[off + 1] = 0; // G
                buf[off + 2] = red; // R
                buf[off + 3] = 255;
            }
        }
        let mut dst = vec![0u8; w * h * 3];
        let default_crop = CropSetting::default();
        // Positive padded pitch
        unsafe {
            convert_rgb32_2d_cropped_rgb24(
                buf.as_ptr(),
                abs_pitch as i32,
                0,
                0,
                w as u32,
                h as u32,
                0,
                &default_crop,
                &mut dst,
                w as u32,
                h as u32,
            );
        }
        for y in 0..h {
            let left = &dst[(y * w + 2) * 3..(y * w + 2) * 3 + 3];
            let right = &dst[(y * w + 13) * 3..(y * w + 13) * 3 + 3];
            assert_eq!(left, &[255, 0, 0], "row {y} left stripe skewed");
            assert_eq!(right, &[0, 0, 255], "row {y} right stripe skewed");
        }

        // Negative bottom-up padded pitch (scanline0 points to last row)
        let mut dst_neg = vec![0u8; w * h * 3];
        unsafe {
            convert_rgb32_2d_cropped_rgb24(
                buf.as_ptr().add((h - 1) * abs_pitch),
                -(abs_pitch as i32),
                0,
                0,
                w as u32,
                h as u32,
                0,
                &default_crop,
                &mut dst_neg,
                w as u32,
                h as u32,
            );
        }
        for y in 0..h {
            let left = &dst_neg[(y * w + 2) * 3..(y * w + 2) * 3 + 3];
            let right = &dst_neg[(y * w + 13) * 3..(y * w + 13) * 3 + 3];
            assert_eq!(left, &[255, 0, 0], "neg row {y} left skewed");
            assert_eq!(right, &[0, 0, 255], "neg row {y} right skewed");
        }

        // FitMode::Contain zoomed out to 0.5x produces clean black border
        let mut dst_out = vec![99u8; w * h * 3];
        let zoom_out = CropSetting {
            fit: FitMode::Contain,
            zoom: 0.5,
            offset_x: 0.0,
            offset_y: 0.0,
            rotation: 0,
        };
        unsafe {
            convert_rgb32_2d_cropped_rgb24(
                buf.as_ptr(),
                abs_pitch as i32,
                0,
                0,
                w as u32,
                h as u32,
                0,
                &zoom_out,
                &mut dst_out,
                w as u32,
                h as u32,
            );
        }
        assert_eq!(&dst_out[0..3], &[0, 0, 0], "expected black letterbox corner at 0.5x");
    }

    #[test]
    fn fixed_point_rot0_matches_float_reference_within_1lsb() {
        let sw = 24usize;
        let sh = 18usize;
        let pitch = sw * 4 + 16;
        let mut src = vec![0u8; sh * pitch];
        for y in 0..sh {
            for x in 0..sw {
                let off = y * pitch + x * 4;
                src[off] = ((x * 11 + y * 3) & 0xFF) as u8; // B
                src[off + 1] = ((x * 5 + y * 13) & 0xFF) as u8; // G
                src[off + 2] = ((x * 9 + y * 7) & 0xFF) as u8; // R
                src[off + 3] = 255;
            }
        }
        let crop = CropSetting {
            fit: FitMode::Cover,
            zoom: 1.35,
            offset_x: 0.15,
            offset_y: -0.1,
            rotation: 0,
        };
        let (dw, dh) = (32u32, 32u32);
        let mut dst_fp = vec![0u8; (dw * dh * 3) as usize];
        unsafe {
            convert_rgb32_2d_cropped_rgb24(
                src.as_ptr(),
                pitch as i32,
                0,
                0,
                sw as u32,
                sh as u32,
                0,
                &crop,
                &mut dst_fp,
                dw,
                dh,
            );
        }

        // Compute float reference using the exact same mapping formula.
        let disp_w = sw as f32;
        let disp_h = sh as f32;
        let s = (dw as f32 / disp_w).max(dh as f32 / disp_h) * crop.zoom;
        let pan_x = crop.offset_x * (dw as f32).max(disp_w * s) * 0.35;
        let pan_y = crop.offset_y * (dh as f32).max(disp_h * s) * 0.35;
        let half_dw = dw as f32 * 0.5 + pan_x;
        let half_dh = dh as f32 * 0.5 + pan_y;
        let half_vw = disp_w * 0.5;
        let half_vh = disp_h * 0.5;
        let max_vx = (sw - 1) as isize;
        let max_vy = (sh - 1) as isize;

        for dy in 0..dh {
            let uy = (dy as f32 + 0.5 - half_dh) / s + half_vh - 0.5;
            for dx in 0..dw {
                let ux = (dx as f32 + 0.5 - half_dw) / s + half_vw - 0.5;
                let di = ((dy * dw + dx) * 3) as usize;
                let (rr, rg, rb) = if ux < -0.5 || ux > disp_w - 0.5 || uy < -0.5 || uy > disp_h - 0.5 {
                    (0u8, 0u8, 0u8)
                } else {
                    let fx = ux.clamp(0.0, max_vx as f32);
                    let fy = uy.clamp(0.0, max_vy as f32);
                    let x0 = fx.floor() as isize;
                    let y0 = fy.floor() as isize;
                    let x1 = (x0 + 1).min(max_vx);
                    let y1 = (y0 + 1).min(max_vy);
                    let wx = fx - x0 as f32;
                    let wy = fy - y0 as f32;
                    let iwx = 1.0 - wx;
                    let iwy = 1.0 - wy;
                    let px = |x: isize, y: isize, c: usize| src[y as usize * pitch + x as usize * 4 + c] as f32;
                    let interp = |c: usize| {
                        let t = px(x0, y0, c) * iwx + px(x1, y0, c) * wx;
                        let b = px(x0, y1, c) * iwx + px(x1, y1, c) * wx;
                        (t * iwy + b * wy).round() as u8
                    };
                    (interp(2), interp(1), interp(0))
                };
                assert!(dst_fp[di].abs_diff(rr) <= 1, "R diff at ({dx},{dy}): {} vs {rr}", dst_fp[di]);
                assert!(dst_fp[di + 1].abs_diff(rg) <= 1, "G diff at ({dx},{dy}): {} vs {rg}", dst_fp[di + 1]);
                assert!(dst_fp[di + 2].abs_diff(rb) <= 1, "B diff at ({dx},{dy}): {} vs {rb}", dst_fp[di + 2]);
            }
        }
    }
}
