//! Media loading, cropping, GIF animation/recording, optional FFmpeg bridge,
//! Win32 screen capture, and persistent library store.

#[cfg(windows)]
pub mod capture;
pub mod crop;
pub mod ffmpeg;
pub mod gif_player;
pub mod library;
#[cfg(windows)]
pub mod mf_video;
pub mod storage;

#[cfg(windows)]
pub use capture::{enumerate_monitors, CaptureRegion, MonitorInfo, ScreenCapturer};
pub use crop::{fit_and_crop_rgb, generate_thumbnail_png, CropSetting, FitMode};
pub use ffmpeg::{decode_video_frames_via_ffmpeg, detect_ffmpeg};
pub use gif_player::{
    decode_gif_file, encode_gif_recording, AnimatedMedia, AnimatedPlayer, DecodedFrame,
};
pub use library::{MediaItem, MediaKind, MediaLibrary};
#[cfg(windows)]
pub use mf_video::LoopingVideoPlayer;

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, RgbImage};

    #[test]
    fn crop_and_rotate_produce_exact_target_dimensions() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_fn(400, 200, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        }));
        for fit in [FitMode::Cover, FitMode::Contain, FitMode::Stretch] {
            for rot in [0u16, 90, 180, 270] {
                let crop = CropSetting {
                    fit,
                    zoom: 1.2,
                    offset_x: 0.1,
                    offset_y: -0.1,
                    rotation: rot,
                };
                let rgb = fit_and_crop_rgb(&img, 320, 320, &crop);
                assert_eq!(rgb.len(), 320 * 320 * 3);
            }
        }
        let thumb = generate_thumbnail_png(&img, 96).expect("thumbnail png");
        assert!(thumb.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn gif_encode_decode_roundtrip() {
        let tmp = std::env::temp_dir().join("aigo_media_test_roundtrip.gif");
        let f1 = vec![255u8; 32 * 32 * 3];
        let mut f2 = vec![0u8; 32 * 32 * 3];
        for px in f2.as_chunks_mut::<3>().0 {
            px[0] = 0;
            px[1] = 200;
            px[2] = 255;
        }
        encode_gif_recording(&[f1, f2], 32, 32, 10, &tmp).expect("encode gif");
        let decoded = decode_gif_file(&tmp, 32, 32, &CropSetting::default()).expect("decode gif");
        assert_eq!(decoded.frames.len(), 2);
        assert_eq!(decoded.frames[0].rgb.len(), 32 * 32 * 3);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn media_library_import_and_persist() {
        let dir = std::env::temp_dir().join("aigo_media_lib_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src_img = dir.join("sample.png");
        let img = RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 4, y as u8 * 5, 90]));
        img.save(&src_img).unwrap();

        let mut lib = MediaLibrary::load_or_create(dir.join("lib")).unwrap();
        let item = lib.import_file(&src_img, CropSetting::default()).unwrap();
        assert_eq!(item.kind, MediaKind::Image);
        assert_eq!(item.width, 64);
        assert!(item.thumbnail_path.as_ref().unwrap().exists());

        let reloaded = MediaLibrary::load_or_create(dir.join("lib")).unwrap();
        assert_eq!(reloaded.list_items().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(all(windows, feature = "desktop-test"))]
    #[test]
    fn monitor_enumeration_and_screen_capture_sanity() {
        let monitors = enumerate_monitors();
        assert!(!monitors.is_empty());
        let region = CaptureRegion {
            x: monitors[0].x,
            y: monitors[0].y,
            width: 160,
            height: 160,
        };
        let mut cap = ScreenCapturer::new(region).expect("create capturer");
        let rgb = cap.capture_rgb(320, 320).expect("capture frame");
        assert_eq!(rgb.len(), 320 * 320 * 3);
    }
}
