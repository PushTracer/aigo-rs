//! Shared UI state, sleek 5-tab navigation routes, and command messages.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;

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
    /// Revalidate the session before executing queued tray or keyboard input.
    SessionShortcut {
        epoch: usize,
        menu_id: usize,
    },
    SetDisplayInSleep(bool),
    SetMode(u8),
    SetRealtime(bool),
    ProbeDevice,
    ApplyPreset(String),
    ApplyTheme(ThemeManifest),
    SaveThemeJson(PathBuf),
    SaveConfirmed(PathBuf, ThemeManifest),
    SavedAs(Box<ThemeManifest>, ThemeManifest),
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
    CycleMonitor,
    ConfirmedTheme(u64, ThemeManifest),
    ConfirmedDelete(PathBuf),
    StopCapture,
    PickImageOrGif,
    PickVideo,
    ApplyMediaItem(PathBuf),
    MediaReady(u64),
    UpdateMediaCrop(CropSetting),
    ResetMediaCrop,
    ClearMediaBackground,
    ToggleOsdOverlay,
    DeleteMediaItem(String),
    MediaThumbnails(Vec<String>),
    FavoriteMedia(String),
    RenameMedia(String, String),
    RelinkMedia(String, bool),
    CopyMedia(String),
    ConfirmedCopy(String),
    ConfirmedRelink(String, PathBuf),
    ConfirmedMediaRemoval(String),
    ImportMedia(PathBuf),
    SetLanguage(Language),
    SetTempUnit(TempUnit),
    SelectGpu(String),
    SetSensorSource(String, Option<String>),
    SetSampleRate(SampleRate),
    ToggleSleepOnLock,
    ToggleAutostart,
    ToggleMinimizeToTray,
    SetVideoFps(u8),
    SaveConfig,
    SetScenes(bool),
    ToggleTemperatureAlert,
    AdjustTemperatureAlert(i8),
    SetAutoCheckUpdates(bool),
    CheckUpdatesNow,
    OpenReleasePage,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub enum UpdateResult {
    #[default]
    Never,
    Current,
    Available(String),
    Failed,
    Limited,
    BrowserError,
}

#[derive(Default, Clone)]
pub struct UpdateView {
    pub ready: bool,
    pub busy: bool,
    pub manual: bool,
    pub generation: u64,
    pub result: UpdateResult,
    pub last_success: String,
}

/// Shared state snapshot synchronized between background workers and `aigo-ui`.
#[derive(Clone)]
pub struct UiSharedState {
    pub update: UpdateView,
    pub unsaved: bool,
    pub temperature_hot: Option<bool>,
    pub pause_stream: bool,
    pub user_power_on: bool,
    pub route: AppRoute,
    pub config: AppConfig,
    pub device_status: DeviceStatusSnapshot,
    pub telemetry: TelemetrySnapshot,
    pub history: std::sync::Arc<[TelemetrySnapshot]>,
    pub spec: SystemSpec,
    pub adapters: Vec<(String, String)>,
    pub preview_rgb: Arc<Vec<u8>>,
    pub preview_w: u16,
    pub preview_h: u16,
    pub render_ms: f64,
    pub frame_stages_ms: [f64; 3],
    pub jpeg_bytes: usize,
    pub live_fps: f32,
    pub sent_fps: f32,
    pub theme_telemetry_mask: aigo_telemetry::TelemetryMask,
    pub is_capturing: bool,
    pub capture_region: CaptureRegion,
    pub monitor_index: Option<usize>,
    pub active_media_label: Option<String>,
    pub media_crop: CropSetting,
    pub ffmpeg_available: bool,
    pub media_items: Arc<Vec<MediaItem>>,
    pub media_notice: Option<String>,
    pub media_thumbnails: Arc<std::collections::HashMap<String, Vec<u8>>>,
    pub mirx_themes: Arc<Vec<MirxThemeEntry>>,
    pub mirx_active_name: Option<String>,
    pub vm_stats: (u64, usize, usize),
    pub vm_paused: bool,
    pub load_revision: u64,
    pub mirx_error: Option<String>,
    pub saved_themes: Arc<Vec<(String, PathBuf)>>,
    pub last_save_notice: Option<crate::i18n::StudioNotice>,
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
            update: UpdateView::default(),
            unsaved: false,
            temperature_hot: None,
            pause_stream: false,
            user_power_on: true,
            route: AppRoute::Overview,
            config,
            device_status: DeviceStatusSnapshot::default(),
            telemetry: TelemetrySnapshot::default(),
            history: Default::default(),
            spec,
            adapters: vec![],
            preview_rgb: Arc::new(vec![12u8; 320 * 320 * 3]),
            preview_w: 320,
            preview_h: 320,
            render_ms: 0.0,
            frame_stages_ms: [0.; 3],
            jpeg_bytes: 0,
            live_fps: 0.0,
            sent_fps: 0.,
            theme_telemetry_mask: aigo_telemetry::TelemetryMask::ALL,
            is_capturing: false,
            capture_region: CaptureRegion::default(),
            monitor_index: None,
            active_media_label: None,
            media_crop: CropSetting::default(),
            ffmpeg_available: false,
            media_items: Default::default(),
            media_notice: None,
            media_thumbnails: Default::default(),
            mirx_themes: Default::default(),
            mirx_active_name: None,
            vm_stats: (0, 0, 0),
            vm_paused: false,
            load_revision: 0,
            mirx_error: None,
            saved_themes: Default::default(),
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
