//! Unified render pipeline combining Track A JSON OSD themes, Track B `.mirx` themes,
//! image/GIF backgrounds, and live Win32 desktop region capture.

use std::path::PathBuf;
use std::time::Instant;

use aigo_media::{
    decode_gif_file, decode_video_frames_via_ffmpeg, fit_and_crop_rgb, AnimatedPlayer,
    CaptureRegion, CropSetting, ScreenCapturer,
};
#[cfg(windows)]
use aigo_media::LoopingVideoPlayer;
use aigo_telemetry::{TelemetrySnapshot, TempUnit};

use crate::mirui_headless::{encode_frame_jpeg, MiruiHeadlessSurface};
use crate::mirx_host::MirxThemeManager;
use crate::theme::{preset_cyber_telemetry, BackgroundSpec, ThemeManifest};

/// Output frame produced by [`RenderEngine::render_frame`].
#[derive(Debug, Clone)]
pub struct RenderedFrame {
    pub width: u16,
    pub height: u16,
    /// Unrotated RGB888 canvas for desktop live preview mirror.
    pub rgb: Vec<u8>,
    /// Encoded baseline `SOF0` JPEG (rotated as configured) ready for `DataFrameTLV`.
    pub jpeg: Vec<u8>,
    pub quality: u8,
    pub render_ms: f64,
    pub mirx_fallback_notice: Option<String>,
}

/// Active theme source for [`RenderEngine`].
#[derive(Debug, Clone)]
pub enum ActiveThemeSource {
    Json(ThemeManifest),
    Mirx(PathBuf),
}

/// Stateful render engine hosting `mirui 0.64` headless + `mirvm 0.64` `.mirx` manager.
pub struct RenderEngine {
    surface: MiruiHeadlessSurface,
    active_theme: ThemeManifest,
    mirx: MirxThemeManager,
    static_src_img: Option<image::DynamicImage>,
    static_bg_rgb: Option<Vec<u8>>,
    animated_bg: Option<AnimatedPlayer>,
    #[cfg(windows)]
    video_bg: Option<LoopingVideoPlayer>,
    capturer: Option<ScreenCapturer>,
    rotation_override: Option<u16>,
    jpeg_quality: u8,
    video_fps: u8,
}

impl RenderEngine {
    pub fn new(theme: ThemeManifest, mirx_search_dirs: Vec<PathBuf>) -> Self {
        let surface = MiruiHeadlessSurface::new(theme.width, theme.height);
        let mut engine = Self {
            surface,
            active_theme: theme,
            mirx: MirxThemeManager::new(mirx_search_dirs),
            static_src_img: None,
            static_bg_rgb: None,
            animated_bg: None,
            #[cfg(windows)]
            video_bg: None,
            capturer: None,
            rotation_override: None,
            jpeg_quality: 85,
            video_fps: 24,
        };
        let _ = engine.reload_background();
        engine
    }

    pub fn active_theme(&self) -> &ThemeManifest {
        &self.active_theme
    }

    pub fn mirx_manager(&self) -> &MirxThemeManager {
        &self.mirx
    }

    pub fn mirx_manager_mut(&mut self) -> &mut MirxThemeManager {
        &mut self.mirx
    }

    pub fn set_rotation_override(&mut self, rotation: Option<u16>) {
        self.rotation_override = rotation;
    }

    pub fn set_jpeg_quality(&mut self, quality: u8) {
        self.jpeg_quality = quality.clamp(55, 95);
    }

    pub fn set_video_fps(&mut self, fps: u8) {
        self.video_fps = fps.clamp(5, 30);
    }

    pub fn video_fps(&self) -> u8 {
        self.video_fps
    }

    pub fn apply_theme(&mut self, theme: ThemeManifest) -> Result<(), String> {
        self.mirx.unload();
        let bg_changed = self.active_theme.background != theme.background;
        let same_media_only_crop = match (&self.active_theme.background, &theme.background) {
            (BackgroundSpec::Image { path: p1, .. }, BackgroundSpec::Image { path: p2, crop })
            | (BackgroundSpec::Video { path: p1, .. }, BackgroundSpec::Video { path: p2, crop }) => {
                p1 == p2 && !self.update_media_crop_inner(crop.clone()).is_err()
            }
            _ => false,
        };
        if same_media_only_crop {
            self.active_theme = theme;
            return Ok(());
        }
        self.active_theme = theme;
        if bg_changed {
            self.reload_background()
        } else {
            Ok(())
        }
    }

    pub fn current_media_crop(&self) -> CropSetting {
        match &self.active_theme.background {
            BackgroundSpec::Image { crop, .. }
            | BackgroundSpec::Gif { crop, .. }
            | BackgroundSpec::Video { crop, .. } => crop.clone(),
            _ => CropSetting::default(),
        }
    }

    /// Updates zoom/pan/fit/rotation live without restarting the video decoder or reloading disk!
    pub fn update_media_crop(&mut self, crop: CropSetting) -> Result<(), String> {
        match &mut self.active_theme.background {
            BackgroundSpec::Image { crop: c, .. } => *c = crop.clone(),
            BackgroundSpec::Gif { crop: c, .. } => *c = crop.clone(),
            BackgroundSpec::Video { crop: c, .. } => *c = crop.clone(),
            _ => return Ok(()),
        }
        self.update_media_crop_inner(crop)
    }

    fn update_media_crop_inner(&mut self, crop: CropSetting) -> Result<(), String> {
        let tw = self.active_theme.width as u32;
        let th = self.active_theme.height as u32;
        match self.active_theme.background.clone() {
            BackgroundSpec::Image { path, .. } => {
                if let Some(ref img) = self.static_src_img {
                    self.static_bg_rgb = Some(fit_and_crop_rgb(img, tw, th, &crop));
                    return Ok(());
                }
                let img = image::open(&path)
                    .map_err(|e| format!("failed to load background image '{path}': {e}"))?;
                self.static_bg_rgb = Some(fit_and_crop_rgb(&img, tw, th, &crop));
                self.static_src_img = Some(img);
                Ok(())
            }
            BackgroundSpec::Video { .. } => {
                #[cfg(windows)]
                if let Some(ref mut video) = self.video_bg {
                    video.set_crop(crop);
                    return Ok(());
                }
                Ok(())
            }
            BackgroundSpec::Gif { path, .. } => {
                let media = decode_gif_file(PathBuf::from(&path).as_path(), tw, th, &crop)?;
                self.animated_bg = Some(AnimatedPlayer::new(media));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn load_mirx_theme(&mut self, path: PathBuf) -> Result<(), String> {
        self.mirx.load_file(&path)?;
        Ok(())
    }

    pub fn unload_mirx(&mut self) {
        self.mirx.unload();
    }

    pub fn start_screen_capture(&mut self, region: CaptureRegion) -> Result<(), String> {
        let cap = ScreenCapturer::new(region)?;
        self.static_bg_rgb = None;
        self.animated_bg = None;
        #[cfg(windows)]
        {
            self.video_bg = None;
        }
        self.capturer = Some(cap);
        self.active_theme.background = BackgroundSpec::ScreenCapture { region };
        self.active_theme.target_fps = 24;
        Ok(())
    }

    pub fn stop_screen_capture(&mut self) {
        self.capturer = None;
        if matches!(
            self.active_theme.background,
            BackgroundSpec::ScreenCapture { .. }
        ) {
            self.active_theme.background = preset_cyber_telemetry().background;
            self.active_theme.target_fps = 2;
        }
    }

    pub fn is_capturing(&self) -> bool {
        self.capturer.is_some()
    }

    pub fn is_playing_video(&self) -> bool {
        #[cfg(windows)]
        if self.video_bg.is_some() {
            return true;
        }
        self.animated_bg.is_some()
    }

    /// Returns the telemetry collectors required by the active theme (`ALL` when `.mirx` is loaded).
    pub fn required_telemetry_mask(&self) -> aigo_telemetry::TelemetryMask {
        if self.mirx.active().is_some() {
            aigo_telemetry::TelemetryMask::ALL
        } else {
            self.active_theme.required_telemetry_mask()
        }
    }

    /// Suggested adaptive frame cadence in FPS.
    pub fn target_fps(&self) -> u8 {
        if self.capturer.is_some() || self.animated_bg.is_some() {
            return self.video_fps.clamp(5, 30);
        }
        #[cfg(windows)]
        if self.video_bg.is_some() {
            return self.video_fps.clamp(5, 30);
        }
        if self.mirx.active().is_some() {
            return 10;
        }
        self.active_theme.target_fps.clamp(1, 30)
    }

    /// Renders one complete frame (preview RGB + encoded JPEG) for the current theme.
    pub fn render_frame(
        &mut self,
        snap: &TelemetrySnapshot,
        history: &[TelemetrySnapshot],
        unit: TempUnit,
    ) -> Result<RenderedFrame, String> {
        let t0 = Instant::now();
        let mut fallback_notice = None;
        if self.mirx.active().is_some() {
            if let Err(err) = self.mirx.poll_hot_reload() {
                fallback_notice = Some(err);
            }
        } else if let Some(err) = self.mirx.last_error() {
            fallback_notice = Some(err.to_string());
        }

        let tw = self.active_theme.width as u32;
        let th = self.active_theme.height as u32;

        // Fetch live background frame if screen capture, looping video, or GIF animation is active.
        let mut video_notice: Option<String> = None;
        let dynamic_bg = if let Some(ref mut cap) = self.capturer {
            cap.capture_rgb(tw, th).ok()
        } else if let Some(ref mut anim) = self.animated_bg {
            Some(anim.current_frame().to_vec())
        } else {
            #[cfg(windows)]
            {
                if let Some(ref mut video) = self.video_bg {
                    match video.next_frame() {
                        Ok(rgb) => Some(rgb.to_vec()),
                        Err(e) => {
                            video_notice = Some(format!("Video loop error: {e}"));
                            None
                        }
                    }
                } else {
                    None
                }
            }
            #[cfg(not(windows))]
            {
                None
            }
        };
        if fallback_notice.is_none() {
            fallback_notice = video_notice;
        }

        let bg_ref = dynamic_bg
            .as_deref()
            .or(self.static_bg_rgb.as_deref());

        let rgb = if self.mirx.active().is_some() {
            match self.mirx.render_frame(
                self.active_theme.width,
                self.active_theme.height,
                snap,
                unit,
                bg_ref,
            ) {
                Ok(mirx_rgb) => mirx_rgb,
                Err(err) => {
                    fallback_notice = Some(err);
                    self.surface
                        .render_theme(&self.active_theme, snap, history, unit, bg_ref)
                }
            }
        } else {
            self.surface
                .render_theme(&self.active_theme, snap, history, unit, bg_ref)
        };

        let rotation = self.rotation_override.unwrap_or(self.active_theme.rotation);
        let streaming = self.is_playing_video() || self.is_capturing();
        let effective_quality = if streaming && self.video_fps >= 24 {
            self.jpeg_quality.min(75)
        } else if streaming {
            self.jpeg_quality.min(82)
        } else {
            self.jpeg_quality
        };
        let (jpeg, quality) = encode_frame_jpeg(
            &rgb,
            self.active_theme.width,
            self.active_theme.height,
            rotation,
            effective_quality,
        )?;

        Ok(RenderedFrame {
            width: self.active_theme.width,
            height: self.active_theme.height,
            rgb,
            jpeg,
            quality,
            render_ms: t0.elapsed().as_secs_f64() * 1000.0,
            mirx_fallback_notice: fallback_notice,
        })
    }

    fn reload_background(&mut self) -> Result<(), String> {
        self.static_src_img = None;
        self.static_bg_rgb = None;
        self.animated_bg = None;
        #[cfg(windows)]
        {
            self.video_bg = None;
        }
        self.capturer = None;

        let tw = self.active_theme.width as u32;
        let th = self.active_theme.height as u32;

        match self.active_theme.background.clone() {
            BackgroundSpec::Solid { .. } | BackgroundSpec::Gradient { .. } => Ok(()),
            BackgroundSpec::Image { path, crop } => {
                let img = image::open(&path)
                    .map_err(|e| format!("failed to load background image '{path}': {e}"))?;
                self.static_bg_rgb = Some(fit_and_crop_rgb(&img, tw, th, &crop));
                self.static_src_img = Some(img);
                Ok(())
            }
            BackgroundSpec::Gif { path, crop } => {
                let media = decode_gif_file(PathBuf::from(&path).as_path(), tw, th, &crop)?;
                self.animated_bg = Some(AnimatedPlayer::new(media));
                Ok(())
            }
            BackgroundSpec::Video { path, crop } => {
                let p = PathBuf::from(&path);
                #[cfg(windows)]
                {
                    match LoopingVideoPlayer::open(&p, tw, th) {
                        Ok(mut player) => {
                            player.set_crop(crop);
                            self.video_bg = Some(player);
                            return Ok(());
                        }
                        Err(mf_err) => {
                            if let Ok(media) = decode_video_frames_via_ffmpeg(&p, tw, th, 15, 300) {
                                self.animated_bg = Some(AnimatedPlayer::new(media));
                                return Ok(());
                            }
                            return Err(format!("无法解码视频 ({mf_err})"));
                        }
                    }
                }
                #[cfg(not(windows))]
                {
                    let media = decode_video_frames_via_ffmpeg(&p, tw, th, 15, 300)?;
                    self.animated_bg = Some(AnimatedPlayer::new(media));
                    Ok(())
                }
            }
            BackgroundSpec::ScreenCapture { region } => {
                self.capturer = Some(ScreenCapturer::new(region)?);
                Ok(())
            }
        }
    }

    /// Convenience helper setting a static image background with crop settings.
    pub fn set_image_background(&mut self, path: String, crop: CropSetting) -> Result<(), String> {
        self.active_theme.background = BackgroundSpec::Image { path, crop };
        self.reload_background()
    }

    /// Convenience helper setting an infinitely looping GIF background.
    pub fn set_gif_background(&mut self, path: String, crop: CropSetting) -> Result<(), String> {
        self.active_theme.background = BackgroundSpec::Gif { path, crop };
        self.reload_background()
    }

    /// Convenience helper setting an infinitely looping video background (Windows Media Foundation).
    pub fn set_video_background(&mut self, path: String, crop: CropSetting) -> Result<(), String> {
        self.active_theme.background = BackgroundSpec::Video { path, crop };
        self.reload_background()
    }

    /// Restores the default dark gradient background and stops any image/GIF/video/capture playback.
    pub fn clear_media_background(&mut self) {
        self.active_theme.background = preset_cyber_telemetry().background;
        self.active_theme.target_fps = 2;
        let _ = self.reload_background();
    }

    /// Shows or hides the OSD telemetry overlay on top of media backgrounds.
    pub fn set_osd_enabled(&mut self, enabled: bool) {
        self.active_theme.osd_enabled = enabled;
    }
}
