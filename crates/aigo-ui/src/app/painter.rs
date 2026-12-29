#[allow(clippy::too_many_arguments)]
pub(super) fn fill_rect_rgba(
    rgba: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    col: [u8; 3],
) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(buf_w as i32);
    let y1 = (y + h).min(buf_h as i32);
    for py in y0..y1 {
        let row = (py as usize) * (buf_w as usize) * 4;
        for px in x0..x1 {
            let i = row + (px as usize) * 4;
            rgba[i] = col[0];
            rgba[i + 1] = col[1];
            rgba[i + 2] = col[2];
            rgba[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fill_rounded_rect_rgba(
    rgba: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: f32,
    col: [u8; 3],
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let half_w = w as f32 * 0.5 - r;
    let half_h = h as f32 * 0.5 - r;
    let cx = x as f32 + w as f32 * 0.5;
    let cy = y as f32 + h as f32 * 0.5;
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(buf_w as i32);
    let y1 = (y + h).min(buf_h as i32);
    for py in y0..y1 {
        let dy = ((py as f32 + 0.5) - cy).abs() - half_h;
        let row = (py as usize) * (buf_w as usize) * 4;
        for px in x0..x1 {
            let dx = ((px as f32 + 0.5) - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.004 {
                continue;
            }
            let i = row + (px as usize) * 4;
            let inv = 1.0 - cov;
            rgba[i] = (col[0] as f32 * cov + rgba[i] as f32 * inv).round() as u8;
            rgba[i + 1] = (col[1] as f32 * cov + rgba[i + 1] as f32 * inv).round() as u8;
            rgba[i + 2] = (col[2] as f32 * cov + rgba[i + 2] as f32 * inv).round() as u8;
            rgba[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn stroke_rounded_rect_rgba(
    rgba: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: f32,
    stroke_w: f32,
    col: [u8; 3],
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let half_w = w as f32 * 0.5 - r;
    let half_h = h as f32 * 0.5 - r;
    let cx = x as f32 + w as f32 * 0.5;
    let cy = y as f32 + h as f32 * 0.5;
    let sw = stroke_w.max(1.0);
    let half_stroke = sw * 0.5;
    let pad = sw.ceil() as i32 + 1;
    let x0 = (x - pad).max(0);
    let y0 = (y - pad).max(0);
    let x1 = (x + w + pad).min(buf_w as i32);
    let y1 = (y + h + pad).min(buf_h as i32);
    for py in y0..y1 {
        let dy = ((py as f32 + 0.5) - cy).abs() - half_h;
        let row = (py as usize) * (buf_w as usize) * 4;
        for px in x0..x1 {
            let dx = ((px as f32 + 0.5) - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let edge_dist = (dist + half_stroke).abs() - half_stroke;
            let cov = (0.5 - edge_dist).clamp(0.0, 1.0);
            if cov <= 0.004 {
                continue;
            }
            let i = row + (px as usize) * 4;
            let inv = 1.0 - cov;
            rgba[i] = (col[0] as f32 * cov + rgba[i] as f32 * inv).round() as u8;
            rgba[i + 1] = (col[1] as f32 * cov + rgba[i + 1] as f32 * inv).round() as u8;
            rgba[i + 2] = (col[2] as f32 * cov + rgba[i + 2] as f32 * inv).round() as u8;
            rgba[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_rgb_to_rgba(
    dst: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    src: &[u8],
    sw: u16,
    sh: u16,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    clip: Option<(i32, i32, i32, i32)>,
) {
    let sw = sw as usize;
    let sh = sh as usize;
    if sw == 0 || sh == 0 || dw <= 0 || dh <= 0 || src.len() != sw * sh * 3 {
        return;
    }
    let bw = buf_w as i32;
    let bh = buf_h as i32;
    let (l, t, r, b) = clip.unwrap_or((0, 0, bw, bh));
    let full = dx >= l && dy >= t && dx + dw <= r && dy + dh <= b;
    if full && dw as usize == sw && dh as usize == sh {
        for sy in 0..sh {
            let py = dy + sy as i32;
            if py < 0 || py >= bh {
                continue;
            }
            for sx in 0..sw {
                let px = dx + sx as i32;
                if px < 0 || px >= bw {
                    continue;
                }
                let si = (sy * sw + sx) * 3;
                let di = (py as usize * buf_w as usize + px as usize) * 4;
                dst[di] = src[si];
                dst[di + 1] = src[si + 1];
                dst[di + 2] = src[si + 2];
                dst[di + 3] = 255;
            }
        }
        return;
    }
    if full && dw as usize == sw * 2 && dh as usize == sh * 2 {
        // Exact 2x integer fast-path for 200% 4K HiDPI preview blits.
        let bw_usize = buf_w as usize;
        for sy in 0..sh {
            let py0 = dy + (sy as i32) * 2;
            let py1 = py0 + 1;
            let in_y0 = py0 >= 0 && py0 < bh;
            let in_y1 = py1 >= 0 && py1 < bh;
            if !in_y0 && !in_y1 {
                continue;
            }
            let src_row = sy * sw * 3;
            for sx in 0..sw {
                let px0 = dx + (sx as i32) * 2;
                let px1 = px0 + 1;
                if px1 < 0 || px0 >= bw {
                    continue;
                }
                let si = src_row + sx * 3;
                let r = src[si];
                let g = src[si + 1];
                let b = src[si + 2];
                let p = [r, g, b, 255];
                if in_y0 {
                    let r0 = py0 as usize * bw_usize;
                    if px0 >= 0 && px0 < bw {
                        let di = (r0 + px0 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                    if px1 >= 0 && px1 < bw {
                        let di = (r0 + px1 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                }
                if in_y1 {
                    let r1 = py1 as usize * bw_usize;
                    if px0 >= 0 && px0 < bw {
                        let di = (r1 + px0 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                    if px1 >= 0 && px1 < bw {
                        let di = (r1 + px1 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                }
            }
        }
        return;
    }
    let x_scale = sw as f32 / dw as f32;
    let y_scale = sh as f32 / dh as f32;
    let max_sx = (sw - 1) as f32;
    let max_sy = (sh - 1) as f32;
    let x0 = (l - dx).clamp(0, dw);
    let x1 = (r - dx).clamp(x0, dw);
    let mut x_lut: Vec<(usize, usize, u32)> = Vec::with_capacity((x1 - x0) as usize);
    for tx in x0..x1 {
        let fx = ((tx as f32 + 0.5) * x_scale - 0.5).clamp(0.0, max_sx);
        let x0 = fx.floor() as usize;
        let x1 = (x0 + 1).min(sw - 1);
        let wx = ((fx - x0 as f32) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
        x_lut.push((x0 * 3, x1 * 3, wx));
    }
    for ty in (t - dy).max(0)..(b - dy).min(dh) {
        let py = dy + ty;
        if py < 0 || py >= bh {
            continue;
        }
        let fy = ((ty as f32 + 0.5) * y_scale - 0.5).clamp(0.0, max_sy);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = ((fy - y0 as f32) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
        let inv_wy = 256 - wy;
        let row0 = y0 * sw * 3;
        let row1 = y1 * sw * 3;
        let row_dst = py as usize * buf_w as usize * 4;
        for (tx, &(ox0, ox1, wx)) in x_lut.iter().enumerate() {
            let px = dx + x0 + tx as i32;
            if px < 0 || px >= bw {
                continue;
            }
            let inv_wx = 256 - wx;
            let i00 = row0 + ox0;
            let i10 = row0 + ox1;
            let i01 = row1 + ox0;
            let i11 = row1 + ox1;
            let di = row_dst + px as usize * 4;
            for c in 0..3 {
                let top = src[i00 + c] as u32 * inv_wx + src[i10 + c] as u32 * wx;
                let bot = src[i01 + c] as u32 * inv_wx + src[i11 + c] as u32 * wx;
                dst[di + c] = ((top * inv_wy + bot * wy + 32_768) >> 16) as u8;
            }
            dst[di + 3] = 255;
        }
    }
}
