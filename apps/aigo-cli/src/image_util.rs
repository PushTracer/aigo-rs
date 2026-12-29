//! Test pattern generator, image resizing/cropping, and baseline JPEG encoding.

use std::path::Path;

use image::imageops::{self, FilterType};
use image::RgbImage;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

/// Maximum preferred JPEG payload size before auto-stepping quality down.
const MAX_TARGET_JPEG_BYTES: usize = 35_000;

/// Generates a high-contrast 320x320 diagnostic RGB888 image with rotation markers
/// (TL=Red, TR=Green, BL=Blue, BR=Yellow), concentric rings, crosshair, and crisp text.
pub fn generate_test_pattern_rgb(width: u32, height: u32) -> Vec<u8> {
    let mut rgb = vec![0u8; (width * height * 3) as usize];

    let cx = width as f32 / 2.0;
    let cy = height as f32 / 2.0;
    let r_outer = (width.min(height) as f32) * 0.46;
    let r_inner = (width.min(height) as f32) * 0.36;

    for y in 0..height {
        for x in 0..width {
            let mut color = [0x10u8, 0x18u8, 0x20u8]; // Dark slate background

            // Subtle grid every 32px
            if x % 32 == 0 || y % 32 == 0 {
                color = [0x1C, 0x28, 0x36];
            }

            // Center crosshair lines
            if (x as i32 - cx as i32).abs() <= 1 || (y as i32 - cy as i32).abs() <= 1 {
                color = [0x2A, 0x45, 0x5E];
            }

            // Concentric diagnostic rings (useful for circular and square 320x320 screens)
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if (dist - r_outer).abs() <= 2.5 {
                color = [0x00, 0xD8, 0xFF]; // Cyan outer ring
            } else if (dist - r_inner).abs() <= 1.5 {
                color = [0xFF, 0xFF, 0xFF]; // White inner ring
            }

            // Crisp 4px white outer border
            if x < 4 || y < 4 || x >= width - 4 || y >= height - 4 {
                color = [0xF0, 0xF4, 0xF8];
            }

            // Corner rotation indicator squares (36x36 inset by 8px)
            let in_left = (8..44).contains(&x);
            let in_right = x >= width - 44 && x < width - 8;
            let in_top = (8..44).contains(&y);
            let in_bottom = y >= height - 44 && y < height - 8;

            if in_top && in_left {
                color = [0xFF, 0x3B, 0x30]; // TL: Red
            } else if in_top && in_right {
                color = [0x34, 0xC7, 0x59]; // TR: Green
            } else if in_bottom && in_left {
                color = [0x00, 0x7A, 0xFF]; // BL: Blue
            } else if in_bottom && in_right {
                color = [0xFF, 0xCC, 0x00]; // BR: Yellow
            }

            set_pixel(&mut rgb, width, height, x as i32, y as i32, color);
        }
    }

    // Center badge backdrop so text stays readable over crosshair/grid
    let badge_w = 224i32;
    let badge_h = 92i32;
    let bx0 = (width as i32 - badge_w) / 2;
    let by0 = (height as i32 - badge_h) / 2;
    for y in by0..by0 + badge_h {
        for x in bx0..bx0 + badge_w {
            let on_edge =
                x < bx0 + 2 || x >= bx0 + badge_w - 2 || y < by0 + 2 || y >= by0 + badge_h - 2;
            let c = if on_edge {
                [0x00, 0xD8, 0xFF]
            } else {
                [0x0A, 0x10, 0x16]
            };
            set_pixel(&mut rgb, width, height, x, y, c);
        }
    }

    // Render bold bitmap text: "AIGO-RS" and "R360 OK"
    draw_text_centered(
        &mut rgb,
        width,
        height,
        "AIGO-RS",
        128,
        4,
        [0x00, 0xE5, 0xFF],
    );
    draw_text_centered(
        &mut rgb,
        width,
        height,
        "R360 OK",
        168,
        4,
        [0xFF, 0xFF, 0xFF],
    );

    rgb
}

/// Loads an image file, center-crops it to `width:height`, and resizes with Lanczos3 to RGB888.
pub fn load_and_fit_rgb(path: &Path, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let img =
        image::open(path).map_err(|e| format!("Failed to open image {}: {e}", path.display()))?;
    let (src_w, src_h) = (img.width(), img.height());
    let target_ratio = width as f64 / height as f64;
    let src_ratio = src_w as f64 / src_h as f64;

    let cropped = if (src_ratio - target_ratio).abs() < 0.001 {
        img
    } else if src_ratio > target_ratio {
        let crop_w = ((src_h as f64) * target_ratio).round() as u32;
        let x0 = (src_w.saturating_sub(crop_w)) / 2;
        img.crop_imm(x0, 0, crop_w, src_h)
    } else {
        let crop_h = ((src_w as f64) / target_ratio).round() as u32;
        let y0 = (src_h.saturating_sub(crop_h)) / 2;
        img.crop_imm(0, y0, src_w, crop_h)
    };

    let resized = cropped.resize_exact(width, height, FilterType::Lanczos3);
    Ok(resized.to_rgb8().into_raw())
}

/// Rotates an RGB888 buffer clockwise by `0 | 90 | 180 | 270` degrees.
pub fn rotate_rgb(rgb: &[u8], width: u32, height: u32, degree: u16) -> Result<Vec<u8>, String> {
    if degree == 0 {
        return Ok(rgb.to_vec());
    }
    let img = RgbImage::from_raw(width, height, rgb.to_vec())
        .ok_or_else(|| "RGB buffer size does not match image dimensions".to_string())?;
    let rotated = match degree {
        90 => imageops::rotate90(&img),
        180 => imageops::rotate180(&img),
        270 => imageops::rotate270(&img),
        other => {
            return Err(format!(
                "Unsupported rotation angle {other} (use 0, 90, 180, 270)"
            ))
        }
    };
    Ok(rotated.into_raw())
}

/// Draws a moving cyan progress bar onto a base RGB888 buffer for streaming benchmarks.
pub fn overlay_bench_bar(base_rgb: &[u8], width: u32, height: u32, frame_idx: u64) -> Vec<u8> {
    let mut rgb = base_rgb.to_vec();
    let bar_y0 = height.saturating_sub(68) as i32;
    let bar_h = 14i32;
    let bar_x0 = 40i32;
    let bar_w = (width as i32 - 80).max(16);
    let head = ((frame_idx * 8) as i32) % bar_w;
    let seg_w = 48i32;

    for y in bar_y0..bar_y0 + bar_h {
        for x in bar_x0..bar_x0 + bar_w {
            let rel = x - bar_x0;
            let dist = (rel - head).rem_euclid(bar_w);
            let color = if dist < seg_w {
                [0x00, 0xE5, 0xFF]
            } else {
                [0x1A, 0x26, 0x34]
            };
            set_pixel(&mut rgb, width, height, x, y, color);
        }
    }
    rgb
}

/// Encodes RGB888 pixels as a baseline JPEG (`SOF0`, 4:2:0), verifying `FF D8 ... FF D9`.
/// Automatically lowers quality down to 55 if output exceeds 35 KB.
pub fn encode_baseline_jpeg(
    rgb: &[u8],
    width: u16,
    height: u16,
    initial_quality: u8,
) -> Result<(Vec<u8>, u8), String> {
    let mut quality = initial_quality.clamp(30, 98);
    loop {
        let mut out = Vec::with_capacity(24_000);
        let mut encoder = Encoder::new(&mut out, quality);
        encoder.set_sampling_factor(SamplingFactor::R_4_2_0);
        encoder
            .encode(rgb, width, height, ColorType::Rgb)
            .map_err(|e| format!("JPEG encoding failed: {e}"))?;

        if out.len() < 4 || out[0] != 0xFF || out[1] != 0xD8 {
            return Err("Encoded JPEG missing SOI marker (FF D8)".to_string());
        }
        if out[out.len() - 2] != 0xFF || out[out.len() - 1] != 0xD9 {
            return Err("Encoded JPEG missing EOI marker (FF D9)".to_string());
        }

        if out.len() <= MAX_TARGET_JPEG_BYTES || quality <= 55 {
            return Ok((out, quality));
        }
        quality = quality.saturating_sub(10).max(55);
    }
}

fn set_pixel(rgb: &mut [u8], width: u32, height: u32, x: i32, y: i32, color: [u8; 3]) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let idx = ((y as u32 * width + x as u32) * 3) as usize;
    rgb[idx] = color[0];
    rgb[idx + 1] = color[1];
    rgb[idx + 2] = color[2];
}

fn draw_text_centered(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    text: &str,
    y_top: i32,
    scale: i32,
    color: [u8; 3],
) {
    let glyph_w = 5 * scale;
    let spacing = scale;
    let total_w = text.len() as i32 * glyph_w + (text.len() as i32 - 1).max(0) * spacing;
    let mut x_cursor = (width as i32 - total_w) / 2;

    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            set_pixel(
                                rgb,
                                width,
                                height,
                                x_cursor + rx * scale + sx,
                                y_top + ry as i32 * scale + sy,
                                color,
                            );
                        }
                    }
                }
            }
        }
        x_cursor += glyph_w + spacing;
    }
}

/// Minimal 5x7 bitmap font for diagnostic banner text.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'I' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '0' => [
            0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        _ => [0; 7],
    }
}
