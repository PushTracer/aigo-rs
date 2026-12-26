//! Image crop, fit, zoom, offset, rotation, and thumbnail helpers.

use std::io::Cursor;

use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageFormat, RgbImage};
use serde::{Deserialize, Serialize};

/// Aspect ratio fitting mode when mapping source media onto the LCD canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FitMode {
    #[default]
    Cover,
    Contain,
    Stretch,
}

/// Crop, zoom, pan, and clockwise rotation parameters for media backgrounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CropSetting {
    pub fit: FitMode,
    pub zoom: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub rotation: u16,
}

impl Default for CropSetting {
    fn default() -> Self {
        Self {
            fit: FitMode::Cover,
            zoom: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
            rotation: 0,
        }
    }
}

/// Maps any `DynamicImage` into a `target_w x target_h` RGB888 buffer applying `CropSetting`.
pub fn fit_and_crop_rgb(
    img: &DynamicImage,
    target_w: u32,
    target_h: u32,
    crop: &CropSetting,
) -> Vec<u8> {
    let tw = target_w.max(1);
    let th = target_h.max(1);
    let src_w = img.width().max(1);
    let src_h = img.height().max(1);

    let zoom = crop.zoom.clamp(0.5, 4.0);
    let fitted = match crop.fit {
        FitMode::Stretch => {
            let cw = ((src_w as f32) / zoom).round().clamp(1.0, src_w as f32) as u32;
            let ch = ((src_h as f32) / zoom).round().clamp(1.0, src_h as f32) as u32;
            let max_x = src_w.saturating_sub(cw) as f32;
            let max_y = src_h.saturating_sub(ch) as f32;
            let x0 = ((max_x * 0.5) - crop.offset_x * max_x * 0.5)
                .round()
                .clamp(0.0, max_x) as u32;
            let y0 = ((max_y * 0.5) - crop.offset_y * max_y * 0.5)
                .round()
                .clamp(0.0, max_y) as u32;
            img.crop_imm(x0, y0, cw, ch)
                .resize_exact(tw, th, FilterType::Triangle)
                .to_rgb8()
        }
        FitMode::Contain => {
            let base_scale = (tw as f32 / src_w as f32).min(th as f32 / src_h as f32);
            let sw = ((src_w as f32 * base_scale * zoom).round() as u32).max(1);
            let sh = ((src_h as f32 * base_scale * zoom).round() as u32).max(1);
            let scaled = img.resize_exact(sw, sh, FilterType::Triangle).to_rgb8();
            let mut canvas = RgbImage::new(tw, th);
            let pan_x = (crop.offset_x * (tw.max(sw) as f32) * 0.35).round() as i64;
            let pan_y = (crop.offset_y * (th.max(sh) as f32) * 0.35).round() as i64;
            let ox = (tw as i64 - sw as i64) / 2 + pan_x;
            let oy = (th as i64 - sh as i64) / 2 + pan_y;
            imageops::overlay(&mut canvas, &scaled, ox, oy);
            canvas
        }
        FitMode::Cover => {
            let base_scale = (tw as f32 / src_w as f32).max(th as f32 / src_h as f32);
            let sw = ((src_w as f32 * base_scale * zoom).round() as u32).max(1);
            let sh = ((src_h as f32 * base_scale * zoom).round() as u32).max(1);
            let scaled = img.resize_exact(sw, sh, FilterType::Triangle).to_rgb8();
            let mut canvas = RgbImage::new(tw, th);
            let pan_x = (crop.offset_x * (tw.max(sw) as f32) * 0.35).round() as i64;
            let pan_y = (crop.offset_y * (th.max(sh) as f32) * 0.35).round() as i64;
            let ox = (tw as i64 - sw as i64) / 2 + pan_x;
            let oy = (th as i64 - sh as i64) / 2 + pan_y;
            imageops::overlay(&mut canvas, &scaled, ox, oy);
            canvas
        }
    };

    let rotated = match crop.rotation {
        90 => imageops::rotate90(&fitted),
        180 => imageops::rotate180(&fitted),
        270 => imageops::rotate270(&fitted),
        _ => fitted,
    };

    if rotated.width() != tw || rotated.height() != th {
        imageops::resize(&rotated, tw, th, FilterType::Triangle).into_raw()
    } else {
        rotated.into_raw()
    }
}

/// Generates a PNG thumbnail preserving aspect ratio, bounded by `max_dim`.
pub fn generate_thumbnail_png(img: &DynamicImage, max_dim: u32) -> Result<Vec<u8>, String> {
    let thumb = img.thumbnail(max_dim.max(16), max_dim.max(16));
    let mut cursor = Cursor::new(Vec::new());
    thumb
        .write_to(&mut cursor, ImageFormat::Png)
        .map_err(|e| format!("failed to encode thumbnail PNG: {e}"))?;
    Ok(cursor.into_inner())
}
