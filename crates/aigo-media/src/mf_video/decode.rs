//! Source reader negotiation and sample conversion.
//!
//! COM calls require the calling thread to have entered the MTA. ComPtr owns
//! the interface references through each call. Sample bytes may be used only
//! between the matching Lock and Unlock. Lock2D supplies the visual top row
//! and signed pitch. For a linear buffer we check the full visible row span
//! before offsetting to the top row of a bottom-up image.
use super::*;

impl LoopingVideoPlayer {
    pub(super) fn decode_to_target_pts(
        &mut self,
        target_elapsed_100ns: i64,
        first: bool,
    ) -> Result<(), String> {
        const MAX_SKIP: usize = 8;
        let mut looped_once = false;
        let mut changed = false;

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
            let sample = ComPtr(sample_raw);
            if hr < 0 {
                return Err(format!("ReadSample failed: 0x{:08X}", hr as u32));
            }

            // CRITICAL: H.264 macroblock decoders emit media type changes on frame 0
            // when switching e.g. 1080x1080 (stride 4320) -> 1088x1088 (stride 4352)!
            if !self.has_frame
                || (flags
                    & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED
                        | MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED))
                    != 0
            {
                self.fmt = query_format_info(&self.reader, self.init_vis_w, self.init_vis_h)?;
            }

            if (flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0 {
                if !looped_once {
                    looped_once = true;
                    let hr_seek = unsafe { reader_seek_zero(self.reader.raw()) };
                    if hr_seek < 0 {
                        return Err(format!("loop seek failed: 0x{:08X}", hr_seek as u32));
                    }
                    self.timeline.rewind();
                    continue;
                }
                break;
            }

            if sample_raw.is_null() {
                continue;
            }
            let mut duration = 0i64;
            // SAFETY: IMFSample::GetSampleDuration is slot 37 and writes one LONGLONG.
            let hr = unsafe {
                let get: unsafe extern "system" fn(*mut c_void, *mut i64) -> i32 =
                    vtbl_fn(sample.raw(), 37);
                get(sample.raw(), &mut duration)
            };
            if hr < 0 || duration <= 0 {
                duration = 10_000_000 / i64::from(self.fmt.fps);
            }
            self.timeline.observe(timestamp, duration);
            self.current = Some(sample);
            changed = true;
            if first || !self.timeline.due(target_elapsed_100ns) {
                break;
            }
        }
        if !changed && first {
            return Err("video stream did not deliver an initial frame".into());
        }
        if changed || self.crop_dirty {
            self.convert_current()?;
        }
        Ok(())
    }

    pub(super) fn convert_current(&mut self) -> Result<(), String> {
        let sample = self.current.as_ref().ok_or("no video sample")?;
        let buf = acquire_sample_buffer(sample)?;
        // Preferred path: IMF2DBuffer::Lock2D returns exact top-row pointer & exact signed pitch!
        let mut buf2d_raw: *mut c_void = null_mut();
        let qi_hr = unsafe { query_interface(buf.raw(), &IID_IMF2DBUFFER, &mut buf2d_raw) };
        if qi_hr >= 0 && !buf2d_raw.is_null() {
            let buf2d = ComPtr(buf2d_raw);
            let mut scanline0: *mut u8 = null_mut();
            let mut pitch: i32 = 0;
            let hr_lock = unsafe { buf2d_lock_2d(buf2d.raw(), &mut scanline0, &mut pitch) };
            if hr_lock >= 0 {
                if scanline0.is_null() || pitch.unsigned_abs() < self.fmt.src_w * 4 {
                    unsafe {
                        let _ = buf2d_unlock_2d(buf2d.raw());
                    }
                    return Err("invalid RGB32 pitch".into());
                }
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
                self.has_frame = true;
                return Ok(());
            }
        }

        // Fallback path: contiguous 1D IMFMediaBuffer::Lock with verified row stride.
        let mut data_ptr: *mut u8 = null_mut();
        let mut max_len = 0u32;
        let mut cur_len = 0u32;
        let hr_lock = unsafe { buffer_lock(buf.raw(), &mut data_ptr, &mut max_len, &mut cur_len) };
        if hr_lock < 0 || data_ptr.is_null() {
            return Err(format!(
                "IMFMediaBuffer::Lock failed: 0x{:08X}",
                hr_lock as u32
            ));
        }

        let src_w = self.fmt.src_w as usize;
        let src_h = self.fmt.src_h as usize;
        let min_row_bytes = src_w * 4;
        let cur_usize = cur_len as usize;
        let meta_abs = self.fmt.stride.unsigned_abs() as usize;
        let abs_stride = if src_h > 0
            && cur_usize >= src_h * min_row_bytes
            && cur_usize.is_multiple_of(src_h)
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
                unsafe { (data_ptr.add((src_h - 1) * abs_stride), -(abs_stride as i32)) }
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

        if cur_usize < abs_stride * (src_h - 1) + min_row_bytes {
            return Err("short RGB32 video buffer".into());
        }
        self.has_frame = true;
        Ok(())
    }
}

pub(super) fn acquire_sample_buffer(sample: &ComPtr) -> Result<ComPtr, String> {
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

pub(super) fn try_set_rgb32_output(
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

pub(super) fn read_media_frame_size(reader: &ComPtr) -> Option<(u32, u32)> {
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

pub(super) fn query_format_info(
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
    if src_w == 0
        || src_h == 0
        || src_w > 16384
        || src_h > 16384
        || u64::from(src_w) * u64::from(src_h) > 67_108_864
    {
        return Err(format!("invalid video dimensions {src_w}x{src_h}"));
    }

    let mut stride_u32 = 0u32;
    let stride = if unsafe { attr_get_u32(cur_type.raw(), &MF_MT_DEFAULT_STRIDE, &mut stride_u32) }
        >= 0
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
    let rotation_ccw =
        if unsafe { attr_get_u32(cur_type.raw(), &MF_MT_VIDEO_ROTATION, &mut rot_u32) } >= 0 {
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
