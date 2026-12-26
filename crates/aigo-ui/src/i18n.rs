//! Internationalization string table (`ZhCn`, `ZhTw`, `EnUs`) for the sleek 5-tab UI.

use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Copy)]
pub struct UiStrings {
    pub nav_overview: &'static str,
    pub nav_media: &'static str,
    pub nav_editor: &'static str,
    pub nav_sysinfo: &'static str,
    pub nav_settings: &'static str,
    pub connected: &'static str,
    pub disconnected: &'static str,
    pub btn_resume: &'static str,
    pub btn_suspend: &'static str,
    pub btn_undo: &'static str,
    pub btn_redo: &'static str,
    pub btn_osd_toggle: &'static str,
}

impl UiStrings {
    pub const fn for_lang(lang: Language) -> Self {
        match lang {
            Language::ZhCn => Self {
                nav_overview: "冷头总览",
                nav_media: "画面裁剪",
                nav_editor: "自由排版",
                nav_sysinfo: "硬件监控",
                nav_settings: "系统与诊断",
                connected: "已连接",
                disconnected: "未连接",
                btn_resume: "唤醒亮屏",
                btn_suspend: "休眠息屏",
                btn_undo: "撤销",
                btn_redo: "重做",
                btn_osd_toggle: "OSD 开关",
            },
            Language::ZhTw => Self {
                nav_overview: "冷頭總覽",
                nav_media: "畫面裁剪",
                nav_editor: "自由排版",
                nav_sysinfo: "硬體監控",
                nav_settings: "系統與診斷",
                connected: "已連線",
                disconnected: "未連線",
                btn_resume: "喚醒亮屏",
                btn_suspend: "休眠息屏",
                btn_undo: "復原",
                btn_redo: "重做",
                btn_osd_toggle: "OSD 開關",
            },
            Language::EnUs => Self {
                nav_overview: "Overview",
                nav_media: "Media & Crop",
                nav_editor: "Studio",
                nav_sysinfo: "Telemetry",
                nav_settings: "System",
                connected: "Online",
                disconnected: "Offline",
                btn_resume: "Wake",
                btn_suspend: "Sleep",
                btn_undo: "Undo",
                btn_redo: "Redo",
                btn_osd_toggle: "OSD",
            },
        }
    }

    pub const fn localized_title(lang: Language) -> &'static str {
        match lang {
            Language::ZhCn => "AIGO-RS 冰魄 R360 控制台",
            Language::ZhTw => "AIGO-RS 冰魄 R360 控制台",
            Language::EnUs => "AIGO-RS Control Center",
        }
    }
}
