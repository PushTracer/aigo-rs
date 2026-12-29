use super::*;
/// Maps a 2D BGRA/BGRX buffer `(scanline0, pitch)` (always top-row first; `pitch` may be
/// negative for bottom-up DIBs) into a tightly packed RGB888 destination buffer, honoring
/// visible aperture, decoder rotation metadata, and interactive `CropSetting` (fit/zoom/pan/rotate).
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn convert_rgb32_2d_cropped_rgb24(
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
