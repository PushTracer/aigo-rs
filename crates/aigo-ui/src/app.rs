//! Native `mirui 0.64` desktop control center with smooth anti-aliased TrueType
//! typography (`Segoe UI` + `Microsoft YaHei`) and rounded vector cards/buttons.

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use aigo_media::CaptureRegion;
use aigo_render::draw_text_aa;
use aigo_telemetry::{SampleRate, TempUnit};
use mirui::prelude::*;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::softbuffer::{HostTick, SoftbufferError, SoftbufferHost, SoftbufferSurface};
use mirui::ui::widgets::{Image, ImageSource};

use crate::i18n::UiStrings;
use crate::state::{AppRoute, UiCommand, UiSharedState};

const WIN_W: u16 = 1120;
const WIN_H: u16 = 720;
const SIDEBAR_W: i32 = 224;

#[derive(Clone)]
struct HitZone {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    action: HitAction,
}

#[derive(Clone)]
enum HitAction {
    Route(AppRoute),
    Send(UiCommand),
    CanvasClick { ox: i32, oy: i32 },
    EditorMove(i32, i32),
    EditorUndo,
    EditorRedo,
    EditorToggleOsd,
    EditorDelete,
    EditorLayer(i32),
    EditorSave,
}

struct DesktopPainter {
    shared: Arc<Mutex<UiSharedState>>,
    cmd_tx: mpsc::Sender<UiCommand>,
    rgb: Vec<u8>,
    zones: Vec<HitZone>,
    last_revision: u64,
    last_draw: Instant,
}

impl DesktopPainter {
    fn new(shared: Arc<Mutex<UiSharedState>>, cmd_tx: mpsc::Sender<UiCommand>) -> Self {
        Self {
            shared,
            cmd_tx,
            rgb: vec![0u8; WIN_W as usize * WIN_H as usize * 3],
            zones: Vec::with_capacity(64),
            last_revision: 0,
            last_draw: Instant::now() - Duration::from_secs(1),
        }
    }

    fn handle_click(&mut self, px: i32, py: i32) {
        let matched = self
            .zones
            .iter()
            .rev()
            .find(|z| px >= z.x && px < z.x + z.w && py >= z.y && py < z.y + z.h)
            .map(|z| z.action.clone());

        let Some(action) = matched else {
            return;
        };

        match action {
            HitAction::Route(r) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.route = r;
                    st.bump();
                }
            }
            HitAction::Send(cmd) => {
                let _ = self.cmd_tx.send(cmd);
            }
            HitAction::CanvasClick { ox, oy } => {
                if let Ok(mut st) = self.shared.lock() {
                    let lx = px - ox;
                    let ly = py - oy;
                    st.editor.select_at(lx, ly);
                    st.bump();
                }
            }
            HitAction::EditorMove(dx, dy) => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    if st.editor.move_selected(dx, dy) {
                        st.bump();
                        Some(st.editor.theme().clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            HitAction::EditorUndo => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    if st.editor.undo() {
                        st.bump();
                        Some(st.editor.theme().clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            HitAction::EditorRedo => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    if st.editor.redo() {
                        st.bump();
                        Some(st.editor.theme().clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            HitAction::EditorToggleOsd => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    let _ = st.editor.toggle_osd();
                    st.bump();
                    Some(st.editor.theme().clone())
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            HitAction::EditorDelete => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    if st.editor.delete_selected() {
                        st.bump();
                        Some(st.editor.theme().clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            HitAction::EditorLayer(delta) => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    let changed = if delta > 0 {
                        st.editor.bring_forward()
                    } else {
                        st.editor.send_backward()
                    };
                    if changed {
                        st.bump();
                        Some(st.editor.theme().clone())
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(t) = theme_opt {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(t));
                }
            }
            HitAction::EditorSave => {
                if let Ok(st) = self.shared.lock() {
                    let out = st
                        .config
                        .theme_dir
                        .join(format!("{}.json", st.editor.theme().id));
                    let _ = self.cmd_tx.send(UiCommand::SaveThemeJson(out));
                }
            }
        }
    }

    fn repaint_if_needed(&mut self) -> Option<Vec<u8>> {
        let shared = Arc::clone(&self.shared);
        let st = shared.lock().ok()?;
        let elapsed = self.last_draw.elapsed();
        if st.revision == self.last_revision && elapsed < Duration::from_millis(250) {
            return None;
        }
        self.last_revision = st.revision;
        self.last_draw = Instant::now();

        self.zones.clear();
        fill_rect(&mut self.rgb, 0, 0, WIN_W as i32, WIN_H as i32, [11, 15, 23]);

        let strings = UiStrings::for_lang(st.config.language);
        let online = matches!(
            st.device_status.state,
            aigo_transport::ConnectionState::Ready | aigo_transport::ConnectionState::Streaming
        );

        // Sidebar panel
        fill_rect(&mut self.rgb, 0, 0, SIDEBAR_W, WIN_H as i32, [15, 21, 32]);
        fill_rect(&mut self.rgb, SIDEBAR_W - 1, 0, 1, WIN_H as i32, [34, 48, 72]);

        text(&mut self.rgb, "AIGO-RS", 24, 20, 180, 32, 26.0, [0, 218, 255], true, false);
        text(&mut self.rgb, "Bingpo R360 · mirui", 24, 54, 180, 18, 12.5, [132, 156, 186], false, false);

        // Smooth pill status indicator
        let pill_col = if online { [18, 72, 50] } else { [78, 30, 36] };
        let dot_col = if online { [72, 238, 148] } else { [255, 102, 102] };
        let status_txt = if online {
            strings.connected
        } else {
            strings.disconnected
        };
        fill_rounded_rect_aa(&mut self.rgb, 18, 84, 188, 32, 16.0, pill_col);
        fill_rounded_rect_aa(&mut self.rgb, 30, 96, 8, 8, 4.0, dot_col);
        text(&mut self.rgb, status_txt, 46, 84, 144, 32, 13.5, [235, 245, 255], false, false);

        // Navigation buttons
        let nav_labels = [
            (AppRoute::Overview, strings.nav_overview),
            (AppRoute::Screen, strings.nav_screen),
            (AppRoute::Media, strings.nav_media),
            (AppRoute::ThemeEditor, strings.nav_editor),
            (AppRoute::SystemInfo, strings.nav_sysinfo),
            (AppRoute::SystemSpec, strings.nav_spec),
            (AppRoute::Diagnostics, strings.nav_diag),
            (AppRoute::Settings, strings.nav_settings),
        ];
        for (idx, (route, label)) in nav_labels.iter().enumerate() {
            let y = 136 + idx as i32 * 48;
            let active = st.route == *route;
            let col = if active { [26, 56, 88] } else { [18, 25, 38] };
            let txt_col = if active { [0, 224, 255] } else { [188, 204, 224] };
            fill_rounded_rect_aa(&mut self.rgb, 14, y, SIDEBAR_W - 28, 40, 10.0, col);
            if active {
                fill_rounded_rect_aa(&mut self.rgb, 14, y + 6, 4, 28, 2.0, [0, 220, 255]);
            }
            text(
                &mut self.rgb,
                label,
                30,
                y,
                (SIDEBAR_W - 54) as u32,
                40,
                14.5,
                txt_col,
                active,
                false,
            );
            self.zones.push(HitZone {
                x: 14,
                y,
                w: SIDEBAR_W - 28,
                h: 40,
                action: HitAction::Route(*route),
            });
        }

        // Footer RSS & render time
        let foot = format!("RSS {:.1} MB · Render {:.1} ms", st.telemetry.process_rss_mb, st.render_ms);
        text(&mut self.rgb, &foot, 18, WIN_H as i32 - 34, 190, 20, 12.0, [120, 142, 170], false, false);

        let cx = SIDEBAR_W + 28;
        let cy = 28;
        match st.route {
            AppRoute::Overview => self.draw_overview(&st, &strings, cx, cy),
            AppRoute::Screen => self.draw_screen(&st, &strings, cx, cy),
            AppRoute::Media => self.draw_media(&st, &strings, cx, cy),
            AppRoute::ThemeEditor => self.draw_editor(&st, &strings, cx, cy),
            AppRoute::SystemInfo => self.draw_sysinfo(&st, cx, cy),
            AppRoute::SystemSpec => self.draw_spec(&st, cx, cy),
            AppRoute::Diagnostics => self.draw_diag(&st, cx, cy),
            AppRoute::Settings => self.draw_settings(&st, cx, cy),
        }

        drop(st);

        let mut rgba = vec![255u8; WIN_W as usize * WIN_H as usize * 4];
        for i in 0..(WIN_W as usize * WIN_H as usize) {
            rgba[i * 4] = self.rgb[i * 3];
            rgba[i * 4 + 1] = self.rgb[i * 3 + 1];
            rgba[i * 4 + 2] = self.rgb[i * 3 + 2];
            rgba[i * 4 + 3] = 255;
        }
        Some(rgba)
    }

    fn draw_overview(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        text(&mut self.rgb, "冰魄 R360 总览", cx, cy, 500, 32, 24.0, [242, 247, 255], true, false);
        card(&mut self.rgb, cx, cy + 48, 340, 340, 16.0);
        blit_rgb(&mut self.rgb, &st.preview_rgb, st.preview_w, st.preview_h, cx + 10, cy + 58);
        text(&mut self.rgb, "实时 320×320 冷头屏镜像", cx, cy + 398, 340, 20, 13.0, [140, 168, 198], false, true);

        let rx = cx + 368;
        card(&mut self.rgb, rx, cy + 48, 464, 186, 16.0);
        let unit = st.config.temp_unit;
        let gpu_t = st.telemetry.metric_by_key("gpu_temp", unit);
        let gpu_u = st.telemetry.metric_by_key("gpu_usage", unit);
        let gpu_p = st.telemetry.metric_by_key("gpu_power", unit);
        let cpu_u = st.telemetry.metric_by_key("cpu_usage", unit);
        let ram_u = st.telemetry.metric_by_key("mem_usage", unit);

        text(&mut self.rgb, &format!("CPU 占用：{cpu_u}"), rx + 22, cy + 68, 420, 24, 16.0, [0, 220, 255], true, false);
        text(&mut self.rgb, &format!("GPU 温度：{gpu_t}"), rx + 22, cy + 100, 420, 24, 16.0, [90, 240, 150], true, false);
        text(&mut self.rgb, &format!("GPU 负载：{gpu_u}   功耗：{gpu_p}"), rx + 22, cy + 132, 420, 24, 16.0, [255, 205, 80], false, false);
        text(&mut self.rgb, &format!("内存占用：{ram_u}"), rx + 22, cy + 164, 420, 24, 16.0, [196, 210, 242], false, false);
        text(
            &mut self.rgb,
            &format!("已发 {} 帧 · 丢弃 {} · 大小 {} B", st.device_status.frames_sent, st.device_status.frames_dropped, st.jpeg_bytes),
            rx + 22,
            cy + 200,
            420,
            20,
            12.5,
            [140, 162, 190],
            false,
            false,
        );

        text(&mut self.rgb, "快捷主题切换", rx, cy + 252, 200, 20, 13.5, [145, 172, 202], false, false);
        self.button(rx, cy + 280, 144, 42, "Cyber 仪表", [26, 72, 108], HitAction::Send(UiCommand::ApplyPreset("cyber".into())));
        self.button(rx + 160, cy + 280, 144, 42, "极简圆环", [24, 70, 68], HitAction::Send(UiCommand::ApplyPreset("minimal".into())));
        self.button(rx + 320, cy + 280, 144, 42, "大字时钟", [46, 54, 98], HitAction::Send(UiCommand::ApplyPreset("clock".into())));

        self.button(rx, cy + 338, 224, 44, s.btn_resume, [24, 92, 58], HitAction::Send(UiCommand::SetPower(true)));
        self.button(rx + 240, cy + 338, 224, 44, s.btn_suspend, [98, 42, 46], HitAction::Send(UiCommand::SetPower(false)));
    }

    fn draw_screen(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        text(&mut self.rgb, "屏幕控制", cx, cy, 500, 32, 24.0, [242, 247, 255], true, false);
        card(&mut self.rgb, cx, cy + 48, 832, 424, 16.0);

        let b = st.config.brightness;
        text(&mut self.rgb, &format!("屏幕亮度：{b}%"), cx + 26, cy + 74, 300, 24, 16.0, [0, 220, 255], true, false);
        for (i, val) in [10u8, 25, 50, 75, 100].iter().enumerate() {
            let col = if b == *val { [0, 142, 198] } else { [32, 44, 66] };
            self.button(cx + 26 + i as i32 * 104, cy + 108, 92, 40, &format!("{val}%"), col, HitAction::Send(UiCommand::SetBrightness(*val)));
        }

        let rot = st.config.rotation;
        text(&mut self.rgb, &format!("旋转角度：{rot}°"), cx + 26, cy + 174, 300, 24, 16.0, [0, 220, 255], true, false);
        for (i, deg) in [0u16, 90, 180, 270].iter().enumerate() {
            let col = if rot == *deg { [0, 142, 198] } else { [32, 44, 66] };
            self.button(cx + 26 + i as i32 * 124, cy + 208, 110, 40, &format!("{deg}°"), col, HitAction::Send(UiCommand::SetRotate(*deg)));
        }

        let tmo = st.config.timeout_secs;
        text(&mut self.rgb, &format!("息屏超时：{tmo} 秒"), cx + 26, cy + 274, 300, 24, 16.0, [0, 220, 255], true, false);
        for (i, sec) in [30u32, 60, 120, 300].iter().enumerate() {
            let col = if tmo == *sec { [0, 142, 198] } else { [32, 44, 66] };
            self.button(cx + 26 + i as i32 * 124, cy + 308, 110, 40, &format!("{sec}s"), col, HitAction::Send(UiCommand::SetTimeout(*sec)));
        }

        self.button(cx + 26, cy + 378, 180, 44, s.btn_resume, [24, 92, 58], HitAction::Send(UiCommand::SetPower(true)));
        self.button(cx + 222, cy + 378, 180, 44, s.btn_suspend, [98, 42, 46], HitAction::Send(UiCommand::SetPower(false)));
        self.button(
            cx + 418,
            cy + 378,
            210,
            44,
            if st.config.display_in_sleep { "休眠显示：开启" } else { "休眠显示：关闭" },
            [42, 56, 86],
            HitAction::Send(UiCommand::SetDisplayInSleep(!st.config.display_in_sleep)),
        );
    }

    fn draw_media(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        text(&mut self.rgb, "媒体与屏幕投屏", cx, cy, 560, 32, 24.0, [242, 247, 255], true, false);
        card(&mut self.rgb, cx, cy + 48, 832, 122, 16.0);

        let cast_label = if st.is_capturing { s.btn_capture_off } else { s.btn_capture_on };
        let cast_col = if st.is_capturing { [130, 42, 46] } else { [24, 108, 72] };
        let cast_cmd = if st.is_capturing {
            UiCommand::StopCapture
        } else {
            UiCommand::StartCapture(CaptureRegion { x: 0, y: 0, width: 640, height: 640 })
        };
        self.button(cx + 26, cy + 84, 200, 46, cast_label, cast_col, HitAction::Send(cast_cmd));

        let ff = if st.ffmpeg_available {
            "FFmpeg 状态：已就绪（支持 MP4/视频解码）"
        } else {
            "FFmpeg 状态：未在 PATH 中检测到（图片 / GIF 可用）"
        };
        text(&mut self.rgb, ff, cx + 252, cy + 92, 540, 28, 14.5, [202, 218, 238], false, false);

        card(&mut self.rgb, cx, cy + 190, 832, 360, 16.0);
        text(&mut self.rgb, &format!("本地素材库：{} 项", st.media_items.len()), cx + 26, cy + 214, 400, 24, 16.0, [0, 220, 255], true, false);
        for (i, item) in st.media_items.iter().take(10).enumerate() {
            text(
                &mut self.rgb,
                &format!("{}  ({}×{})", item.name, item.width, item.height),
                cx + 26,
                cy + 250 + i as i32 * 28,
                780,
                22,
                14.0,
                [215, 226, 242],
                false,
                false,
            );
        }
    }

    fn draw_editor(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        text(&mut self.rgb, "OSD 主题编辑器 & .mirx 热重载", cx, cy, 620, 32, 24.0, [242, 247, 255], true, false);

        let ox = cx + 10;
        let oy = cy + 58;
        card(&mut self.rgb, cx, cy + 48, 340, 340, 16.0);
        blit_rgb(&mut self.rgb, &st.preview_rgb, st.preview_w, st.preview_h, ox, oy);
        self.zones.push(HitZone {
            x: ox,
            y: oy,
            w: 320,
            h: 320,
            action: HitAction::CanvasClick { ox, oy },
        });

        if let Some(sel) = st.editor.selected_widget() {
            let sx = ox + sel.x;
            let sy = oy + sel.y;
            fill_rect(&mut self.rgb, sx, sy, sel.w as i32, 2, [255, 220, 0]);
            fill_rect(&mut self.rgb, sx, sy + sel.h as i32 - 2, sel.w as i32, 2, [255, 220, 0]);
            fill_rect(&mut self.rgb, sx, sy, 2, sel.h as i32, [255, 220, 0]);
            fill_rect(&mut self.rgb, sx + sel.w as i32 - 2, sy, 2, sel.h as i32, [255, 220, 0]);
        }

        let rx = cx + 368;
        card(&mut self.rgb, rx, cy + 48, 464, 340, 16.0);
        let sel_label = st.editor.selected_id().unwrap_or("点击左侧画布选择组件");
        text(&mut self.rgb, &format!("当前选中：{sel_label}"), rx + 22, cy + 68, 420, 24, 15.0, [255, 220, 80], true, false);

        self.button(rx + 22, cy + 106, 98, 38, "← 左移", [38, 52, 76], HitAction::EditorMove(-4, 0));
        self.button(rx + 130, cy + 106, 98, 38, "右移 →", [38, 52, 76], HitAction::EditorMove(4, 0));
        self.button(rx + 238, cy + 106, 98, 38, "↑ 上移", [38, 52, 76], HitAction::EditorMove(0, -4));
        self.button(rx + 346, cy + 106, 98, 38, "下移 ↓", [38, 52, 76], HitAction::EditorMove(0, 4));

        self.button(rx + 22, cy + 156, 98, 38, s.btn_undo, [46, 62, 92], HitAction::EditorUndo);
        self.button(rx + 130, cy + 156, 98, 38, s.btn_redo, [46, 62, 92], HitAction::EditorRedo);
        self.button(rx + 238, cy + 156, 98, 38, "上移层级", [46, 62, 92], HitAction::EditorLayer(1));
        self.button(rx + 346, cy + 156, 98, 38, "下移层级", [46, 62, 92], HitAction::EditorLayer(-1));

        self.button(rx + 22, cy + 206, 134, 40, s.btn_osd_toggle, [26, 86, 118], HitAction::EditorToggleOsd);
        self.button(rx + 168, cy + 206, 134, 40, s.btn_save, [26, 96, 62], HitAction::EditorSave);
        self.button(rx + 314, cy + 206, 130, 40, "删除组件", [112, 42, 46], HitAction::EditorDelete);

        text(&mut self.rgb, &format!("已发现 .mirx 模块：{} 个", st.mirx_themes.len()), rx + 22, cy + 266, 320, 22, 14.5, [0, 220, 255], true, false);
        self.button(rx + 22, cy + 300, 198, 42, s.btn_reload_mirx, [72, 54, 124], HitAction::Send(UiCommand::ReloadMirx));
        if let Some(ref err) = st.mirx_error {
            text(&mut self.rgb, err, rx + 22, cy + 350, 420, 20, 12.0, [255, 110, 110], false, false);
        } else if let Some(ref name) = st.mirx_active_name {
            text(&mut self.rgb, &format!("当前运行：{name}"), rx + 236, cy + 308, 210, 26, 13.5, [100, 240, 160], false, false);
        }
    }

    fn draw_sysinfo(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        text(&mut self.rgb, "实时硬件监控", cx, cy, 500, 32, 24.0, [242, 247, 255], true, false);
        let unit = st.config.temp_unit;
        let cards = [
            ("CPU 占用", st.telemetry.metric_by_key("cpu_usage", unit), [0, 220, 255]),
            ("GPU 温度", st.telemetry.metric_by_key("gpu_temp", unit), [80, 240, 140]),
            ("GPU 负载", st.telemetry.metric_by_key("gpu_usage", unit), [110, 235, 180]),
            ("GPU 功耗", st.telemetry.metric_by_key("gpu_power", unit), [255, 200, 60]),
            ("内存占用", st.telemetry.metric_by_key("mem_usage", unit), [140, 160, 255]),
            ("磁盘占用", st.telemetry.metric_by_key("disk_usage", unit), [230, 150, 255]),
            ("网络下行", st.telemetry.metric_by_key("net_rx", unit), [100, 210, 255]),
            ("网络上行", st.telemetry.metric_by_key("net_tx", unit), [255, 150, 120]),
        ];
        for (i, (label, val, col)) in cards.iter().enumerate() {
            let x = cx + (i as i32 % 4) * 212;
            let y = cy + 56 + (i as i32 / 4) * 126;
            card(&mut self.rgb, x, y, 198, 110, 14.0);
            text(&mut self.rgb, label, x + 18, y + 18, 162, 20, 13.5, [145, 168, 198], false, false);
            text(&mut self.rgb, val, x + 18, y + 48, 162, 42, 30.0, *col, true, false);
        }
    }

    fn draw_spec(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        text(&mut self.rgb, "硬件规格详单", cx, cy, 500, 32, 24.0, [242, 247, 255], true, false);
        card(&mut self.rgb, cx, cy + 52, 832, 440, 16.0);
        let rows = [
            format!("CPU：{} ({} 线程)", st.spec.cpu_brand, st.spec.cpu_cores),
            format!("显卡：{}", st.spec.gpu_name),
            format!("驱动版本：{} · 显存：{} MB", st.spec.gpu_driver, st.spec.gpu_vram_mb),
            format!("内存总量：{} MB", st.spec.mem_total_mb),
            format!("主板：{} {}", st.spec.motherboard_vendor, st.spec.motherboard_product),
            format!("BIOS：{}", st.spec.bios_version),
            format!("操作系统：{} (Build {})", st.spec.os_name, st.spec.os_build),
            format!("磁盘容量：{}", st.spec.disks.join(" | ")),
        ];
        for (i, line) in rows.iter().enumerate() {
            text(&mut self.rgb, line, cx + 26, cy + 84 + i as i32 * 44, 780, 28, 15.0, [222, 234, 248], false, false);
        }
    }

    fn draw_diag(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        text(&mut self.rgb, "连接诊断与日志", cx, cy, 500, 32, 24.0, [242, 247, 255], true, false);
        card(&mut self.rgb, cx, cy + 48, 832, 122, 16.0);
        let d = &st.device_status;
        text(
            &mut self.rgb,
            &format!("状态：{} · 实时推流：{} · 重连次数：{}", d.state.as_str(), d.realtime_enabled, d.reconnect_count),
            cx + 22,
            cy + 70,
            780,
            24,
            15.5,
            [0, 220, 255],
            true,
            false,
        );
        self.button(cx + 22, cy + 108, 176, 40, "发送握手探活", [36, 78, 114], HitAction::Send(UiCommand::ProbeDevice));
        self.button(cx + 214, cy + 108, 176, 40, "启用实时模式", [28, 92, 62], HitAction::Send(UiCommand::SetRealtime(true)));

        card(&mut self.rgb, cx, cy + 190, 832, 420, 16.0);
        for (i, line) in st.logs.iter().rev().take(16).enumerate() {
            text(&mut self.rgb, line, cx + 20, cy + 206 + i as i32 * 24, 792, 20, 13.0, [186, 208, 228], false, false);
        }
    }

    fn draw_settings(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        text(&mut self.rgb, "系统设置", cx, cy, 500, 32, 24.0, [242, 247, 255], true, false);
        card(&mut self.rgb, cx, cy + 52, 832, 320, 16.0);

        self.button(cx + 26, cy + 86, 240, 44, &format!("界面语言：{}", st.config.language.label()), [38, 56, 86], HitAction::Send(UiCommand::SetLanguage(st.config.language.next())));
        let next_unit = match st.config.temp_unit {
            TempUnit::Celsius => TempUnit::Fahrenheit,
            TempUnit::Fahrenheit => TempUnit::Celsius,
        };
        self.button(cx + 286, cy + 86, 240, 44, &format!("温度单位：{}", st.config.temp_unit.suffix()), [38, 56, 86], HitAction::Send(UiCommand::SetTempUnit(next_unit)));

        let next_rate = match st.config.sample_rate {
            SampleRate::Low => SampleRate::Mid,
            SampleRate::Mid => SampleRate::High,
            SampleRate::High => SampleRate::Low,
        };
        self.button(cx + 546, cy + 86, 260, 44, &format!("采样频率：{}", st.config.sample_rate.as_str()), [38, 56, 86], HitAction::Send(UiCommand::SetSampleRate(next_rate)));

        self.button(
            cx + 26,
            cy + 154,
            240,
            44,
            if st.config.sleep_on_lock { "锁屏自动息屏：开" } else { "锁屏自动息屏：关" },
            [38, 56, 86],
            HitAction::Send(UiCommand::ToggleSleepOnLock),
        );
        self.button(
            cx + 286,
            cy + 154,
            240,
            44,
            if st.config.autostart { "开机自启：开" } else { "开机自启：关" },
            [38, 56, 86],
            HitAction::Send(UiCommand::ToggleAutostart),
        );
        self.button(
            cx + 546,
            cy + 154,
            260,
            44,
            if st.config.minimize_to_tray { "关闭最小化托盘：开" } else { "关闭最小化托盘：关" },
            [38, 56, 86],
            HitAction::Send(UiCommand::ToggleMinimizeToTray),
        );
        self.button(cx + 26, cy + 232, 220, 46, "保存配置", [28, 102, 68], HitAction::Send(UiCommand::SaveConfig));
    }

    fn button(&mut self, x: i32, y: i32, w: i32, h: i32, label: &str, col: [u8; 3], action: HitAction) {
        fill_rounded_rect_aa(&mut self.rgb, x, y, w, h, 10.0, col);
        text(&mut self.rgb, label, x + 8, y, (w - 16).max(1) as u32, h as u32, 14.0, [242, 248, 255], true, true);
        self.zones.push(HitZone { x, y, w, h, action });
    }
}

/// Launches the native `mirui 0.64` desktop control window (`SoftbufferHost`, 1120x720).
pub fn launch_desktop_app(
    shared: Arc<Mutex<UiSharedState>>,
    cmd_tx: mpsc::Sender<UiCommand>,
) -> Result<(), SoftbufferError> {
    let title = {
        let lang = shared.lock().map(|s| s.config.language).unwrap_or_default();
        UiStrings::localized_title(lang)
    };

    let painter_rc = std::rc::Rc::new(std::cell::RefCell::new(DesktopPainter::new(shared, cmd_tx)));
    let tick_painter = std::rc::Rc::clone(&painter_rc);
    let click_painter = std::rc::Rc::clone(&painter_rc);

    let img_entity_slot: std::rc::Rc<std::cell::Cell<Option<Entity>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    let build_slot = std::rc::Rc::clone(&img_entity_slot);

    SoftbufferHost::new(title, WIN_W, WIN_H).run_with_hooks(
        move |surface: SoftbufferSurface, _waker| {
            let mut app = App::new(surface);
            let root = app.spawn_root().bg_color(Color::rgba(11, 15, 23, 255)).id();
            let initial_rgba = painter_rc
                .borrow_mut()
                .repaint_if_needed()
                .unwrap_or_else(|| vec![255u8; WIN_W as usize * WIN_H as usize * 4]);
            let tex = Texture::from_vec(initial_rgba, WIN_W, WIN_H, ColorFormat::RGBA8888)
                .expect("valid desktop framebuffer texture");
            let img_entity = mirui::ui::widgets::builtin::spawn_image(&mut app.world, root);
            if let Some(img) = app.world.get_mut::<Image>(img_entity) {
                img.src = ImageSource::from(tex);
            }
            app.world.insert(
                img_entity,
                LayoutStyle {
                    position: Position::Absolute,
                    width: Dimension::Px(Fixed::from_int(WIN_W as i32)),
                    height: Dimension::Px(Fixed::from_int(WIN_H as i32)),
                    ..LayoutStyle::default()
                },
            );
            let _ = build_slot.set(Some(img_entity));

            app.add_plugin(ClickPlugin {
                painter: click_painter,
            });
            app.world.mark_subtree_dirty(root);
            app
        },
        move |app, _tick: HostTick| {
            if let Some(rgba) = tick_painter.borrow_mut().repaint_if_needed() {
                if let Some(entity) = img_entity_slot.get() {
                    if let Ok(tex) = Texture::from_vec(rgba, WIN_W, WIN_H, ColorFormat::RGBA8888) {
                        if let Some(img) = app.world.get_mut::<Image>(entity) {
                            img.src = ImageSource::from(tex);
                        }
                        app.world.mark_subtree_dirty(entity);
                    }
                }
            }
            true
        },
    )
}

fn card(rgb: &mut [u8], x: i32, y: i32, w: i32, h: i32, radius: f32) {
    fill_rounded_rect_aa(rgb, x, y, w, h, radius, [18, 25, 39]);
    stroke_rounded_rect_aa(rgb, x, y, w, h, radius, [34, 48, 72]);
}

fn fill_rect(rgb: &mut [u8], x: i32, y: i32, w: i32, h: i32, col: [u8; 3]) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(WIN_W as i32);
    let y1 = (y + h).min(WIN_H as i32);
    for py in y0..y1 {
        let row = (py as usize) * (WIN_W as usize) * 3;
        for px in x0..x1 {
            let i = row + (px as usize) * 3;
            rgb[i] = col[0];
            rgb[i + 1] = col[1];
            rgb[i + 2] = col[2];
        }
    }
}

/// Anti-aliased rounded rectangle using signed distance field coverage.
fn fill_rounded_rect_aa(rgb: &mut [u8], x: i32, y: i32, w: i32, h: i32, radius: f32, col: [u8; 3]) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let half_w = w as f32 * 0.5 - r;
    let half_h = h as f32 * 0.5 - r;
    let cx = x as f32 + w as f32 * 0.5;
    let cy = y as f32 + h as f32 * 0.5;

    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(WIN_W as i32);
    let y1 = (y + h).min(WIN_H as i32);
    for py in y0..y1 {
        let dy = ((py as f32 + 0.5) - cy).abs() - half_h;
        let row = (py as usize) * (WIN_W as usize) * 3;
        for px in x0..x1 {
            let dx = ((px as f32 + 0.5) - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.004 {
                continue;
            }
            let i = row + (px as usize) * 3;
            let inv = 1.0 - cov;
            rgb[i] = (col[0] as f32 * cov + rgb[i] as f32 * inv).round() as u8;
            rgb[i + 1] = (col[1] as f32 * cov + rgb[i + 1] as f32 * inv).round() as u8;
            rgb[i + 2] = (col[2] as f32 * cov + rgb[i + 2] as f32 * inv).round() as u8;
        }
    }
}

/// Subtle 1px anti-aliased rounded border.
fn stroke_rounded_rect_aa(rgb: &mut [u8], x: i32, y: i32, w: i32, h: i32, radius: f32, col: [u8; 3]) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let half_w = w as f32 * 0.5 - r;
    let half_h = h as f32 * 0.5 - r;
    let cx = x as f32 + w as f32 * 0.5;
    let cy = y as f32 + h as f32 * 0.5;

    let x0 = (x - 1).max(0);
    let y0 = (y - 1).max(0);
    let x1 = (x + w + 1).min(WIN_W as i32);
    let y1 = (y + h + 1).min(WIN_H as i32);
    for py in y0..y1 {
        let dy = ((py as f32 + 0.5) - cy).abs() - half_h;
        let row = (py as usize) * (WIN_W as usize) * 3;
        for px in x0..x1 {
            let dx = ((px as f32 + 0.5) - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let cov = (1.0 - (dist + 0.5).abs()).clamp(0.0, 1.0);
            if cov <= 0.004 {
                continue;
            }
            let i = row + (px as usize) * 3;
            let inv = 1.0 - cov;
            rgb[i] = (col[0] as f32 * cov + rgb[i] as f32 * inv).round() as u8;
            rgb[i + 1] = (col[1] as f32 * cov + rgb[i + 1] as f32 * inv).round() as u8;
            rgb[i + 2] = (col[2] as f32 * cov + rgb[i + 2] as f32 * inv).round() as u8;
        }
    }
}

fn blit_rgb(dst: &mut [u8], src: &[u8], sw: u16, sh: u16, dx: i32, dy: i32) {
    let sw = sw as usize;
    let sh = sh as usize;
    if src.len() != sw * sh * 3 {
        return;
    }
    for sy in 0..sh {
        let py = dy + sy as i32;
        if py < 0 || py >= WIN_H as i32 {
            continue;
        }
        for sx in 0..sw {
            let px = dx + sx as i32;
            if px < 0 || px >= WIN_W as i32 {
                continue;
            }
            let si = (sy * sw + sx) * 3;
            let di = (py as usize * WIN_W as usize + px as usize) * 3;
            dst[di] = src[si];
            dst[di + 1] = src[si + 1];
            dst[di + 2] = src[si + 2];
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn text(
    rgb: &mut [u8],
    msg: &str,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    px_size: f32,
    color: [u8; 3],
    bold: bool,
    centered: bool,
) {
    draw_text_aa(
        rgb,
        WIN_W as u32,
        WIN_H as u32,
        msg,
        x,
        y,
        w,
        h,
        px_size,
        color,
        bold,
        centered,
    );
}

struct ClickPlugin {
    painter: std::rc::Rc<std::cell::RefCell<DesktopPainter>>,
}

impl Plugin for ClickPlugin {
    fn build(&mut self, _app: &mut PluginContext<'_>) {}

    fn on_event(
        &mut self,
        _world: &mut mirui::ecs::World,
        event: &mirui::input::event::input::InputEvent,
    ) -> bool {
        if let mirui::input::event::input::InputEvent::PointerDown { x, y, .. } = *event {
            self.painter
                .borrow_mut()
                .handle_click(x.to_int(), y.to_int());
            return true;
        }
        false
    }
}
