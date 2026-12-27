//! Shared UI state, sleek 5-tab navigation routes, and command messages.

use std::collections::VecDeque;
use std::path::PathBuf;

use aigo_media::{CaptureRegion, CropSetting, MediaItem};
use aigo_render::{preset_cyber_telemetry, MirxThemeEntry, OsdEditorState, ThemeManifest};
use aigo_telemetry::{SampleRate, SystemSpec, TelemetrySnapshot, TempUnit};
use aigo_transport::DeviceStatusSnapshot;

use crate::config::AppConfig;
use crate::i18n::Language;

const MAX_LOG_LINES: usize = 64;

/// Streamlined 5-tab navigation combining related workflows cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppRoute {
    #[default]
    Overview,
    Media,
    ThemeEditor,
    SystemInfo,
    Settings,
}

impl AppRoute {
    pub const ALL: [AppRoute; 5] = [
        Self::Overview,
        Self::Media,
        Self::ThemeEditor,
        Self::SystemInfo,
        Self::Settings,
    ];
}

/// Asynchronous commands emitted by the UI thread toward the core coordinator.
#[derive(Debug, Clone)]
pub enum UiCommand {
    SetBrightness(u8),
    SetRotate(u16),
    SetTimeout(u32),
    SetPower(bool),
    SyncSessionPower,
    SetDisplayInSleep(bool),
    SetMode(u8),
    SetRealtime(bool),
    ProbeDevice,
    ApplyPreset(String),
    ApplyTheme(ThemeManifest),
    SaveThemeJson(PathBuf),
    SaveThemeAsNew,
    ExportThemeDialog,
    ImportThemeDialog,
    LoadSavedTheme(PathBuf),
    DeleteSavedTheme(PathBuf),
    OpenThemesFolder,
    LoadMirx(PathBuf),
    ReloadMirx,
    UnloadMirx,
    StartCapture(CaptureRegion),
    StopCapture,
    PickImageOrGif,
    PickVideo,
    ApplyMediaItem(PathBuf),
    UpdateMediaCrop(CropSetting),
    ResetMediaCrop,
    ClearMediaBackground,
    ToggleOsdOverlay,
    DeleteMediaItem(String),
    ImportMedia(PathBuf),
    SetLanguage(Language),
    SetTempUnit(TempUnit),
    SetSampleRate(SampleRate),
    ToggleSleepOnLock,
    ToggleAutostart,
    ToggleMinimizeToTray,
    SetVideoFps(u8),
    SaveConfig,
}

/// Shared state snapshot synchronized between background workers and `aigo-ui`.
pub struct UiSharedState {
    pub user_power_on: bool,
    pub route: AppRoute,
    pub config: AppConfig,
    pub device_status: DeviceStatusSnapshot,
    pub telemetry: TelemetrySnapshot,
    pub history: Vec<TelemetrySnapshot>,
    pub spec: SystemSpec,
    pub preview_rgb: Vec<u8>,
    pub preview_w: u16,
    pub preview_h: u16,
    pub render_ms: f64,
    pub jpeg_bytes: usize,
    pub live_fps: f32,
    pub theme_telemetry_mask: aigo_telemetry::TelemetryMask,
    pub is_capturing: bool,
    pub active_media_label: Option<String>,
    pub media_crop: CropSetting,
    pub ffmpeg_available: bool,
    pub media_items: Vec<MediaItem>,
    pub mirx_themes: Vec<MirxThemeEntry>,
    pub mirx_active_name: Option<String>,
    pub mirx_error: Option<String>,
    pub saved_themes: Vec<(String, PathBuf)>,
    pub last_save_notice: Option<String>,
    pub editor: OsdEditorState,
    pub logs: VecDeque<String>,
    pub revision: u64,
    pub preview_revision: u64,
}

impl Default for UiSharedState {
    fn default() -> Self {
        Self::new(AppConfig::default(), SystemSpec::default())
    }
}

impl UiSharedState {
    pub fn new(config: AppConfig, spec: SystemSpec) -> Self {
        Self {
            user_power_on: true,
            route: AppRoute::Overview,
            config,
            device_status: DeviceStatusSnapshot::default(),
            telemetry: TelemetrySnapshot::default(),
            history: Vec::new(),
            spec,
            preview_rgb: vec![12u8; 320 * 320 * 3],
            preview_w: 320,
            preview_h: 320,
            render_ms: 0.0,
            jpeg_bytes: 0,
            live_fps: 0.0,
            theme_telemetry_mask: aigo_telemetry::TelemetryMask::ALL,
            is_capturing: false,
            active_media_label: None,
            media_crop: CropSetting::default(),
            ffmpeg_available: false,
            media_items: Vec::new(),
            mirx_themes: Vec::new(),
            mirx_active_name: None,
            mirx_error: None,
            saved_themes: Vec::new(),
            last_save_notice: None,
            editor: OsdEditorState::new(preset_cyber_telemetry()),
            logs: VecDeque::with_capacity(MAX_LOG_LINES),
            revision: 1,
            preview_revision: 1,
        }
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        if self.logs.len() >= MAX_LOG_LINES {
            self.logs.pop_front();
        }
        self.logs.push_back(msg.into());
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn bump_preview(&mut self) {
        self.preview_revision = self.preview_revision.wrapping_add(1);
    }
}
