//! Internationalization string table (`ZhCn`, `ZhTw`, `EnUs`) with native smooth typography.

use serde::{Deserialize, Serialize};

/// Supported UI languages matching original AIGO v1.5.6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    #[default]
    ZhCn,
    ZhTw,
    EnUs,
}

impl Language {
    pub const fn label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::ZhTw => "繁體中文",
            Self::EnUs => "English",
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::ZhCn => Self::ZhTw,
            Self::ZhTw => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }
}

/// Localized UI labels rendered cleanly with smooth TrueType (`Segoe UI` + `Microsoft YaHei`).
#[derive(Debug, Clone, Copy)]
pub struct UiStrings {
    pub nav_overview: &'static str,
    pub nav_screen: &'static str,
    pub nav_media: &'static str,
    pub nav_editor: &'static str,
    pub nav_sysinfo: &'static str,
    pub nav_spec: &'static str,
    pub nav_diag: &'static str,
    pub nav_settings: &'static str,
    pub connected: &'static str,
    pub disconnected: &'static str,
    pub btn_resume: &'static str,
    pub btn_suspend: &'static str,
    pub btn_capture_on: &'static str,
    pub btn_capture_off: &'static str,
    pub btn_reload_mirx: &'static str,
    pub btn_undo: &'static str,
    pub btn_redo: &'static str,
    pub btn_save: &'static str,
    pub btn_osd_toggle: &'static str,
}

impl UiStrings {
    pub const fn for_lang(lang: Language) -> Self {
        match lang {
            Language::ZhCn => Self {
                nav_overview: "总览首页",
                nav_screen: "屏幕控制",
                nav_media: "媒体与投屏",
                nav_editor: "主题编辑器",
                nav_sysinfo: "实时监控",
                nav_spec: "硬件规格",
                nav_diag: "连接诊断",
                nav_settings: "系统设置",
                connected: "已连接",
                disconnected: "未连接",
                btn_resume: "唤醒亮屏",
                btn_suspend: "休眠息屏",
                btn_capture_on: "开始投屏",
                btn_capture_off: "停止投屏",
                btn_reload_mirx: "热重载 .mirx",
                btn_undo: "撤销",
                btn_redo: "重做",
                btn_save: "保存主题",
                btn_osd_toggle: "OSD 开关",
            },
            Language::ZhTw => Self {
                nav_overview: "總覽首頁",
                nav_screen: "螢幕控制",
                nav_media: "媒體與投屏",
                nav_editor: "主題編輯器",
                nav_sysinfo: "即時監控",
                nav_spec: "硬體規格",
                nav_diag: "連線診斷",
                nav_settings: "系統設定",
                connected: "已連線",
                disconnected: "未連線",
                btn_resume: "喚醒亮屏",
                btn_suspend: "休眠息屏",
                btn_capture_on: "開始投屏",
                btn_capture_off: "停止投屏",
                btn_reload_mirx: "熱重載 .mirx",
                btn_undo: "復原",
                btn_redo: "重做",
                btn_save: "儲存主題",
                btn_osd_toggle: "OSD 開關",
            },
            Language::EnUs => Self {
                nav_overview: "Overview",
                nav_screen: "Screen Control",
                nav_media: "Media & Cast",
                nav_editor: "Theme Editor",
                nav_sysinfo: "Telemetry",
                nav_spec: "Hardware Specs",
                nav_diag: "Diagnostics",
                nav_settings: "Settings",
                connected: "Connected",
                disconnected: "Offline",
                btn_resume: "Wake Screen",
                btn_suspend: "Sleep",
                btn_capture_on: "Start Cast",
                btn_capture_off: "Stop Cast",
                btn_reload_mirx: "Reload .mirx",
                btn_undo: "Undo",
                btn_redo: "Redo",
                btn_save: "Save Theme",
                btn_osd_toggle: "Toggle OSD",
            },
        }
    }

    /// Returns native localized display names (UTF-8) for tray/titles/logs.
    pub const fn localized_title(lang: Language) -> &'static str {
        match lang {
            Language::ZhCn => "AIGO-RS 水冷屏控制台 (简体中文)",
            Language::ZhTw => "AIGO-RS 水冷屏控制台 (繁體中文)",
            Language::EnUs => "AIGO-RS Control Center (English)",
        }
    }
}
