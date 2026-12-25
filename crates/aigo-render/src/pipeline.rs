//! Unified render pipeline combining Track A JSON OSD themes, Track B `.mirx` themes,
//! image/GIF backgrounds, and live Win32 desktop region capture.

use std::path::PathBuf;
use std::time::Instant;

use aigo_media::{
    decode_gif_file, fit_and_crop_rgb, AnimatedPlayer, CaptureRegion, CropSetting, ScreenCapturer,
};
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
    static_bg_rgb: Option<Vec<u8>>,
    animated_bg: Option<AnimatedPlayer>,
    capturer: Option<ScreenCapturer>,
    rotation_override: Option<u16>,
    jpeg_quality: u8,
}

impl RenderEngine {
    pub fn new(theme: ThemeManifest, mirx_search_dirs: Vec<PathBuf>) -> Self {
        let surface = MiruiHeadlessSurface::new(theme.width, theme.height);
        let mut engine = Self {
            surface,
            active_theme: theme,
            mirx: MirxThemeManager::new(mirx_search_dirs),
            static_bg_rgb: None,
            animated_bg: None,
            capturer: None,
            rotation_override: None,
            jpeg_quality: 85,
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

    pub fn apply_theme(&mut self, theme: ThemeManifest) -> Result<(), String> {
        self.mirx.unload();
        self.active_theme = theme;
        self.reload_background()
    }

    pub fn load_mirx_theme(&mut self, path: PathBuf) -> Result<(), String> {
        self.mirx.load_file(&path)?;
        Ok(())
    }

    pub fn start_screen_capture(&mut self, region: CaptureRegion) -> Result<(), String> {
        let cap = ScreenCapturer::new(region)?;
        self.static_bg_rgb = None;
        self.animated_bg = None;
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

    /// Suggested adaptive frame cadence in milliseconds.
    pub fn target_fps(&self) -> u8 {
        if self.capturer.is_some() || self.animated_bg.is_some() {
            24
        } else {
            self.active_theme.target_fps.clamp(1, 30)
        }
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

        // Fetch live background frame if screen capture or GIF animation is active.
        let dynamic_bg = if let Some(ref mut cap) = self.capturer {
            cap.capture_rgb(tw, th).ok()
        } else if let Some(ref mut anim) = self.animated_bg {
            Some(anim.current_frame().to_vec())
        } else {
            None
        };

        let bg_ref = dynamic_bg
            .as_deref()
            .or(self.static_bg_rgb.as_deref());

        let rgb = self
            .surface
            .render_theme(&self.active_theme, snap, history, unit, bg_ref);

        let rotation = self.rotation_override.unwrap_or(self.active_theme.rotation);
        let (jpeg, quality) = encode_frame_jpeg(
            &rgb,
            self.active_theme.width,
            self.active_theme.height,
            rotation,
            self.jpeg_quality,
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
        self.static_bg_rgb = None;
        self.animated_bg = None;
        self.capturer = None;

        let tw = self.active_theme.width as u32;
        let th = self.active_theme.height as u32;

        match self.active_theme.background.clone() {
            BackgroundSpec::Solid { .. } | BackgroundSpec::Gradient { .. } => Ok(()),
            BackgroundSpec::Image { path, crop } => {
                let img = image::open(&path)
                    .map_err(|e| format!("failed to load background image '{path}': {e}"))?;
                self.static_bg_rgb = Some(fit_and_crop_rgb(&img, tw, th, &crop));
                Ok(())
            }
            BackgroundSpec::Gif { path, crop } => {
                let media = decode_gif_file(PathBuf::from(&path).as_path(), tw, th, &crop)?;
                self.animated_bg = Some(AnimatedPlayer::new(media));
                Ok(())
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
}
