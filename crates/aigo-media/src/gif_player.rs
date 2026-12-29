//! GIF animation decoder, looping player, and pure-Rust GIF recorder.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

use gif::{Encoder as GifEncoder, Frame as GifFrame, Repeat};
use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder};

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
    let mut frames = Vec::new();
    for frame_res in gif_frames(path)? {
        if u64::from(target_w) * u64::from(target_h)
            > 64 * 1024 * 1024 / 3 / (frames.len() as u64 + 1)
        {
            return Err("animation exceeds 64 MiB, use streaming playback".into());
        }
        let frame = frame_res.map_err(|e| format!("failed to decode GIF frame: {e}"))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = num.checked_div(den).unwrap_or(100).max(16);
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
        let pixels = rgb.clone();
        let mut frame = GifFrame::from_rgb(width, height, &pixels);
        frame.delay = delay_cs.max(2);
        encoder
            .write_frame(&frame)
            .map_err(|e| format!("failed to write GIF frame: {e}"))?;
    }

    Ok(())
}

fn gif_frames(path: &Path) -> Result<image::Frames<'static>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let decoder = GifDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 4_194_304 {
        return Err("GIF source exceeds 4 MP".into());
    }
    Ok(decoder.into_frames())
}

// Keep the concrete decoder movable between the loader and renderer.
// The canvas after disposal is distinct from the frame currently on display.
struct Compositor {
    decoder: gif::Decoder<BufReader<File>>,
    canvas: image::RgbaImage,
}

impl Compositor {
    fn open(path: &Path) -> Result<Self, String> {
        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::RGBA);
        opts.check_frame_consistency(true);
        opts.set_memory_limit(gif::MemoryLimit::Bytes(
            std::num::NonZeroU64::new(16 * 1024 * 1024).unwrap(),
        ));
        let decoder = opts
            .read_info(BufReader::new(File::open(path).map_err(|e| e.to_string())?))
            .map_err(|e| e.to_string())?;
        let (w, h) = (u32::from(decoder.width()), u32::from(decoder.height()));
        if w == 0 || h == 0 || w * h > 4_194_304 {
            return Err("GIF source exceeds 4 MP".into());
        }
        Ok(Self {
            decoder,
            canvas: image::RgbaImage::new(w, h),
        })
    }

    fn next(
        &mut self,
        display: &mut image::RgbaImage,
    ) -> Result<Option<std::time::Duration>, String> {
        let Some(f) = self.decoder.read_next_frame().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        let (w, h) = (usize::from(f.width), usize::from(f.height));
        let stride = self.canvas.width() as usize;
        let (x, y) = (usize::from(f.left), usize::from(f.top));
        if w == 0
            || h == 0
            || x + w > stride
            || y + h > self.canvas.height() as usize
            || f.buffer.len() != 4 * w * h
        {
            return Err("invalid GIF subframe".into());
        }
        if display.dimensions() != self.canvas.dimensions() {
            *display = self.canvas.clone();
        } else if (w, h) != (stride, self.canvas.height() as usize) {
            display.as_mut().copy_from_slice(self.canvas.as_raw());
        }
        for (row, src) in f.buffer.chunks_exact(w * 4).enumerate() {
            let start = ((y + row) * stride + x) * 4;
            let base = &mut self.canvas.as_mut()[start..start + 4 * w];
            let dst = &mut display.as_mut()[start..start + 4 * w];
            if f.transparent.is_some() {
                for ((out, pixel), old) in dst
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src.as_chunks::<4>().0)
                    .zip(base.as_chunks::<4>().0)
                {
                    *out = if pixel[3] == 0 { *old } else { *pixel };
                }
            } else {
                dst.copy_from_slice(src);
            }
            match f.dispose {
                gif::DisposalMethod::Previous => (),
                gif::DisposalMethod::Background => base.fill(0),
                _ => base.copy_from_slice(dst),
            }
        }
        Ok(Some(std::time::Duration::from_millis(
            (u64::from(f.delay) * 10).max(16),
        )))
    }
}

pub struct GifStream {
    path: std::path::PathBuf,
    frames: Compositor,
    source: DynamicImage,
    rgb: Vec<u8>,
    size: (u32, u32),
    crop: CropSetting,
    next: Instant,
    first_delay: std::time::Duration,
}

impl GifStream {
    pub fn open(path: &Path, w: u32, h: u32, crop: CropSetting) -> Result<Self, String> {
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 2_097_152 {
            return Err("invalid GIF target".into());
        }
        let mut frames = Compositor::open(path)?;
        let mut display = image::RgbaImage::default();
        let delay = frames.next(&mut display)?.ok_or("empty GIF")?;
        let source = DynamicImage::ImageRgba8(display);
        let rgb = fit_and_crop_rgb(&source, w, h, &crop);
        Ok(Self {
            path: path.into(),
            frames,
            source,
            rgb,
            size: (w, h),
            crop,
            next: Instant::now() + delay,
            first_delay: delay,
        })
    }
    pub fn start_playback(&mut self) {
        self.next = Instant::now() + self.first_delay;
    }
    pub fn set_crop(&mut self, crop: CropSetting) {
        self.rgb = fit_and_crop_rgb(&self.source, self.size.0, self.size.1, &crop);
        self.crop = crop;
    }
    pub fn frame(&mut self, now: Instant) -> Result<&[u8], String> {
        let mut changed = false;
        for _ in 0..8 {
            if now < self.next {
                break;
            }
            let display = self.source.as_mut_rgba8().expect("RGBA canvas");
            let delay = match self.frames.next(display)? {
                Some(d) => d,
                None => {
                    self.frames = Compositor::open(&self.path)?;
                    self.frames.next(display)?.ok_or("empty GIF")?
                }
            };
            self.next += delay;
            changed = true;
        }
        if changed {
            self.rgb = fit_and_crop_rgb(&self.source, self.size.0, self.size.1, &self.crop);
        }
        Ok(&self.rgb)
    }
}

#[test]
fn streaming_loop_and_live_crop() {
    let path = std::env::temp_dir().join(format!("stream-{}.gif", std::process::id()));
    encode_gif_recording(&[vec![255, 0, 0], vec![0, 255, 0]], 1, 1, 10, &path).unwrap();
    let mut stream = GifStream::open(&path, 1, 1, Default::default()).unwrap();
    let t = stream.next;
    assert_eq!(stream.frame(t).unwrap(), [0, 255, 0]);
    stream.set_crop(CropSetting::default());
    assert_eq!(
        stream
            .frame(t + std::time::Duration::from_millis(100))
            .unwrap(),
        [255, 0, 0]
    );
    drop(stream);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn thousand_frame_gif_wraps_with_bounded_catchup() {
    let path = std::env::temp_dir().join(format!("long-stream-{}.gif", std::process::id()));
    let mut frames = vec![vec![255, 0, 0]; 1000];
    frames[999] = vec![0, 255, 0];
    encode_gif_recording(&frames, 1, 1, 10, &path).unwrap();
    let mut stream = GifStream::open(&path, 1, 1, Default::default()).unwrap();
    let start = stream.next;
    let behind = start + std::time::Duration::from_secs(30);
    stream.frame(behind).unwrap();
    assert_eq!(stream.next - start, std::time::Duration::from_millis(800));
    for _ in 8..998 {
        stream.frame(stream.next).unwrap();
    }
    assert_eq!(stream.frame(stream.next).unwrap(), [0, 255, 0]);
    assert_eq!(stream.frame(stream.next).unwrap(), [255, 0, 0]);
    drop(stream);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn transparent_subframes_disposal_delays_and_loop_match_reference() {
    use gif::DisposalMethod::*;
    let path = std::env::temp_dir().join(format!("disposal-{}.gif", std::process::id()));
    {
        let mut encoder = GifEncoder::new(
            File::create(&path).unwrap(),
            3,
            1,
            &[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255],
        )
        .unwrap();
        for (left, idx, dispose, delay) in [
            (0, vec![1, 1, 1], Keep, 2),
            (1, vec![2, 0], Previous, 4),
            (0, vec![3, 0], Background, 6),
            (2, vec![2], Keep, 8),
        ] {
            encoder
                .write_frame(&GifFrame {
                    left,
                    width: idx.len() as u16,
                    height: 1,
                    transparent: Some(0),
                    buffer: idx.into(),
                    dispose,
                    delay,
                    ..Default::default()
                })
                .unwrap();
        }
    }
    let expected = decode_gif_file(&path, 3, 1, &Default::default()).unwrap();
    let mut stream = GifStream::open(&path, 3, 1, Default::default()).unwrap();
    assert_eq!(stream.rgb, expected.frames[0].rgb);
    for i in 1..=8 {
        let t = stream.next;
        let frame = &expected.frames[i % 4];
        assert_eq!(stream.frame(t).unwrap(), frame.rgb);
        assert_eq!((stream.next - t).as_millis(), u128::from(frame.delay_ms));
    }
    drop(stream);
    std::fs::remove_file(path).unwrap();
}
