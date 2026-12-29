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
        FitMode::Contain | FitMode::Cover => {
            let (x, y) = (tw as f32 / src_w as f32, th as f32 / src_h as f32);
            let scale = if crop.fit == FitMode::Cover {
                x.max(y)
            } else {
                x.min(y)
            } * zoom;
            let mut canvas = RgbImage::new(tw, th);
            // Clip to the visible source before scaling. A panoramic 16K x 1 image
            // must never materialize a multi-million-pixel-wide intermediate.
            let span = |src: u32, target: u32, pan: f32| {
                let scaled = (src as f64 * scale as f64).round().max(1.) as i64;
                let offset = (target as i64 - scaled) / 2
                    + (pan.clamp(-1., 1.) as f64 * scaled.max(target as i64) as f64 * 0.35).round()
                        as i64;
                let start = offset.max(0);
                let end = (offset + scaled).min(target as i64);
                if end <= start {
                    return None;
                }
                let first = ((start - offset) * src as i64 / scaled) as u32;
                let last = (((end - offset) * src as i64 + scaled - 1) / scaled) as u32;
                Some((first, last - first, start, (end - start) as u32))
            };
            if let (Some((sx, w, dx, dw)), Some((sy, h, dy, dh))) = (
                span(src_w, tw, crop.offset_x),
                span(src_h, th, crop.offset_y),
            ) {
                let scaled = img
                    .crop_imm(sx, sy, w, h)
                    .resize_exact(dw, dh, FilterType::Triangle)
                    .to_rgb8();
                imageops::overlay(&mut canvas, &scaled, dx, dy);
            }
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

/// Both the thumbnailer and renderer must enforce the same limits before decoding.
pub fn open_image(path: &std::path::Path) -> Result<DynamicImage, String> {
    use image::ImageDecoder;
    let mut reader = image::ImageReader::open(path).map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 16_777_216
        || decoder.total_bytes() > 128 * 1024 * 1024
    {
        return Err("source exceeds image budget".into());
    }
    DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panorama_never_expands_offscreen_pixels() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(16384, 1, image::Rgb([3, 4, 5])));
        let rgb = fit_and_crop_rgb(
            &img,
            320,
            320,
            &CropSetting {
                zoom: 4.,
                ..Default::default()
            },
        );
        assert_eq!(rgb.len(), 320 * 320 * 3);
        assert!(rgb.as_chunks::<3>().0.iter().all(|p| *p == [3, 4, 5]));
    }
    #[test]
    fn contain_centers_and_pads() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 4, image::Rgb([3, 4, 5])));
        let rgb = fit_and_crop_rgb(
            &img,
            8,
            8,
            &CropSetting {
                fit: FitMode::Contain,
                ..Default::default()
            },
        );
        assert_eq!(&rgb[0..3], &[0; 3]);
        assert_eq!(&rgb[48..51], &[3, 4, 5]);
    }
}
