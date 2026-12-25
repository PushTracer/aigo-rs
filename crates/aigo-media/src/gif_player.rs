//! GIF animation decoder, looping player, and pure-Rust GIF recorder.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

use gif::{Encoder as GifEncoder, Frame as GifFrame, Repeat};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage};

use crate::crop::{fit_and_crop_rgb, CropSetting};

/// Single decoded RGB888 animation frame with duration in milliseconds.
#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub rgb: Vec<u8>,
    pub delay_ms: u32,
}

/// In-memory sequence of decoded animation frames at target canvas dimensions.
#[derive(Debug, Clone)]
pub struct AnimatedMedia {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<DecodedFrame>,
}

/// Decodes a GIF file with full disposal/canvas compositing via `image`.
pub fn decode_gif_file(
    path: &Path,
    target_w: u32,
    target_h: u32,
    crop: &CropSetting,
) -> Result<AnimatedMedia, String> {
    let file = File::open(path)
        .map_err(|e| format!("failed to open GIF {}: {e}", path.display()))?;
    let decoder = GifDecoder::new(BufReader::new(file))
        .map_err(|e| format!("failed to parse GIF {}: {e}", path.display()))?;

    let mut frames = Vec::new();
    for frame_res in decoder.into_frames() {
        let frame = frame_res.map_err(|e| format!("failed to decode GIF frame: {e}"))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = if den == 0 { 100 } else { (num / den).max(16) };
        let dyn_img = DynamicImage::ImageRgba8(frame.into_buffer());
        let rgb = fit_and_crop_rgb(&dyn_img, target_w, target_h, crop);
        frames.push(DecodedFrame { rgb, delay_ms });
    }

    if frames.is_empty() {
        return Err(format!("GIF {} contains zero frames", path.display()));
    }

    Ok(AnimatedMedia {
        width: target_w,
        height: target_h,
        frames,
    })
}

/// Stateful looping animation player advancing by elapsed wall-clock time.
pub struct AnimatedPlayer {
    media: AnimatedMedia,
    current_idx: usize,
    last_advance: Instant,
}

impl AnimatedPlayer {
    pub fn new(media: AnimatedMedia) -> Self {
        Self {
            media,
            current_idx: 0,
            last_advance: Instant::now(),
        }
    }

    pub fn media(&self) -> &AnimatedMedia {
        &self.media
    }

    /// Returns the current RGB888 frame, advancing if its delay has elapsed.
    pub fn current_frame(&mut self) -> &[u8] {
        let count = self.media.frames.len();
        if count > 1 {
            let delay = self.media.frames[self.current_idx].delay_ms as u128;
            let elapsed = self.last_advance.elapsed().as_millis();
            if elapsed >= delay {
                self.current_idx = (self.current_idx + 1) % count;
                self.last_advance = Instant::now();
            }
        }
        &self.media.frames[self.current_idx].rgb
    }
}

/// Encodes RGB888 frames into an infinitely looping GIF file using pure Rust.
pub fn encode_gif_recording(
    frames_rgb: &[Vec<u8>],
    width: u16,
    height: u16,
    delay_cs: u16,
    out_path: &Path,
) -> Result<(), String> {
    if frames_rgb.is_empty() {
        return Err("cannot encode empty GIF recording".to_string());
    }
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
        }
    }

    let file = File::create(out_path)
        .map_err(|e| format!("failed to create GIF {}: {e}", out_path.display()))?;
    let mut encoder = GifEncoder::new(file, width, height, &[])
        .map_err(|e| format!("failed to init GIF encoder: {e}"))?;
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|e| format!("failed to set GIF repeat: {e}"))?;

    for rgb in frames_rgb {
        let mut pixels = rgb.clone();
        let mut frame = GifFrame::from_rgb(width, height, &mut pixels);
        frame.delay = delay_cs.max(2);
        encoder
            .write_frame(&frame)
            .map_err(|e| format!("failed to write GIF frame: {e}"))?;
    }

    Ok(())
}
