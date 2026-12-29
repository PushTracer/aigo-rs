//! Unified render pipeline combining Track A JSON OSD themes, Track B `.mirx` themes,
//! image/GIF backgrounds, and live Win32 desktop region capture.

use std::path::PathBuf;
use std::time::Instant;

#[cfg(windows)]
use aigo_media::LoopingVideoPlayer;
use aigo_media::{
    fit_and_crop_rgb, gif_player::GifStream, AnimatedPlayer, CaptureRegion, CropSetting,
    ScreenCapturer,
};
use aigo_telemetry::{TelemetrySnapshot, TempUnit};

use crate::mirui_headless::{encode_reusing, MiruiHeadlessSurface};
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
    pub decode_ms: f64,
    pub compose_ms: f64,
    pub encode_ms: f64,
    pub mirx_fallback_notice: Option<String>,
}

/// Active theme source for [`RenderEngine`].
#[derive(Debug, Clone)]
pub enum ActiveThemeSource {
    Json(ThemeManifest),
    Mirx(PathBuf),
}

/// Stateful render engine hosting `mirui 0.65` headless + `mirvm 0.65` `.mirx` manager.
pub struct RenderEngine {
    surface: MiruiHeadlessSurface,
    active_theme: ThemeManifest,
    mirx: MirxThemeManager,
    last_module_check: Option<Instant>,
    static_src_img: Option<image::DynamicImage>,
    static_bg_rgb: Option<Vec<u8>>,
    animated_bg: Option<AnimatedPlayer>,
    gif: Option<GifStream>,
    #[cfg(windows)]
    video_bg: Option<LoopingVideoPlayer>,
    capturer: Option<ScreenCapturer>,
    rotation_override: Option<u16>,
    jpeg_quality: u8,
    temperature_warning: bool,
    video_fps: u8,
}

/// One prepared background. Validation and first decode happen before the
/// current display changes. A prepared stream can only be installed once.
pub struct PreparedMedia {
    size: (u16, u16),
    background: BackgroundSpec,
    pixels: Pixels,
}

enum Pixels {
    Still(image::DynamicImage, Vec<u8>),
    Gif(Box<GifStream>),
    #[cfg(windows)]
    Video(Box<LoopingVideoPlayer>),
    Clip(aigo_media::AnimatedMedia),
}

impl PreparedMedia {
    pub fn load(
        path: &std::path::Path,
        crop: CropSetting,
        size: (u16, u16),
    ) -> Result<Self, String> {
        Self::load_cancellable(path, crop, size, &|| false)
    }
    pub fn load_cancellable(
        path: &std::path::Path,
        crop: CropSetting,
        size: (u16, u16),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        use aigo_media::MediaKind;
        let name = path.to_str().ok_or("invalid file name")?.to_owned();
        let background = match MediaKind::from_path(path) {
            Some(MediaKind::Image) => BackgroundSpec::Image { path: name, crop },
            Some(MediaKind::Gif) => BackgroundSpec::Gif { path: name, crop },
            Some(MediaKind::Video) => BackgroundSpec::Video { path: name, crop },
            None => return Err("unsupported media".into()),
        };
        let mut check = preset_cyber_telemetry();
        (check.width, check.height) = size;
        check.background = background.clone();
        check.validate()?;
        if cancelled() {
            return Err("decode cancelled".into());
        }
        let pixels = Pixels::decode(&background, size, cancelled)?;
        Ok(Self {
            size,
            background,
            pixels,
        })
    }
}
impl Pixels {
    fn decode(
        background: &BackgroundSpec,
        size: (u16, u16),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, String> {
        let (w, h) = (u32::from(size.0), u32::from(size.1));
        match background {
            BackgroundSpec::Image { path, crop } => {
                let img = aigo_media::crop::open_image(std::path::Path::new(path))?;
                if cancelled() {
                    return Err("decode cancelled".into());
                }
                let rgb = fit_and_crop_rgb(&img, w, h, crop);
                Ok(Self::Still(img, rgb))
            }
            BackgroundSpec::Gif { path, crop } => Ok(Self::Gif(Box::new(GifStream::open(
                std::path::Path::new(path),
                w,
                h,
                crop.clone(),
            )?))),
            BackgroundSpec::Video { path, crop } => {
                let p = std::path::Path::new(path);
                #[cfg(windows)]
                let native_error = match LoopingVideoPlayer::open(p, w, h) {
                    Ok(mut player) => {
                        player.set_crop(crop.clone());
                        player.next_frame()?;
                        return Ok(Self::Video(Box::new(player)));
                    }
                    Err(e) => e,
                };
                #[cfg(not(windows))]
                let native_error = "no native video backend";
                aigo_media::ffmpeg::decode_cancellable(p, w, h, 15, 300, cancelled)
                    .map(Self::Clip)
                    .map_err(|e| format!("{native_error} / {e}"))
            }
            _ => Err("expected file background".into()),
        }
    }
}

/// One suspended local view across all automatic scene changes. Keeping its
/// decoder avoids reopening the original file on the render thread on exit.
#[derive(Default)]
pub struct SceneBackup(Option<(Box<RenderEngine>, Instant)>);

impl SceneBackup {
    pub fn apply(
        &mut self,
        engine: &mut RenderEngine,
        preset: ThemeManifest,
        media: Option<PreparedMedia>,
    ) -> Result<(), String> {
        if engine.is_capturing() || engine.mirx_manager().active().is_some() {
            return Err("automatic scenes unavailable".into());
        }
        let mut theme = preset;
        if let Some(ref image) = media {
            theme.background = image.background.clone();
        }
        if !matches!(
            theme.background,
            BackgroundSpec::Solid { .. } | BackgroundSpec::Gradient { .. }
        ) && media.is_none()
        {
            return Err("scene requires prepared media".into());
        }
        let candidate = RenderEngine::build(theme, vec![], media)?;
        let previous = engine.commit_candidate(candidate);
        if self.0.is_none() {
            self.0 = Some((Box::new(previous), Instant::now()));
        }
        Ok(())
    }

    pub fn restore(&mut self, engine: &mut RenderEngine) -> bool {
        let Some((mut saved, since)) = self.0.take() else {
            return false;
        };
        if let Some(gif) = &mut saved.gif {
            gif.start_playback();
        }
        #[cfg(windows)]
        if let Some(video) = &mut saved.video_bg {
            video.resume_after_pause(since.elapsed());
        }
        #[cfg(not(windows))]
        let _ = since;
        engine.commit_candidate(*saved);
        true
    }
}

impl RenderEngine {
    pub fn new(theme: ThemeManifest, mirx_search_dirs: Vec<PathBuf>) -> Self {
        Self::try_new(theme, mirx_search_dirs.clone()).unwrap_or_else(|e| {
            eprintln!("Theme unavailable, restoring built-in theme: {e}");
            Self::try_new(preset_cyber_telemetry(), mirx_search_dirs).expect("valid built-in theme")
        })
    }

    pub fn try_new(theme: ThemeManifest, mirx_search_dirs: Vec<PathBuf>) -> Result<Self, String> {
        Self::build(theme, mirx_search_dirs, None)
    }

    fn build(
        theme: ThemeManifest,
        mirx_search_dirs: Vec<PathBuf>,
        prepared: Option<PreparedMedia>,
    ) -> Result<Self, String> {
        theme.validate()?;
        let surface = MiruiHeadlessSurface::new(theme.width, theme.height);
        let mut engine = Self {
            surface,
            active_theme: theme,
            mirx: MirxThemeManager::new(mirx_search_dirs),
            last_module_check: None,
            static_src_img: None,
            static_bg_rgb: None,
            animated_bg: None,
            gif: None,
            #[cfg(windows)]
            video_bg: None,
            capturer: None,
            rotation_override: None,
            jpeg_quality: 85,
            temperature_warning: false,
            video_fps: 24,
        };
        if let Some(image) = prepared {
            if image.size != (engine.active_theme.width, engine.active_theme.height)
                || image.background != engine.active_theme.background
            {
                return Err("media no longer matches the theme".into());
            }
            engine.install(image.pixels)?;
        } else {
            engine.reload_background()?;
        }
        let first = engine.render_frame(&TelemetrySnapshot::default(), &[], TempUnit::Celsius)?;
        if let Some(e) = first.mirx_fallback_notice {
            return Err(e);
        }
        Ok(engine)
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

    /// The alert affects only the rendered image, including the preview and JPEG.
    pub fn set_temperature_warning(&mut self, alert: bool) {
        self.temperature_warning = alert;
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
        theme.validate()?;
        if theme.background == self.active_theme.background
            && (theme.width, theme.height) == (self.active_theme.width, self.active_theme.height)
        {
            self.active_theme = theme;
            self.mirx.unload();
            return Ok(());
        }
        self.commit_candidate(Self::try_new(theme, vec![])?);
        Ok(())
    }

    pub fn apply_prepared_media(&mut self, image: PreparedMedia) -> Result<(), String> {
        let mut theme = self.active_theme.clone();
        theme.background = image.background.clone();
        self.commit_candidate(Self::build(theme, vec![], Some(image))?);
        Ok(())
    }

    fn commit_candidate(&mut self, mut candidate: Self) -> Self {
        candidate.temperature_warning = self.temperature_warning;
        candidate.rotation_override = self.rotation_override;
        candidate.jpeg_quality = self.jpeg_quality;
        candidate.video_fps = self.video_fps;
        std::mem::swap(&mut candidate.mirx, &mut self.mirx);
        candidate.mirx.unload();
        std::mem::replace(self, candidate)
    }

    fn change_background(&mut self, background: BackgroundSpec) -> Result<(), String> {
        let mut next = self.active_theme.clone();
        next.background = background;
        self.apply_theme(next)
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
        self.update_media_crop_inner(crop.clone())?;
        match &mut self.active_theme.background {
            BackgroundSpec::Image { crop: c, .. } => *c = crop.clone(),
            BackgroundSpec::Gif { crop: c, .. } => *c = crop.clone(),
            BackgroundSpec::Video { crop: c, .. } => *c = crop.clone(),
            _ => return Ok(()),
        }
        Ok(())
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
                let img = aigo_media::crop::open_image(std::path::Path::new(&path))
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
                if let Some(gif) = &mut self.gif {
                    gif.set_crop(crop);
                } else {
                    self.gif = Some(GifStream::open(std::path::Path::new(&path), tw, th, crop)?);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn load_mirx_theme(&mut self, path: PathBuf) -> Result<(), String> {
        self.mirx.load_file(&path)?;
        self.last_module_check = None;
        Ok(())
    }

    pub fn unload_mirx(&mut self) {
        self.mirx.unload();
    }

    pub fn start_screen_capture(&mut self, region: CaptureRegion) -> Result<(), String> {
        let cap = ScreenCapturer::new(region)?;
        self.static_bg_rgb = None;
        self.animated_bg = None;
        self.gif = None;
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

    #[cfg(windows)]
    pub fn using_media_foundation(&self) -> bool {
        self.video_bg.is_some()
    }

    pub fn is_playing_video(&self) -> bool {
        #[cfg(windows)]
        if self.video_bg.is_some() {
            return true;
        }
        self.gif.is_some() || self.animated_bg.is_some()
    }

    /// Returns the telemetry collectors required by the active theme (legacy modules use `ALL`).
    pub fn required_telemetry_mask(&self) -> aigo_telemetry::TelemetryMask {
        if self.mirx.active().is_some() && !self.mirx.paused() {
            self.mirx.telemetry_mask()
        } else {
            self.active_theme.required_telemetry_mask()
        }
    }

    /// Suggested adaptive frame cadence in FPS.
    pub fn target_fps(&self) -> u8 {
        if self.capturer.is_some() || self.gif.is_some() || self.animated_bg.is_some() {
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
        self.render_reusing(snap, history, unit, Vec::new(), Vec::new())
    }

    /// Buffers must be owned by the caller. Never borrow a displayed or in-flight frame.
    pub fn render_reusing(
        &mut self,
        snap: &TelemetrySnapshot,
        history: &[TelemetrySnapshot],
        unit: TempUnit,
        rgb_buffer: Vec<u8>,
        jpeg_buffer: Vec<u8>,
    ) -> Result<RenderedFrame, String> {
        let t0 = Instant::now();
        let mut fallback_notice = None;
        if self.mirx.active().is_some() {
            // Do not issue synchronous metadata calls at video frame rate.
            if self
                .last_module_check
                .is_none_or(|last| t0.duration_since(last) >= std::time::Duration::from_millis(250))
            {
                self.last_module_check = Some(t0);
                if let Err(err) = self.mirx.poll_hot_reload() {
                    fallback_notice = Some(err);
                }
            }
        } else if let Some(err) = self.mirx.last_error() {
            fallback_notice = Some(err.to_string());
        }

        let tw = self.active_theme.width as u32;
        let th = self.active_theme.height as u32;

        // Fetch live background frame if screen capture, looping video, or GIF animation is active.
        let mut video_notice: Option<String> = None;
        let dynamic_bg = if let Some(ref mut cap) = self.capturer {
            Some(cap.capture_frame(tw, th)?)
        } else if let Some(gif) = &mut self.gif {
            Some(gif.frame(t0)?)
        } else if let Some(ref mut anim) = self.animated_bg {
            Some(anim.current_frame())
        } else {
            #[cfg(windows)]
            {
                if let Some(ref mut video) = self.video_bg {
                    match video.next_frame() {
                        Ok(rgb) => Some(rgb),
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

        let bg_ref = dynamic_bg.or(self.static_bg_rgb.as_deref());

        let decoded = Instant::now();
        // Continue polling above for a corrected module. During suspension draw
        // the fallback directly into the caller's reusable RGB buffer.
        if self.mirx.paused() && fallback_notice.is_none() {
            fallback_notice = Some("VM paused after three failures".into());
        }
        let mut rgb = if self.mirx.active().is_some() && !self.mirx.paused() {
            match self.mirx.render_reusing(
                (self.active_theme.width, self.active_theme.height),
                snap,
                unit,
                bg_ref,
                rgb_buffer,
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
                .render_reusing(&self.active_theme, snap, history, unit, bg_ref, rgb_buffer)
        };

        if self.temperature_warning {
            for row in rgb.chunks_exact_mut(tw as usize * 3).take(4) {
                for pixel in row.as_chunks_mut::<3>().0 {
                    pixel.copy_from_slice(&[255, 76, 44]);
                }
            }
        }
        let composed = Instant::now();
        let rotation = self.rotation_override.unwrap_or(self.active_theme.rotation);
        let streaming = self.is_playing_video() || self.is_capturing();
        let effective_quality = if streaming && self.video_fps >= 24 {
            self.jpeg_quality.min(75)
        } else if streaming {
            self.jpeg_quality.min(82)
        } else {
            self.jpeg_quality
        };
        let (jpeg, quality) = encode_reusing(
            &rgb,
            self.active_theme.width,
            self.active_theme.height,
            rotation,
            effective_quality,
            jpeg_buffer,
        )?;

        Ok(RenderedFrame {
            width: self.active_theme.width,
            height: self.active_theme.height,
            rgb,
            jpeg,
            quality,
            decode_ms: (decoded - t0).as_secs_f64() * 1000.,
            compose_ms: (composed - decoded).as_secs_f64() * 1000.,
            encode_ms: composed.elapsed().as_secs_f64() * 1000.,
            render_ms: t0.elapsed().as_secs_f64() * 1000.0,
            mirx_fallback_notice: fallback_notice,
        })
    }

    fn install(&mut self, pixels: Pixels) -> Result<(), String> {
        match pixels {
            Pixels::Still(source, rgb) => {
                self.static_src_img = Some(source);
                self.static_bg_rgb = Some(rgb);
            }
            Pixels::Gif(mut stream) => {
                stream.start_playback();
                self.gif = Some(*stream);
            }
            #[cfg(windows)]
            Pixels::Video(mut player) => {
                player.start_playback()?;
                self.video_bg = Some(*player);
            }
            Pixels::Clip(clip) => self.animated_bg = Some(AnimatedPlayer::new(clip)),
        }
        Ok(())
    }

    fn reload_background(&mut self) -> Result<(), String> {
        self.static_src_img = None;
        self.static_bg_rgb = None;
        self.animated_bg = None;
        self.gif = None;
        #[cfg(windows)]
        {
            self.video_bg = None;
        }
        self.capturer = None;

        match self.active_theme.background.clone() {
            BackgroundSpec::Solid { .. } | BackgroundSpec::Gradient { .. } => Ok(()),
            file @ (BackgroundSpec::Image { .. }
            | BackgroundSpec::Gif { .. }
            | BackgroundSpec::Video { .. }) => self.install(Pixels::decode(
                &file,
                (self.active_theme.width, self.active_theme.height),
                &|| false,
            )?),
            BackgroundSpec::ScreenCapture { region } => {
                self.capturer = Some(ScreenCapturer::new(region)?);
                Ok(())
            }
        }
    }

    /// Convenience helper setting a static image background with crop settings.
    pub fn set_image_background(&mut self, path: String, crop: CropSetting) -> Result<(), String> {
        self.change_background(BackgroundSpec::Image { path, crop })
    }

    /// Convenience helper setting an infinitely looping GIF background.
    pub fn set_gif_background(&mut self, path: String, crop: CropSetting) -> Result<(), String> {
        self.change_background(BackgroundSpec::Gif { path, crop })
    }

    /// Convenience helper setting an infinitely looping video background (Windows Media Foundation).
    pub fn set_video_background(&mut self, path: String, crop: CropSetting) -> Result<(), String> {
        self.change_background(BackgroundSpec::Video { path, crop })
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
