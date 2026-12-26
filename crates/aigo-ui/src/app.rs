//! Redesigned modern obsidian & icy-cyan 5-tab desktop control center built on `mirui 0.64`.
//!
//! Features:
//! - Direct RGBA8888 HiDPI physical-pixel rendering (zero duplicate RGB buffer).
//! - Releases the 4K UI framebuffer completely when hidden in the system tray.
//! - Tactile hover highlights, interactive drag sliders, segmented pills, circular color dots,
//!   realistic R360 cold-head bezel, mouse pan/wheel zoom for images/GIFs/videos,
//!   3-tab Theme Studio inspector, grouped telemetry with mini bars, and live memory breakdown.

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use aigo_media::{CaptureRegion, FitMode, MediaKind};
use aigo_render::{draw_text_aa_rgba, font_family_label, normalize_font_px, WidgetKind};
use aigo_telemetry::{metric_label_zh, SampleRate, TempUnit};
use mirui::prelude::*;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::softbuffer::{HostTick, SoftbufferError, SoftbufferHost, SoftbufferSurface};
use mirui::ui::widgets::{Image, ImageSource};

use crate::i18n::UiStrings;
use crate::state::{AppRoute, UiCommand, UiSharedState};

const WIN_W: u16 = 1120;
const WIN_H: u16 = 720;
const SIDEBAR_W: i32 = 216;

// Modern Obsidian & Icy-Cyan Palette
const BG_BASE: [u8; 3] = [10, 13, 20];
const BG_SIDEBAR: [u8; 3] = [15, 20, 31];
const BG_CARD: [u8; 3] = [20, 26, 39];
const BG_CARD_ALT: [u8; 3] = [24, 32, 48];
const BG_CTRL: [u8; 3] = [28, 37, 56];
const BG_CTRL_HOVER: [u8; 3] = [38, 51, 76];
const BORDER_CARD: [u8; 3] = [35, 46, 68];
const BORDER_SUBTLE: [u8; 3] = [44, 58, 86];
const ACCENT: [u8; 3] = [0, 210, 255];
const ACCENT_DARK: [u8; 3] = [16, 68, 92];
const GREEN: [u8; 3] = [30, 215, 96];
const GREEN_BG: [u8; 3] = [16, 68, 44];
const AMBER: [u8; 3] = [255, 184, 77];
const CORAL: [u8; 3] = [255, 92, 108];
const CORAL_BG: [u8; 3] = [78, 28, 36];
const VIOLET: [u8; 3] = [164, 132, 255];
const TEXT_PRI: [u8; 3] = [240, 246, 255];
const TEXT_SEC: [u8; 3] = [152, 174, 202];
const TEXT_MUTED: [u8; 3] = [106, 126, 156];

const COLOR_PALETTE: &[[u8; 3]] = &[
    [0, 218, 255],
    [46, 228, 138],
    [255, 198, 72],
    [255, 98, 108],
    [168, 132, 255],
    [255, 120, 200],
    [98, 172, 255],
    [245, 248, 255],
    [172, 190, 216],
    [255, 142, 54],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorSubTab {
    Style,
    Add,
    Themes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    Brightness,
    MediaZoom,
    WidgetStyleParam,
}

#[derive(Clone)]
struct HitZone {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    action: HitAction,
    hoverable: bool,
}

#[derive(Clone)]
enum HitAction {
    Route(AppRoute),
    Send(UiCommand),
    EditorTab(EditorSubTab),
    SysSubTab(bool),      // true = specs
    SettingsSubTab(bool), // true = diagnostics & memory
    Slider { kind: SliderKind, x: i32, w: i32 },
    MediaPan,
    CanvasDrag { ox: i32, oy: i32 },
    SetMediaFit(FitMode),
    SetMediaRot(u16),
    EditorMove(i32, i32),
    EditorStep(i32),
    EditorCenterX,
    EditorResize(i32, i32),
    EditorAddMetric,
    EditorAddArc,
    EditorAddBar,
    EditorAddClock,
    EditorAddSpark,
    EditorAddCard,
    EditorSelectNext(isize),
    EditorDuplicate,
    EditorToggleVisible,
    EditorClear,
    EditorMetricCycle(isize),
    EditorFontCycle(isize),
    EditorToggleBold,
    EditorColor([u8; 3]),
    EditorBgColor([u8; 3]),
    EditorUndo,
    EditorRedo,
    EditorToggleOsd,
    EditorDelete,
    EditorLayer(i32),
    EditorSave,
}

enum ActiveDrag {
    Widget {
        ox: i32,
        oy: i32,
        grab_dx: i32,
        grab_dy: i32,
        last_send: Instant,
    },
    MediaPan {
        start_px: i32,
        start_py: i32,
        orig_ox: f32,
        orig_oy: f32,
        last_send: Instant,
    },
    Slider {
        kind: SliderKind,
        x: i32,
        w: i32,
        last_send: Instant,
    },
}

struct DesktopPainter {
    shared: Arc<Mutex<UiSharedState>>,
    cmd_tx: mpsc::Sender<UiCommand>,
    phys_w: u16,
    phys_h: u16,
    log_w: u16,
    log_h: u16,
    scale: f32,
    force_redraw: bool,
    released_for_tray: bool,
    editor_tab: EditorSubTab,
    sys_show_specs: bool,
    settings_show_diag: bool,
    nudge_step: i32,
    hover: Option<(i32, i32)>,
    drag: Option<ActiveDrag>,
    media_preview_rect: Option<(i32, i32, i32, i32)>,
    last_preview_pos: Option<(i32, i32)>,
    last_route: AppRoute,
    rgba: Vec<u8>,
    zones: Vec<HitZone>,
    last_revision: u64,
    last_preview_revision: u64,
    last_draw: Instant,
    last_preview_draw: Instant,
}

impl DesktopPainter {
    fn new(shared: Arc<Mutex<UiSharedState>>, cmd_tx: mpsc::Sender<UiCommand>) -> Self {
        Self {
            shared,
            cmd_tx,
            phys_w: WIN_W,
            phys_h: WIN_H,
            log_w: WIN_W,
            log_h: WIN_H,
            scale: 1.0,
            force_redraw: true,
            released_for_tray: false,
            editor_tab: EditorSubTab::Style,
            sys_show_specs: false,
            settings_show_diag: false,
            nudge_step: 4,
            hover: None,
            drag: None,
            media_preview_rect: None,
            last_preview_pos: None,
            last_route: AppRoute::Overview,
            rgba: vec![0u8; WIN_W as usize * WIN_H as usize * 4],
            zones: Vec::with_capacity(96),
            last_revision: 0,
            last_preview_revision: 0,
            last_draw: Instant::now() - Duration::from_secs(1),
            last_preview_draw: Instant::now() - Duration::from_secs(1),
        }
    }

    fn release_backing_for_tray(&mut self) -> bool {
        if self.released_for_tray {
            return false;
        }
        self.rgba.clear();
        self.rgba.shrink_to_fit();
        self.released_for_tray = true;
        self.force_redraw = true;
        true
    }

    fn sync_surface(
        &mut self,
        phys_w: u16,
        phys_h: u16,
        log_w: u16,
        log_h: u16,
        scale: f32,
    ) -> bool {
        let phys_w = phys_w.max(1);
        let phys_h = phys_h.max(1);
        let log_w = log_w.max(1);
        let log_h = log_h.max(1);
        let scale = if scale.is_finite() {
            scale.max(1.0)
        } else {
            1.0
        };
        let scale_changed =
            (self.scale * 100.0).round() as i32 != (scale * 100.0).round() as i32;
        let needed = phys_w as usize * phys_h as usize * 4;
        if !self.released_for_tray
            && phys_w == self.phys_w
            && phys_h == self.phys_h
            && log_w == self.log_w
            && log_h == self.log_h
            && !scale_changed
            && self.rgba.len() == needed
        {
            return false;
        }
        self.phys_w = phys_w;
        self.phys_h = phys_h;
        self.log_w = log_w;
        self.log_h = log_h;
        self.scale = scale;
        if self.rgba.len() != needed {
            self.rgba.resize(needed, 0);
        }
        self.released_for_tray = false;
        self.force_redraw = true;
        true
    }

    #[inline]
    fn sx(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }

    #[inline]
    fn sw(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round().max(1.0) as i32
    }

    #[inline]
    fn sr(&self, r: f32) -> f32 {
        r * self.scale
    }

    fn is_hovered(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        self.hover
            .is_some_and(|(hx, hy)| hx >= x && hx < x + w && hy >= y && hy < y + h)
    }

    fn apply_editor_update<F: FnOnce(&mut UiSharedState) -> bool>(&mut self, f: F) {
        let theme_opt = if let Ok(mut st) = self.shared.lock() {
            if f(&mut st) {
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

    fn apply_slider_ratio(&mut self, kind: SliderKind, ratio: f32, force_send: bool) {
        let r = ratio.clamp(0.0, 1.0);
        match kind {
            SliderKind::Brightness => {
                let val = (r * 100.0).round().clamp(5.0, 100.0) as u8;
                if let Ok(mut st) = self.shared.lock() {
                    if st.config.brightness != val || force_send {
                        st.config.brightness = val;
                        st.bump();
                        let _ = self.cmd_tx.send(UiCommand::SetBrightness(val));
                    }
                }
            }
            SliderKind::MediaZoom => {
                let zoom = ((0.5 + r * 2.5) * 20.0).round() / 20.0; // 0.05x steps, 0.5..=3.0
                if let Ok(mut st) = self.shared.lock() {
                    if (st.media_crop.zoom - zoom).abs() >= 0.01 || force_send {
                        st.media_crop.zoom = zoom;
                        let crop = st.media_crop.clone();
                        st.bump();
                        let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                    }
                }
            }
            SliderKind::WidgetStyleParam => {
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    let mut changed = false;
                    if let Some(sel_id) = st.editor.selected_id().map(str::to_string) {
                        let mut cloned = st.editor.theme().clone();
                        if let Some(w) = cloned.widgets.iter_mut().find(|w| w.id == sel_id) {
                            match &mut w.kind {
                                WidgetKind::Label { font_size, .. }
                                | WidgetKind::Metric { font_size, .. }
                                | WidgetKind::Clock { font_size, .. } => {
                                    let nv = (10.0 + r * 62.0).round() as u16;
                                    if *font_size != nv {
                                        *font_size = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::ArcGauge { thickness, .. } => {
                                    let nv = (4.0 + r * 20.0).round() as u16;
                                    if *thickness != nv {
                                        *thickness = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::Rect { alpha, .. } => {
                                    let nv = (20.0 + r * 235.0).round() as u8;
                                    if *alpha != nv {
                                        *alpha = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::ProgressBar { border_radius, .. } => {
                                    let nv = (r * 16.0).round() as u16;
                                    if *border_radius != nv {
                                        *border_radius = nv;
                                        changed = true;
                                    }
                                }
                                WidgetKind::Sparkline { fill_alpha, .. } => {
                                    let nv = (20.0 + r * 235.0).round() as u8;
                                    if *fill_alpha != nv {
                                        *fill_alpha = nv;
                                        changed = true;
                                    }
                                }
                            }
                        }
                        if changed {
                            st.editor.set_theme(cloned.clone());
                            st.bump();
                        }
                        if changed || force_send {
                            Some(cloned)
                        } else {
                            None
                        }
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
        }
    }

    fn handle_wheel(&mut self, dy: f32, px: i32, py: i32) {
        let Some((rx, ry, rw, rh)) = self.media_preview_rect else {
            return;
        };
        if px < rx || px >= rx + rw || py < ry || py >= ry + rh {
            return;
        }
        let step = if dy > 0.0 { 0.1 } else { -0.1 };
        if let Ok(mut st) = self.shared.lock() {
            let next = ((st.media_crop.zoom + step).clamp(0.5, 3.0) * 20.0).round() / 20.0;
            st.media_crop.zoom = next;
            let crop = st.media_crop.clone();
            st.bump();
            let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
        }
    }

    fn handle_pointer_move(&mut self, px: i32, py: i32) {
        let prev_hover_zone = self
            .hover
            .and_then(|(hx, hy)| self.zones.iter().rposition(|z| z.hoverable && hx >= z.x && hx < z.x + z.w && hy >= z.y && hy < z.y + z.h));
        let cur_hover_zone = self
            .zones
            .iter()
            .rposition(|z| z.hoverable && px >= z.x && px < z.x + z.w && py >= z.y && py < z.y + z.h);
        self.hover = Some((px, py));
        if prev_hover_zone != cur_hover_zone && self.drag.is_none() {
            self.force_redraw = true;
        }

        let Some(ref mut drag) = self.drag else {
            return;
        };
        match drag {
            ActiveDrag::Widget {
                ox,
                oy,
                grab_dx,
                grab_dy,
                last_send,
            } => {
                let nx = (px - *ox) - *grab_dx;
                let ny = (py - *oy) - *grab_dy;
                let send = last_send.elapsed() >= Duration::from_millis(32);
                if send {
                    *last_send = Instant::now();
                }
                let theme_opt = if let Ok(mut st) = self.shared.lock() {
                    if st.editor.set_selected_pos_live(nx, ny) {
                        st.bump();
                        if send {
                            Some(st.editor.theme().clone())
                        } else {
                            None
                        }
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
            ActiveDrag::MediaPan {
                start_px,
                start_py,
                orig_ox,
                orig_oy,
                last_send,
            } => {
                let dx = (px - *start_px) as f32 / 140.0;
                let dy = (py - *start_py) as f32 / 140.0;
                let nox = (*orig_ox + dx).clamp(-1.0, 1.0);
                let noy = (*orig_oy + dy).clamp(-1.0, 1.0);
                let send = last_send.elapsed() >= Duration::from_millis(32);
                if send {
                    *last_send = Instant::now();
                }
                if let Ok(mut st) = self.shared.lock() {
                    st.media_crop.offset_x = nox;
                    st.media_crop.offset_y = noy;
                    let crop = st.media_crop.clone();
                    st.bump();
                    if send {
                        let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                    }
                }
            }
            ActiveDrag::Slider {
                kind,
                x,
                w,
                last_send,
            } => {
                let k = *kind;
                let ratio = ((px - *x) as f32 / (*w).max(1) as f32).clamp(0.0, 1.0);
                let send = last_send.elapsed() >= Duration::from_millis(32);
                if send {
                    *last_send = Instant::now();
                    self.apply_slider_ratio(k, ratio, false);
                }
            }
        }
    }

    fn handle_pointer_up(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        match drag {
            ActiveDrag::Widget { .. } => {
                if let Ok(st) = self.shared.lock() {
                    let _ = self.cmd_tx.send(UiCommand::ApplyTheme(st.editor.theme().clone()));
                }
            }
            ActiveDrag::MediaPan { .. } => {
                if let Ok(st) = self.shared.lock() {
                    let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(st.media_crop.clone()));
                }
                self.force_redraw = true;
            }
            ActiveDrag::Slider { .. } => {
                self.force_redraw = true;
            }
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
                self.drag = None;
                if let Ok(mut st) = self.shared.lock() {
                    st.route = r;
                    st.bump();
                }
            }
            HitAction::Send(cmd) => {
                let _ = self.cmd_tx.send(cmd);
            }
            HitAction::EditorTab(t) => {
                self.editor_tab = t;
                self.force_redraw = true;
            }
            HitAction::SysSubTab(specs) => {
                self.sys_show_specs = specs;
                self.force_redraw = true;
            }
            HitAction::SettingsSubTab(diag) => {
                self.settings_show_diag = diag;
                self.force_redraw = true;
            }
            HitAction::Slider { kind, x, w } => {
                let ratio = ((px - x) as f32 / w.max(1) as f32).clamp(0.0, 1.0);
                self.drag = Some(ActiveDrag::Slider {
                    kind,
                    x,
                    w,
                    last_send: Instant::now(),
                });
                self.apply_slider_ratio(kind, ratio, true);
            }
            HitAction::MediaPan => {
                if let Ok(st) = self.shared.lock() {
                    self.drag = Some(ActiveDrag::MediaPan {
                        start_px: px,
                        start_py: py,
                        orig_ox: st.media_crop.offset_x,
                        orig_oy: st.media_crop.offset_y,
                        last_send: Instant::now() - Duration::from_millis(50),
                    });
                    self.force_redraw = true;
                }
            }
            HitAction::CanvasDrag { ox, oy } => {
                let lx = px - ox;
                let ly = py - oy;
                if let Ok(mut st) = self.shared.lock() {
                    st.editor.select_at(lx, ly);
                    if let Some(sel) = st.editor.selected_widget().cloned() {
                        st.editor.begin_drag_snapshot();
                        self.drag = Some(ActiveDrag::Widget {
                            ox,
                            oy,
                            grab_dx: lx - sel.x,
                            grab_dy: ly - sel.y,
                            last_send: Instant::now() - Duration::from_millis(50),
                        });
                    } else {
                        self.drag = None;
                    }
                    st.bump();
                }
            }
            HitAction::SetMediaFit(fit) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.media_crop.fit = fit;
                    let crop = st.media_crop.clone();
                    st.bump();
                    let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                }
            }
            HitAction::SetMediaRot(rot) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.media_crop.rotation = rot;
                    let crop = st.media_crop.clone();
                    st.bump();
                    let _ = self.cmd_tx.send(UiCommand::UpdateMediaCrop(crop));
                }
            }
            HitAction::EditorMove(dx, dy) => self.apply_editor_update(|st| st.editor.move_selected(dx, dy)),
            HitAction::EditorStep(step) => {
                self.nudge_step = step;
                self.force_redraw = true;
            }
            HitAction::EditorCenterX => self.apply_editor_update(|st| st.editor.center_selected_x()),
            HitAction::EditorResize(dw, dh) => self.apply_editor_update(|st| st.editor.resize_selected(dw, dh)),
            HitAction::EditorAddMetric => self.apply_editor_update(|st| {
                st.editor.add_metric_widget("gpu_freq", "CLK ", ACCENT);
                true
            }),
            HitAction::EditorAddArc => self.apply_editor_update(|st| {
                st.editor.add_arc_widget("cpu_usage", "CPU", GREEN);
                true
            }),
            HitAction::EditorAddBar => self.apply_editor_update(|st| {
                st.editor.add_bar_widget("gpu_usage", AMBER);
                true
            }),
            HitAction::EditorAddClock => self.apply_editor_update(|st| {
                st.editor.add_clock_widget(TEXT_PRI);
                true
            }),
            HitAction::EditorAddSpark => self.apply_editor_update(|st| {
                st.editor.add_sparkline_widget("cpu_usage", ACCENT);
                true
            }),
            HitAction::EditorAddCard => self.apply_editor_update(|st| {
                st.editor.add_rect_widget(BG_CARD);
                true
            }),
            HitAction::EditorSelectNext(delta) => {
                if let Ok(mut st) = self.shared.lock() {
                    st.editor.select_next_widget(delta);
                    st.bump();
                }
            }
            HitAction::EditorDuplicate => self.apply_editor_update(|st| st.editor.duplicate_selected()),
            HitAction::EditorToggleVisible => self.apply_editor_update(|st| st.editor.toggle_selected_visible()),
            HitAction::EditorClear => self.apply_editor_update(|st| {
                st.editor.clear_widgets();
                true
            }),
            HitAction::EditorMetricCycle(delta) => self.apply_editor_update(|st| st.editor.cycle_selected_metric(delta)),
            HitAction::EditorFontCycle(delta) => self.apply_editor_update(|st| st.editor.cycle_selected_font(delta)),
            HitAction::EditorToggleBold => self.apply_editor_update(|st| st.editor.toggle_selected_bold()),
            HitAction::EditorColor(col) => self.apply_editor_update(|st| st.editor.set_selected_color(col)),
            HitAction::EditorBgColor(col) => self.apply_editor_update(|st| {
                st.editor.set_background_solid(col);
                st.active_media_label = None;
                true
            }),
            HitAction::EditorUndo => self.apply_editor_update(|st| st.editor.undo()),
            HitAction::EditorRedo => self.apply_editor_update(|st| st.editor.redo()),
            HitAction::EditorToggleOsd => self.apply_editor_update(|st| {
                let _ = st.editor.toggle_osd();
                true
            }),
            HitAction::EditorDelete => self.apply_editor_update(|st| st.editor.delete_selected()),
            HitAction::EditorLayer(delta) => self.apply_editor_update(|st| {
                if delta > 0 { st.editor.bring_forward() } else { st.editor.send_backward() }
            }),
            HitAction::EditorSave => {
                if let Ok(st) = self.shared.lock() {
                    let out = st.config.theme_dir.join(format!("{}.json", st.editor.theme().id));
                    let _ = self.cmd_tx.send(UiCommand::SaveThemeJson(out));
                }
            }
        }
    }

    fn repaint_if_needed(&mut self) -> Option<(Vec<u8>, u16, u16)> {
        if self.released_for_tray {
            return None;
        }
        let shared = Arc::clone(&self.shared);
        let st = shared.lock().ok()?;
        let ui_changed = self.force_redraw || st.revision != self.last_revision;
        let shows_preview = matches!(st.route, AppRoute::Overview | AppRoute::Media | AppRoute::ThemeEditor);
        let target_ms = (1000u64 / st.config.video_fps.clamp(10, 30) as u64)
            .saturating_sub(2)
            .max(16);
        let preview_due = shows_preview
            && st.preview_revision != self.last_preview_revision
            && self.last_preview_draw.elapsed() >= Duration::from_millis(target_ms);
        let idle_due = self.last_draw.elapsed() >= Duration::from_millis(1200);
        if !ui_changed && !preview_due && !idle_due {
            return None;
        }

        // Fast partial-blit path: when ONLY preview_revision changed, overwrite only the 320x320
        // preview rectangle directly into self.rgba, skipping all SDF cards and TrueType text.
        if !ui_changed && !idle_due && preview_due && self.drag.is_none() && self.last_route == st.route {
            if let Some((px, py)) = self.last_preview_pos {
                self.blit_rgb(&st.preview_rgb, st.preview_w, st.preview_h, px, py, 320, 320);
                if st.route == AppRoute::ThemeEditor {
                    self.draw_editor_selection_overlay(&st, px, py);
                }
                self.last_preview_revision = st.preview_revision;
                self.last_preview_draw = Instant::now();
                drop(st);
                return Some((self.rgba.clone(), self.phys_w, self.phys_h));
            }
        }

        self.force_redraw = false;
        self.last_revision = st.revision;
        self.last_preview_revision = st.preview_revision;
        self.last_draw = Instant::now();
        if shows_preview {
            self.last_preview_draw = self.last_draw;
        }

        self.zones.clear();
        self.media_preview_rect = None;
        self.last_preview_pos = None;
        self.last_route = st.route;

        let bw = self.phys_w as u32;
        let bh = self.phys_h as u32;
        fill_rect_rgba(&mut self.rgba, bw, bh, 0, 0, bw as i32, bh as i32, BG_BASE);

        let strings = UiStrings::for_lang(st.config.language);
        let online = matches!(
            st.device_status.state,
            aigo_transport::ConnectionState::Ready | aigo_transport::ConnectionState::Streaming
        );

        // Sleek Sidebar
        let sb_w = self.sx(SIDEBAR_W);
        let div_w = self.scale.round().max(1.0) as i32;
        fill_rect_rgba(&mut self.rgba, bw, bh, 0, 0, sb_w, bh as i32, BG_SIDEBAR);
        fill_rect_rgba(&mut self.rgba, bw, bh, sb_w - div_w, 0, div_w, bh as i32, BORDER_CARD);

        // Brand Mark + Wordmark
        self.fill_rr(20, 22, 34, 34, 10.0, [14, 34, 52]);
        self.stroke_rr(20, 22, 34, 34, 10.0, ACCENT, 1.5);
        self.fill_rr(31, 33, 12, 12, 6.0, ACCENT);
        self.text("AIGO-RS", 64, 20, 136, 24, 19.5, TEXT_PRI, true, false);
        self.text("冰魄 R360", 64, 43, 136, 16, 11.5, TEXT_MUTED, false, false);

        // Device Connection Pill
        let (pill_bg, dot_col, status_txt) = if online {
            (GREEN_BG, GREEN, strings.connected)
        } else {
            (CORAL_BG, CORAL, strings.disconnected)
        };
        self.fill_rr(18, 76, 180, 32, 16.0, pill_bg);
        self.fill_rr(30, 88, 8, 8, 4.0, dot_col);
        self.text(status_txt, 46, 76, 94, 32, 13.0, TEXT_PRI, true, false);
        if online {
            let br = format!("{}%", st.config.brightness);
            self.text(&br, 140, 76, 46, 32, 12.0, GREEN, false, true);
        }

        // Clean 5-Tab Navigation
        let nav = [
            (AppRoute::Overview, "●", strings.nav_overview),
            (AppRoute::Media, "◈", strings.nav_media),
            (AppRoute::ThemeEditor, "⊞", strings.nav_editor),
            (AppRoute::SystemInfo, "≡", strings.nav_sysinfo),
            (AppRoute::Settings, "⚙", strings.nav_settings),
        ];
        for (idx, (route, _glyph, label)) in nav.iter().enumerate() {
            let y = 132 + idx as i32 * 52;
            let active = st.route == *route;
            let hov = self.is_hovered(14, y, SIDEBAR_W - 28, 42);
            let bg = if active {
                [22, 46, 74]
            } else if hov {
                [22, 30, 46]
            } else {
                BG_SIDEBAR
            };
            let fg = if active { ACCENT } else if hov { TEXT_PRI } else { TEXT_SEC };
            if active || hov {
                self.fill_rr(14, y, SIDEBAR_W - 28, 42, 11.0, bg);
            }
            if active {
                self.fill_rr(14, y + 9, 4, 24, 2.0, ACCENT);
            }
            // Small geometric dot indicator instead of riskier unicode glyphs
            let dot_c = if active { ACCENT } else { [66, 86, 116] };
            self.fill_rr(28, y + 18, 6, 6, 3.0, dot_c);
            self.text(label, 44, y, (SIDEBAR_W - 64) as u32, 42, 14.5, fg, active, false);
            self.zones.push(HitZone { x: 14, y, w: SIDEBAR_W - 28, h: 42, action: HitAction::Route(*route), hoverable: true });
        }

        // Sidebar Memory & Render Footer
        let foot_y = (self.log_h as i32 - 66).max(520);
        self.fill_rr(14, foot_y, SIDEBAR_W - 28, 50, 10.0, [18, 24, 36]);
        let priv_mb = if st.telemetry.process_private_mb > 0.1 {
            st.telemetry.process_private_mb
        } else {
            st.telemetry.process_rss_mb
        };
        self.text(
            &format!("内存 {priv_mb:.1}M · CPU {:.1}%", st.telemetry.process_cpu_pct),
            24,
            foot_y + 7,
            168,
            18,
            11.3,
            TEXT_SEC,
            false,
            false,
        );
        self.text(
            &format!("工作集 {:.0}M · 渲染 {:.1} ms", st.telemetry.process_rss_mb, st.render_ms),
            24,
            foot_y + 26,
            168,
            18,
            10.8,
            TEXT_MUTED,
            false,
            false,
        );

        let cx = SIDEBAR_W + 32;
        let cy = 28;
        match st.route {
            AppRoute::Overview => self.draw_overview(&st, &strings, cx, cy),
            AppRoute::Media => self.draw_media(&st, cx, cy),
            AppRoute::ThemeEditor => self.draw_editor(&st, &strings, cx, cy),
            AppRoute::SystemInfo => self.draw_sysinfo(&st, cx, cy),
            AppRoute::Settings => self.draw_settings(&st, cx, cy),
        }

        drop(st);
        Some((self.rgba.clone(), self.phys_w, self.phys_h))
    }

    // ─── Realistic R360 Cold-Head Bezel Preview ─────────────────────────────
    fn draw_bezel_preview(&mut self, st: &UiSharedState, x: i32, y: i32) {
        self.last_preview_pos = Some((x, y));
        self.fill_rr(x - 16, y - 16, 352, 352, 30.0, [14, 18, 27]);
        self.stroke_rr(x - 16, y - 16, 352, 352, 30.0, [44, 58, 86], 1.5);
        self.fill_rr(x - 6, y - 6, 332, 332, 18.0, [5, 7, 11]);
        self.stroke_rr(x - 6, y - 6, 332, 332, 18.0, [0, 128, 168], 1.0);
        self.blit_rgb(&st.preview_rgb, st.preview_w, st.preview_h, x, y, 320, 320);
    }

    fn draw_editor_selection_overlay(&mut self, st: &UiSharedState, px: i32, py: i32) {
        if let Some(sel) = st.editor.selected_widget() {
            let sx = px + sel.x;
            let sy = py + sel.y;
            let w = sel.w as i32;
            let h = sel.h as i32;
            let col = if sel.visible { ACCENT } else { TEXT_MUTED };
            self.fill_rect(sx, sy, w, 2, col);
            self.fill_rect(sx, sy + h - 2, w, 2, col);
            self.fill_rect(sx, sy, 2, h, col);
            self.fill_rect(sx + w - 2, sy, 2, h, col);
            for (hx, hy) in [
                (sx - 3, sy - 3),
                (sx + w - 3, sy - 3),
                (sx - 3, sy + h - 3),
                (sx + w - 3, sy + h - 3),
            ] {
                self.fill_rect(hx, hy, 6, 6, col);
            }
        }
    }

    // ─── Tab 1: 冷头总览 (Overview + Screen Control unified) ──────────────────
    fn draw_overview(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        self.text("冷头总览", cx, cy, 400, 34, 26.0, TEXT_PRI, true, false);
        self.text("实时画面镜像与屏幕快捷控制", cx + 124, cy + 8, 380, 22, 13.0, TEXT_MUTED, false, false);

        let px = cx + 16;
        let py = cy + 68;
        self.draw_bezel_preview(st, px, py);

        // Live Stats Pill under Bezel
        self.card(cx, py + 362, 352, 74, 14.0);
        let media_lbl = st.active_media_label.as_deref().unwrap_or("默认仪表主题");
        self.text(media_lbl, cx + 18, py + 374, 316, 22, 13.5, TEXT_PRI, true, false);
        let meta = format!(
            "{:.1} FPS · 已发 {} · 丢 {} · {:.1} KB",
            st.live_fps,
            st.device_status.frames_sent,
            st.device_status.frames_dropped,
            (st.jpeg_bytes as f32 / 1024.0).max(0.0)
        );
        self.text(&meta, cx + 18, py + 402, 316, 20, 11.5, TEXT_MUTED, false, false);

        // Quick Power Controls under Bezel
        self.btn(cx, py + 452, 168, 42, s.btn_resume, [20, 88, 56], HitAction::Send(UiCommand::SetPower(true)));
        self.btn(cx + 184, py + 452, 168, 42, s.btn_suspend, [92, 36, 44], HitAction::Send(UiCommand::SetPower(false)));

        // Right Column: Theme Presets + Screen Settings
        let rx = cx + 382;
        let rw = 458;
        self.card(rx, cy + 52, rw, 152, 16.0);
        self.text("内置仪表主题", rx + 22, cy + 68, 200, 22, 14.5, TEXT_PRI, true, false);
        let presets = [
            ("cyber", "Cyber 仪表", "双环 · 功耗曲线", [18, 56, 86]),
            ("minimal", "极简圆环", "单环 · 温度焦点", [16, 62, 58]),
            ("clock", "大字时钟", "时间 · 简洁摘要", [42, 46, 88]),
        ];
        for (i, (id, title, sub, col)) in presets.iter().enumerate() {
            let bx = rx + 20 + i as i32 * 142;
            let by = cy + 102;
            let active = st.config.active_theme_id.contains(id);
            let hov = self.is_hovered(bx, by, 132, 80);
            self.fill_rr(bx, by, 132, 80, 12.0, if hov { lighten(*col, 14) } else { *col });
            if active {
                self.stroke_rr(bx, by, 132, 80, 12.0, ACCENT, 1.5);
            }
            self.text(title, bx + 10, by + 16, 112, 24, 14.0, TEXT_PRI, true, true);
            self.text(sub, bx + 10, by + 44, 112, 20, 11.0, [205, 222, 242], false, true);
            self.zones.push(HitZone { x: bx, y: by, w: 132, h: 80, action: HitAction::Send(UiCommand::ApplyPreset((*id).into())), hoverable: true });
        }

        // Screen Control Card
        self.card(rx, cy + 222, rw, 294, 16.0);
        self.text("冷头屏幕调节", rx + 22, cy + 240, 200, 22, 14.5, TEXT_PRI, true, false);

        // Brightness Drag Slider
        self.text("屏幕亮度", rx + 22, cy + 276, 100, 20, 13.0, TEXT_SEC, false, false);
        self.text(&format!("{}%", st.config.brightness), rx + rw - 82, cy + 276, 60, 20, 13.5, ACCENT, true, false);
        self.draw_slider(rx + 22, cy + 306, rw - 44, st.config.brightness as f32 / 100.0, SliderKind::Brightness);

        // Rotation Segmented Pill
        self.text("画面旋转", rx + 22, cy + 340, 120, 20, 13.0, TEXT_SEC, false, false);
        let rots = [(0u16, "0°"), (90, "90°"), (180, "180°"), (270, "270°")];
        self.draw_seg_row(rx + 22, cy + 366, rw - 44, 34, &rots.iter().map(|(d, l)| (*l, st.config.rotation == *d, HitAction::Send(UiCommand::SetRotate(*d)))).collect::<Vec<_>>());

        // Timeout Segmented Pill
        self.text("息屏超时", rx + 22, cy + 414, 120, 20, 13.0, TEXT_SEC, false, false);
        let tmos = [(30u32, "30 秒"), (60, "1 分钟"), (120, "2 分钟"), (300, "5 分钟")];
        self.draw_seg_row(rx + 22, cy + 440, rw - 44, 34, &tmos.iter().map(|(s_val, l)| (*l, st.config.timeout_secs == *s_val, HitAction::Send(UiCommand::SetTimeout(*s_val)))).collect::<Vec<_>>());

        // Sleep Display Toggle
        let sleep_lbl = if st.config.display_in_sleep { "休眠保持显示：开启" } else { "休眠保持显示：关闭" };
        self.btn(rx + 22, cy + 482, 200, 24, sleep_lbl, if st.config.display_in_sleep { ACCENT_DARK } else { BG_CTRL }, HitAction::Send(UiCommand::SetDisplayInSleep(!st.config.display_in_sleep)));

        // Mini Live Telemetry Strip at bottom-right
        self.card(rx, cy + 534, rw, 84, 16.0);
        let unit = st.config.temp_unit;
        let strip = [
            ("CPU", st.telemetry.metric_by_key("cpu_usage", unit), ACCENT),
            ("GPU 温度", st.telemetry.metric_by_key("gpu_temp", unit), GREEN),
            ("GPU 功耗", st.telemetry.metric_by_key("gpu_power", unit), AMBER),
            ("内存", st.telemetry.metric_by_key("mem_usage", unit), VIOLET),
        ];
        for (i, (k, v, c)) in strip.iter().enumerate() {
            let x = rx + 20 + i as i32 * 108;
            self.text(k, x, cy + 550, 96, 18, 11.5, TEXT_MUTED, false, true);
            self.text(v, x, cy + 572, 96, 30, 20.0, *c, true, true);
        }
    }

    // ─── Tab 2: 画面裁剪 (Interactive Pan / Wheel Zoom / Fit / Rotate) ─────────
    fn draw_media(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        self.text("画面裁剪与媒体投放", cx, cy, 460, 34, 26.0, TEXT_PRI, true, false);
        self.text("拖拽画面平移 · 滚轮缩放 · 视频自动循环", cx + 264, cy + 8, 420, 22, 13.0, TEXT_MUTED, false, false);

        let px = cx + 16;
        let py = cy + 68;
        self.draw_bezel_preview(st, px, py);

        // Rule-of-thirds overlay while dragging/panning media
        if matches!(self.drag, Some(ActiveDrag::MediaPan { .. })) {
            for i in [1, 2] {
                let gx = px + i * 320 / 3;
                let gy = py + i * 320 / 3;
                self.fill_rect(gx, py, 1, 320, [255, 255, 255]);
                self.fill_rect(px, gy, 320, 1, [255, 255, 255]);
            }
        }
        self.zones.push(HitZone {
            x: px,
            y: py,
            w: 320,
            h: 320,
            action: HitAction::MediaPan,
            hoverable: false,
        });
        self.media_preview_rect = Some((px, py, 320, 320));

        // Live Crop Coordinates Readout
        self.card(cx, py + 362, 352, 68, 14.0);
        let c = &st.media_crop;
        self.text(
            &format!("缩放 {:.2}×  ·  偏移 X {:+.2}  Y {:+.2}", c.zoom, c.offset_x, c.offset_y),
            cx + 16,
            py + 374,
            320,
            22,
            13.5,
            ACCENT,
            true,
            true,
        );
        self.text("直接按住上方冷头画面拖动位置，滚轮无级缩放", cx + 16, py + 400, 320, 18, 11.5, TEXT_MUTED, false, true);

        // Video / GIF Selectable FPS Card
        self.card(cx, py + 444, 352, 110, 14.0);
        self.text("视频 / 动图帧率", cx + 16, py + 456, 170, 20, 13.0, TEXT_PRI, true, false);
        let target_fps = st.config.video_fps.clamp(5, 30);
        let fps_col = if st.live_fps >= target_fps as f32 * 0.85 { GREEN } else { ACCENT };
        self.text(
            &format!("实测 {:.1} FPS", st.live_fps),
            cx + 216,
            py + 456,
            120,
            20,
            12.0,
            fps_col,
            true,
            false,
        );
        let fps_opts = [(10u8, "10"), (15, "15"), (20, "20"), (24, "24"), (30, "30")];
        self.draw_seg_row(
            cx + 16,
            py + 484,
            320,
            32,
            &fps_opts
                .iter()
                .map(|(f, l)| (*l, st.config.video_fps == *f, HitAction::Send(UiCommand::SetVideoFps(*f))))
                .collect::<Vec<_>>(),
        );
        self.text(
            &format!(
                "目标 {} FPS · 单帧 {:.1} KB · 渲染 {:.1} ms",
                st.config.video_fps,
                st.jpeg_bytes as f32 / 1024.0,
                st.render_ms
            ),
            cx + 16,
            py + 524,
            320,
            20,
            11.2,
            TEXT_MUTED,
            false,
            true,
        );

        // Right Column: Import + Crop Controls + Media Library
        let rx = cx + 382;
        let rw = 458;
        self.card(rx, cy + 52, rw, 130, 16.0);
        self.text("导入本地素材", rx + 22, cy + 68, 200, 22, 14.5, TEXT_PRI, true, false);
        self.btn(rx + 20, cy + 100, 200, 42, "选择图片 / GIF", [0, 128, 174], HitAction::Send(UiCommand::PickImageOrGif));
        self.btn(rx + 236, cy + 100, 202, 42, "选择视频（自动循环）", [76, 82, 178], HitAction::Send(UiCommand::PickVideo));
        let lbl = st.active_media_label.as_deref().unwrap_or("尚未选择图片或视频（支持 PNG/JPG/GIF/MP4/MOV/MKV/WMV）");
        self.text(lbl, rx + 22, cy + 150, (rw - 44) as u32, 20, 11.8, TEXT_SEC, false, false);

        // Manual Zoom / Fit / Rotate Card
        self.card(rx, cy + 198, rw, 214, 16.0);
        self.text("手动缩放与构图", rx + 22, cy + 214, 200, 22, 14.5, TEXT_PRI, true, false);
        self.btn(rx + rw - 114, cy + 212, 92, 26, "重置居中", BG_CTRL, HitAction::Send(UiCommand::ResetMediaCrop));

        self.text("缩放比例", rx + 22, cy + 248, 100, 20, 12.5, TEXT_SEC, false, false);
        self.text(&format!("{:.2}×", c.zoom), rx + rw - 76, cy + 248, 54, 20, 13.0, ACCENT, true, false);
        let zr = ((c.zoom - 0.5) / 2.5).clamp(0.0, 1.0);
        self.draw_slider(rx + 22, cy + 274, rw - 44, zr, SliderKind::MediaZoom);

        self.text("适配模式", rx + 22, cy + 304, 80, 20, 12.5, TEXT_SEC, false, false);
        let fits = [
            ("铺满 Cover", c.fit == FitMode::Cover, HitAction::SetMediaFit(FitMode::Cover)),
            ("完整 Contain", c.fit == FitMode::Contain, HitAction::SetMediaFit(FitMode::Contain)),
            ("拉伸 Stretch", c.fit == FitMode::Stretch, HitAction::SetMediaFit(FitMode::Stretch)),
        ];
        self.draw_seg_row(rx + 104, cy + 300, rw - 126, 28, &fits);

        self.text("旋转角度", rx + 22, cy + 340, 80, 20, 12.5, TEXT_SEC, false, false);
        let rots = [(0u16, "0°"), (90, "90°"), (180, "180°"), (270, "270°")];
        self.draw_seg_row(rx + 104, cy + 336, rw - 126, 28, &rots.iter().map(|(d, l)| (*l, c.rotation == *d, HitAction::SetMediaRot(*d))).collect::<Vec<_>>());

        let osd_on = st.editor.theme().osd_enabled;
        self.btn(rx + 22, cy + 374, 152, 28, if osd_on { "叠加数据：开启" } else { "叠加数据：关闭" }, if osd_on { GREEN_BG } else { BG_CTRL }, HitAction::Send(UiCommand::ToggleOsdOverlay));
        self.btn(rx + 186, cy + 374, 118, 28, "恢复默认背景", [72, 38, 46], HitAction::Send(UiCommand::ClearMediaBackground));
        let cap_lbl = if st.is_capturing { "停止抓屏" } else { "桌面区域捕捉" };
        self.btn(rx + 316, cy + 374, 120, 28, cap_lbl, if st.is_capturing { CORAL_BG } else { BG_CTRL }, HitAction::Send(if st.is_capturing { UiCommand::StopCapture } else { UiCommand::StartCapture(CaptureRegion { x: 0, y: 0, width: 640, height: 640 }) }));

        // Local Media Shelf
        self.card(rx, cy + 428, rw, 224, 16.0);
        self.text(&format!("本地素材库（{}）", st.media_items.len()), rx + 22, cy + 442, 300, 20, 13.5, TEXT_PRI, true, false);
        if st.media_items.is_empty() {
            self.text("导入的图片、GIF 与视频会自动缓存在此处，点击即投放。", rx + 22, cy + 488, (rw - 44) as u32, 24, 12.5, TEXT_MUTED, false, true);
        } else {
            for (i, item) in st.media_items.iter().take(5).enumerate() {
                let ry = cy + 470 + i as i32 * 34;
                let (tag, tc) = match item.kind {
                    MediaKind::Image => ("图片", [24, 82, 114]),
                    MediaKind::Gif => ("GIF", [24, 96, 70]),
                    MediaKind::Video => ("视频", [76, 62, 140]),
                };
                let hov = self.is_hovered(rx + 18, ry, 368, 28);
                self.fill_rr(rx + 18, ry, 368, 28, 7.0, if hov { BG_CTRL_HOVER } else { BG_CARD_ALT });
                self.fill_rr(rx + 24, ry + 4, 42, 20, 5.0, tc);
                self.text(tag, rx + 24, ry + 4, 42, 20, 11.0, TEXT_PRI, true, true);
                self.text(&item.name, rx + 74, ry, 304, 28, 12.5, TEXT_PRI, false, false);
                self.zones.push(HitZone { x: rx + 18, y: ry, w: 368, h: 28, action: HitAction::Send(UiCommand::ApplyMediaItem(item.path.clone())), hoverable: true });
                self.btn(rx + 394, ry, 46, 28, "删", [78, 34, 42], HitAction::Send(UiCommand::DeleteMediaItem(item.id.clone())));
            }
        }
    }

    // ─── Tab 3: 自由排版 (Clean 3-Tab Theme Studio) ───────────────────────────
    fn draw_editor(&mut self, st: &UiSharedState, s: &UiStrings, cx: i32, cy: i32) {
        self.text("自由排版工作室", cx, cy, 400, 34, 26.0, TEXT_PRI, true, false);
        self.text("拖拽布局 · 3 栏精简检查器 · 可见路径管理", cx + 204, cy + 8, 420, 22, 13.0, TEXT_MUTED, false, false);

        // Left: Draggable Bezel Canvas
        let px = cx + 16;
        let py = cy + 68;
        self.draw_bezel_preview(st, px, py);
        self.zones.push(HitZone { x: px, y: py, w: 320, h: 320, action: HitAction::CanvasDrag { ox: px, oy: py }, hoverable: false });

        let sel_opt = st.editor.selected_widget().cloned();
        let sel_info = st.editor.selected_index_info();
        self.draw_editor_selection_overlay(st, px, py);

        // Compact Layer Switcher & Quick Edit Strip below Canvas
        self.card(cx, py + 362, 352, 126, 14.0);
        let cur_lbl = match (&sel_opt, sel_info) {
            (Some(w), Some((i, n))) => format!("{i}/{n} · {}", w.id),
            _ => "未选中组件".to_string(),
        };
        self.btn(cx + 14, py + 374, 62, 30, "< 上", BG_CTRL, HitAction::EditorSelectNext(-1));
        self.fill_rr(cx + 82, py + 374, 188, 30, 8.0, [15, 21, 32]);
        self.text(&cur_lbl, cx + 82, py + 374, 188, 30, 12.5, ACCENT, true, true);
        self.btn(cx + 276, py + 374, 62, 30, "下 >", BG_CTRL, HitAction::EditorSelectNext(1));

        let vis_lbl = if sel_opt.as_ref().is_some_and(|w| !w.visible) { "显示" } else { "隐藏" };
        self.btn(cx + 14, py + 412, 76, 28, "复制", BG_CTRL, HitAction::EditorDuplicate);
        self.btn(cx + 96, py + 412, 76, 28, vis_lbl, BG_CTRL, HitAction::EditorToggleVisible);
        self.btn(cx + 178, py + 412, 76, 28, "删除", [84, 34, 42], HitAction::EditorDelete);
        self.btn(cx + 260, py + 412, 78, 28, s.btn_osd_toggle, ACCENT_DARK, HitAction::EditorToggleOsd);

        self.btn(cx + 14, py + 448, 102, 28, s.btn_undo, BG_CTRL, HitAction::EditorUndo);
        self.btn(cx + 124, py + 448, 102, 28, s.btn_redo, BG_CTRL, HitAction::EditorRedo);
        self.btn(cx + 234, py + 448, 104, 28, "保存主题", [20, 92, 58], HitAction::EditorSave);

        if let Some(ref msg) = st.last_save_notice {
            let tc = if msg.contains("失败") { CORAL } else { GREEN };
            self.text(msg, cx + 6, py + 498, 340, 20, 12.0, tc, false, true);
        }

        // Right: Spacious 3-Tab Segmented Inspector
        let rx = cx + 382;
        let rw = 458;
        let tabs = [
            ("样式与数据", self.editor_tab == EditorSubTab::Style, HitAction::EditorTab(EditorSubTab::Style)),
            ("添加组件", self.editor_tab == EditorSubTab::Add, HitAction::EditorTab(EditorSubTab::Add)),
            ("主题管理", self.editor_tab == EditorSubTab::Themes, HitAction::EditorTab(EditorSubTab::Themes)),
        ];
        self.draw_seg_row(rx, cy + 52, rw, 36, &tabs);

        self.card(rx, cy + 102, rw, 536, 16.0);
        match self.editor_tab {
            EditorSubTab::Style => self.draw_editor_style(st, &sel_opt, rx, cy + 102, rw),
            EditorSubTab::Add => self.draw_editor_add(rx, cy + 102, rw),
            EditorSubTab::Themes => self.draw_editor_themes(st, rx, cy + 102, rw),
        }
    }

    fn draw_editor_style(&mut self, _st: &UiSharedState, sel_opt: &Option<aigo_render::OsdWidget>, rx: i32, ry: i32, rw: i32) {
        // Metric Binding
        self.text("绑定硬件指标", rx + 22, ry + 20, 200, 20, 13.0, TEXT_SEC, true, false);
        let metric_name = sel_opt.as_ref().and_then(|w| match &w.kind {
            WidgetKind::Metric { key, .. }
            | WidgetKind::ProgressBar { key, .. }
            | WidgetKind::ArcGauge { key, .. }
            | WidgetKind::Sparkline { key, .. } => Some(metric_label_zh(key)),
            WidgetKind::Clock { .. } => Some("实时时钟"),
            WidgetKind::Label { .. } => Some("固定文字"),
            WidgetKind::Rect { .. } => Some("背景卡片框"),
        }).unwrap_or("请先选中组件");
        self.btn(rx + 22, ry + 48, 70, 34, "< 上项", BG_CTRL, HitAction::EditorMetricCycle(-1));
        self.fill_rr(rx + 100, ry + 48, rw - 200, 34, 9.0, [14, 19, 30]);
        self.text(metric_name, rx + 100, ry + 48, (rw - 200) as u32, 34, 14.0, ACCENT, true, true);
        self.btn(rx + rw - 92, ry + 48, 70, 34, "下项 >", BG_CTRL, HitAction::EditorMetricCycle(1));

        // Font Family
        self.text("字体与字重", rx + 22, ry + 102, 200, 20, 13.0, TEXT_SEC, true, false);
        let font_lbl = sel_opt.as_ref().map(|w| font_family_label(&w.font_family)).unwrap_or("微软雅黑 / Segoe");
        let is_bold = sel_opt.as_ref().map(|w| w.bold).unwrap_or(true);
        self.btn(rx + 22, ry + 130, 62, 34, "<", BG_CTRL, HitAction::EditorFontCycle(-1));
        self.fill_rr(rx + 92, ry + 130, 204, 34, 9.0, [14, 19, 30]);
        self.text(font_lbl, rx + 92, ry + 130, 204, 34, 13.0, TEXT_PRI, true, true);
        self.btn(rx + 304, ry + 130, 62, 34, ">", BG_CTRL, HitAction::EditorFontCycle(1));
        self.btn(rx + 374, ry + 130, 62, 34, if is_bold { "粗体" } else { "常规" }, if is_bold { ACCENT_DARK } else { BG_CTRL }, HitAction::EditorToggleBold);

        // Context-Sensitive Style Slider
        let (p_label, p_val, p_ratio) = sel_opt.as_ref().map(|w| match &w.kind {
            WidgetKind::Label { font_size, .. }
            | WidgetKind::Metric { font_size, .. }
            | WidgetKind::Clock { font_size, .. } => {
                let px = normalize_font_px(*font_size);
                ("文字字号", format!("{} px", px as u16), ((px - 10.0) / 62.0).clamp(0.0, 1.0))
            }
            WidgetKind::ArcGauge { thickness, .. } => ("圆环粗细", format!("{thickness} px"), ((*thickness as f32 - 4.0) / 20.0).clamp(0.0, 1.0)),
            WidgetKind::Rect { alpha, .. } => ("不透明度", format!("{alpha}"), ((*alpha as f32 - 20.0) / 235.0).clamp(0.0, 1.0)),
            WidgetKind::ProgressBar { border_radius, .. } => ("进度圆角", format!("R {border_radius}"), (*border_radius as f32 / 16.0).clamp(0.0, 1.0)),
            WidgetKind::Sparkline { fill_alpha, .. } => ("底色透明", format!("{fill_alpha}"), ((*fill_alpha as f32 - 20.0) / 235.0).clamp(0.0, 1.0)),
        }).unwrap_or(("样式参数", "--".to_string(), 0.0));
        self.text(p_label, rx + 22, ry + 184, 120, 20, 13.0, TEXT_SEC, true, false);
        self.text(&p_val, rx + rw - 82, ry + 184, 60, 20, 13.0, ACCENT, true, false);
        self.draw_slider(rx + 22, ry + 212, rw - 44, p_ratio, SliderKind::WidgetStyleParam);

        // 10 Circular Color Dots with Active White Ring
        self.text("组件配色", rx + 22, ry + 250, 200, 20, 13.0, TEXT_SEC, true, false);
        let active_col = sel_opt.as_ref().map(|w| match &w.kind {
            WidgetKind::Label { color, .. }
            | WidgetKind::Metric { color, .. }
            | WidgetKind::ArcGauge { color, .. }
            | WidgetKind::Clock { color, .. }
            | WidgetKind::Sparkline { color, .. }
            | WidgetKind::Rect { color, .. } => *color,
            WidgetKind::ProgressBar { fill_color, .. } => *fill_color,
        });
        for (i, &col) in COLOR_PALETTE.iter().enumerate() {
            let cx_d = rx + 24 + i as i32 * 41;
            let cy_d = ry + 278;
            if active_col == Some(col) {
                self.stroke_rr(cx_d - 3, cy_d - 3, 34, 34, 17.0, TEXT_PRI, 2.0);
            }
            self.fill_rr(cx_d, cy_d, 28, 28, 14.0, col);
            self.zones.push(HitZone { x: cx_d - 2, y: cy_d - 2, w: 32, h: 32, action: HitAction::EditorColor(col), hoverable: true });
        }

        // Precision Position / Alignment / Size Controls
        let step = self.nudge_step;
        self.text("位置微调与尺寸", rx + 22, ry + 328, 200, 20, 13.0, TEXT_SEC, true, false);
        self.btn(rx + 22, ry + 356, 76, 34, "← 左", BG_CTRL, HitAction::EditorMove(-step, 0));
        self.btn(rx + 106, ry + 356, 76, 34, "右 →", BG_CTRL, HitAction::EditorMove(step, 0));
        self.btn(rx + 190, ry + 356, 76, 34, "↑ 上", BG_CTRL, HitAction::EditorMove(0, -step));
        self.btn(rx + 274, ry + 356, 76, 34, "下 ↓", BG_CTRL, HitAction::EditorMove(0, step));
        self.btn(rx + 358, ry + 356, 78, 34, "水平居中", ACCENT_DARK, HitAction::EditorCenterX);

        let steps = [(1, "1px"), (4, "4px"), (10, "10px")];
        self.draw_seg_row(rx + 22, ry + 402, 244, 30, &steps.iter().map(|(v, l)| (*l, step == *v, HitAction::EditorStep(*v))).collect::<Vec<_>>());
        self.btn(rx + 278, ry + 402, 76, 30, "上移层", BG_CTRL, HitAction::EditorLayer(1));
        self.btn(rx + 362, ry + 402, 74, 30, "下移层", BG_CTRL, HitAction::EditorLayer(-1));

        self.btn(rx + 22, ry + 448, 98, 32, "宽度 -", BG_CTRL, HitAction::EditorResize(-12, 0));
        self.btn(rx + 128, ry + 448, 98, 32, "宽度 +", BG_CTRL, HitAction::EditorResize(12, 0));
        self.btn(rx + 234, ry + 448, 98, 32, "高度 -", BG_CTRL, HitAction::EditorResize(0, -10));
        self.btn(rx + 340, ry + 448, 96, 32, "高度 +", BG_CTRL, HitAction::EditorResize(0, 10));
        if let Some(sel) = sel_opt {
            self.text(&format!("坐标 X={}  Y={}  ·  尺寸 {}×{}  ·  层级 {}", sel.x, sel.y, sel.w, sel.h, sel.z_index), rx + 22, ry + 494, (rw - 44) as u32, 22, 12.0, TEXT_MUTED, false, true);
        }
    }

    fn draw_editor_add(&mut self, rx: i32, ry: i32, rw: i32) {
        self.text("点击卡片向冷头画布添加新组件", rx + 22, ry + 22, 360, 22, 14.0, TEXT_PRI, true, false);
        let cards = [
            ("+ 数值指标", "CPU/GPU 频率、温度、功耗等", [20, 62, 92], HitAction::EditorAddMetric),
            ("+ 圆形仪表", "带弧形进度与大字数值", [18, 70, 58], HitAction::EditorAddArc),
            ("+ 进度条", "内存 / 显存 / 负载条", [58, 52, 98], HitAction::EditorAddBar),
            ("+ 实时时钟", "HH:MM:SS 大字时间", [38, 52, 86], HitAction::EditorAddClock),
            ("+ 趋势曲线", "实时负载波动折线", [24, 62, 88], HitAction::EditorAddSpark),
            ("+ 半透明底板", "衬托文字提升视频可读性", [36, 44, 62], HitAction::EditorAddCard),
        ];
        for (i, (title, desc, col, act)) in cards.iter().enumerate() {
            let x = rx + 22 + (i as i32 % 2) * 214;
            let y = ry + 62 + (i as i32 / 2) * 96;
            let hov = self.is_hovered(x, y, 200, 82);
            self.fill_rr(x, y, 200, 82, 12.0, if hov { lighten(*col, 12) } else { *col });
            self.stroke_rr(x, y, 200, 82, 12.0, BORDER_SUBTLE, 1.0);
            self.text(title, x + 16, y + 18, 168, 24, 15.0, TEXT_PRI, true, false);
            self.text(desc, x + 16, y + 48, 168, 20, 11.5, [205, 220, 240], false, false);
            self.zones.push(HitZone { x, y, w: 200, h: 82, action: act.clone(), hoverable: true });
        }

        self.text("快速切换画布背景", rx + 22, ry + 368, 220, 22, 13.5, TEXT_SEC, true, false);
        self.btn(rx + 22, ry + 402, 132, 38, "图片 / GIF", [0, 118, 166], HitAction::Send(UiCommand::PickImageOrGif));
        self.btn(rx + 164, ry + 402, 132, 38, "视频自动循环", [72, 78, 168], HitAction::Send(UiCommand::PickVideo));
        self.btn(rx + 306, ry + 402, 130, 38, "清空全部组件", [92, 36, 44], HitAction::EditorClear);

        self.btn(rx + 22, ry + 454, 98, 34, "纯黑", [0, 0, 0], HitAction::EditorBgColor([0, 0, 0]));
        self.stroke_rr(rx + 22, ry + 454, 98, 34, 10.0, BORDER_SUBTLE, 1.0);
        self.btn(rx + 130, ry + 454, 98, 34, "深海蓝", [10, 18, 32], HitAction::EditorBgColor([10, 18, 32]));
        self.stroke_rr(rx + 130, ry + 454, 98, 34, 10.0, BORDER_SUBTLE, 1.0);
        self.btn(rx + 238, ry + 454, 98, 34, "石墨灰", [24, 28, 38], HitAction::EditorBgColor([24, 28, 38]));
        self.btn(rx + 346, ry + 454, (rw - 368) as i32, 34, "青暗", [6, 24, 34], HitAction::EditorBgColor([6, 24, 34]));
    }

    fn draw_editor_themes(&mut self, st: &UiSharedState, rx: i32, ry: i32, rw: i32) {
        self.text("主题文件管理", rx + 22, ry + 20, 200, 22, 14.5, TEXT_PRI, true, false);
        self.btn(rx + rw - 112, ry + 18, 90, 28, "打开目录", BG_CTRL, HitAction::Send(UiCommand::OpenThemesFolder));

        let dir_txt = shorten_path_tail(&st.config.theme_dir.to_string_lossy(), 44);
        self.fill_rr(rx + 22, ry + 54, rw - 44, 30, 8.0, [14, 19, 30]);
        self.text(&dir_txt, rx + 32, ry + 54, (rw - 64) as u32, 30, 11.5, TEXT_SEC, false, false);

        self.btn(rx + 22, ry + 98, 100, 36, "保存覆盖", [20, 96, 60], HitAction::EditorSave);
        self.btn(rx + 130, ry + 98, 106, 36, "另存新主题", [18, 86, 124], HitAction::Send(UiCommand::SaveThemeAsNew));
        self.btn(rx + 244, ry + 98, 92, 36, "导出 JSON", BG_CTRL, HitAction::Send(UiCommand::ExportThemeDialog));
        self.btn(rx + 344, ry + 98, 92, 36, "导入 JSON", BG_CTRL, HitAction::Send(UiCommand::ImportThemeDialog));

        self.text(&format!("已保存主题（{}）", st.saved_themes.len()), rx + 22, ry + 150, 240, 20, 13.0, TEXT_SEC, true, false);
        if st.saved_themes.is_empty() {
            self.text("暂无已保存主题，点击“另存新主题”即可生成 JSON 文件。", rx + 22, ry + 190, (rw - 44) as u32, 24, 12.2, TEXT_MUTED, false, true);
        } else {
            for (i, (label, path)) in st.saved_themes.iter().take(4).enumerate() {
                let iy = ry + 178 + i as i32 * 36;
                let active = st.mirx_active_name.is_none() && st.editor.theme().id == *label;
                let hov = self.is_hovered(rx + 22, iy, rw - 102, 30);
                self.fill_rr(rx + 22, iy, rw - 102, 30, 8.0, if active { ACCENT_DARK } else if hov { BG_CTRL_HOVER } else { BG_CARD_ALT });
                self.text(&format!("{label}.json"), rx + 34, iy, (rw - 126) as u32, 30, 12.5, if active { ACCENT } else { TEXT_PRI }, active, false);
                self.zones.push(HitZone { x: rx + 22, y: iy, w: rw - 102, h: 30, action: HitAction::Send(UiCommand::LoadSavedTheme(path.clone())), hoverable: true });
                self.btn(rx + rw - 72, iy, 50, 30, "删", [82, 34, 42], HitAction::Send(UiCommand::DeleteSavedTheme(path.clone())));
            }
        }

        // Track B: Dynamic .mirx VM Modules
        self.fill_rect(rx + 22, ry + 332, rw - 44, 1, BORDER_CARD);
        self.text(&format!("动态模块 (.mirx · {})", st.mirx_themes.len()), rx + 22, ry + 344, 240, 22, 13.0, VIOLET, true, false);
        if st.mirx_active_name.is_some() {
            self.btn(rx + rw - 160, ry + 341, 62, 26, "退出", [82, 34, 42], HitAction::Send(UiCommand::UnloadMirx));
        }
        self.btn(rx + rw - 92, ry + 341, 70, 26, "热重载", [62, 48, 112], HitAction::Send(UiCommand::ReloadMirx));

        if st.mirx_themes.is_empty() {
            self.text("未发现 .mirx 模块（可放入 themes/mirx/ 目录自动识别）", rx + 22, ry + 388, (rw - 44) as u32, 24, 11.8, TEXT_MUTED, false, true);
        } else {
            for (i, entry) in st.mirx_themes.iter().take(3).enumerate() {
                let my = ry + 378 + i as i32 * 38;
                let fname = format!("{}.mirx", entry.name);
                let active = st.mirx_active_name.as_deref() == Some(fname.as_str());
                let hov = self.is_hovered(rx + 22, my, rw - 44, 32);
                self.fill_rr(rx + 22, my, rw - 44, 32, 8.0, if active { [48, 38, 92] } else if hov { BG_CTRL_HOVER } else { BG_CARD_ALT });
                if active {
                    self.stroke_rr(rx + 22, my, rw - 44, 32, 8.0, VIOLET, 1.0);
                }
                self.text(&fname, rx + 34, my, (rw - 160) as u32, 32, 12.6, if active { VIOLET } else { TEXT_PRI }, active, false);
                let badge = if active { "运行中" } else { "点击加载" };
                self.text(badge, rx + rw - 112, my, 80, 32, 11.2, if active { GREEN } else { TEXT_MUTED }, active, true);
                self.zones.push(HitZone { x: rx + 22, y: my, w: rw - 44, h: 32, action: HitAction::Send(UiCommand::LoadMirx(entry.path.clone())), hoverable: true });
            }
        }
        if let Some(ref err) = st.mirx_error {
            let short_err = shorten_path_tail(err, 48);
            self.text(&short_err, rx + 22, ry + 500, (rw - 44) as u32, 20, 11.2, CORAL, false, false);
        }
    }

    // ─── Tab 4: 硬件监控 (Grouped Live Data w/ Mini Bars | Specs) ────────────
    fn draw_sysinfo(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        self.text("硬件监控", cx, cy, 240, 34, 26.0, TEXT_PRI, true, false);
        let tabs = [
            ("实时数据", !self.sys_show_specs, HitAction::SysSubTab(false)),
            ("硬件规格详单", self.sys_show_specs, HitAction::SysSubTab(true)),
        ];
        self.draw_seg_row(cx + 580, cy + 2, 260, 34, &tabs);

        if self.sys_show_specs {
            self.card(cx, cy + 54, 840, 480, 16.0);
            let rows = [
                ("处理器 (CPU)", format!("{} ({} 逻辑核心)", st.spec.cpu_brand, st.spec.cpu_cores)),
                ("独立显卡 (GPU)", st.spec.gpu_name.clone()),
                ("驱动 / 显存", format!("{}  ·  {} MB", st.spec.gpu_driver, st.spec.gpu_vram_mb)),
                ("系统内存", format!("{} MB ({:.1} GB)", st.spec.mem_total_mb, st.spec.mem_total_mb as f32 / 1024.0)),
                ("主板型号", format!("{} {}", st.spec.motherboard_vendor, st.spec.motherboard_product)),
                ("BIOS 版本", st.spec.bios_version.clone()),
                ("操作系统", format!("{} (Build {})", st.spec.os_name, st.spec.os_build)),
                ("存储设备", st.spec.disks.join("  |  ")),
            ];
            for (i, (k, v)) in rows.iter().enumerate() {
                let y = cy + 84 + i as i32 * 52;
                self.text(k, cx + 28, y, 160, 30, 13.5, TEXT_MUTED, false, false);
                self.text(v, cx + 196, y, 616, 30, 14.5, TEXT_PRI, true, false);
                if i < rows.len() - 1 {
                    self.fill_rect(cx + 28, y + 40, 784, 1, [30, 40, 58]);
                }
            }
            return;
        }

        let unit = st.config.temp_unit;
        let sections: [(&str, [(&str, &str, [u8; 3]); 4]); 3] = [
            ("处理器 · CPU", [
                ("CPU 占用", "cpu_usage", ACCENT),
                ("CPU 频率", "cpu_freq", [92, 200, 255]),
                ("CPU 温度*", "cpu_temp", AMBER),
                ("CPU 功耗*", "cpu_power", [255, 160, 92]),
            ]),
            ("显卡 · GPU", [
                ("GPU 温度", "gpu_temp", GREEN),
                ("GPU 负载", "gpu_usage", [80, 232, 178]),
                ("GPU 功耗", "gpu_power", AMBER),
                ("核心频率", "gpu_freq", ACCENT),
            ]),
            ("显存 / 内存 / 网络", [
                ("显存用量", "gpu_mem", VIOLET),
                ("内存占用", "mem_usage", [122, 166, 255]),
                ("网络下行", "net_rx", [96, 208, 255]),
                ("网络上行", "net_tx", [255, 142, 112]),
            ]),
        ];

        for (s_idx, (heading, items)) in sections.iter().enumerate() {
            let sy = cy + 56 + s_idx as i32 * 160;
            self.text(heading, cx + 4, sy, 300, 22, 13.5, TEXT_SEC, true, false);
            for (i, (lbl, key, col)) in items.iter().enumerate() {
                let x = cx + i as i32 * 213;
                let y = sy + 28;
                self.card(x, y, 200, 112, 14.0);
                self.text(lbl, x + 16, y + 14, 168, 20, 12.5, TEXT_MUTED, false, false);
                let val = st.telemetry.metric_by_key(key, unit);
                let fsz = if val.len() >= 9 { 21.0 } else { 28.0 };
                self.text(&val, x + 16, y + 40, 168, 38, fsz, *col, true, false);
                // Mini sleek progress bar inside each card
                let ratio = st.telemetry.metric_ratio_by_key(key);
                self.fill_rr(x + 16, y + 90, 168, 6, 3.0, [26, 36, 54]);
                let fw = (168.0 * ratio).round() as i32;
                if fw >= 3 {
                    self.fill_rr(x + 16, y + 90, fw, 6, 3.0, *col);
                }
            }
        }

        // Sensor Bridge Status Banner
        self.card(cx, cy + 544, 839, 76, 14.0);
        let extra = format!(
            "已运行 {}  ·  显存频率 {}  ·  GPU 风扇 {}  ·  档位 {}  ·  水泵* {}  ·  磁盘 {}",
            st.telemetry.metric_by_key("uptime", unit),
            st.telemetry.metric_by_key("gpu_mem_freq", unit),
            st.telemetry.metric_by_key("gpu_fan", unit),
            st.telemetry.metric_by_key("gpu_pstate", unit),
            st.telemetry.metric_by_key("pump_rpm", unit),
            st.telemetry.metric_by_key("disk_usage", unit),
        );
        self.text(&extra, cx + 20, cy + 558, 800, 22, 13.0, TEXT_PRI, false, false);
        let (b_msg, b_col) = match st.telemetry.sensor_source.as_deref() {
            Some(src) => (format!("传感器桥接已连接：{src}（严格只读，永不写入风扇/水泵控制器）"), GREEN),
            None => ("未检测到 CPU 温度源：开启 HWiNFO64 / AIDA64 / MSI Afterburner / LibreHardwareMonitor 共享内存或 Web 服务即可自动读取".to_string(), AMBER),
        };
        self.text(&b_msg, cx + 20, cy + 586, 800, 20, 11.8, b_col, false, false);
    }

    // ─── Tab 5: 系统与诊断 (Settings | Diagnostics & Memory Breakdown) ────────
    fn draw_settings(&mut self, st: &UiSharedState, cx: i32, cy: i32) {
        self.text("系统与诊断", cx, cy, 240, 34, 26.0, TEXT_PRI, true, false);
        let tabs = [
            ("偏好设置", !self.settings_show_diag, HitAction::SettingsSubTab(false)),
            ("诊断与资源占用", self.settings_show_diag, HitAction::SettingsSubTab(true)),
        ];
        self.draw_seg_row(cx + 560, cy + 2, 280, 34, &tabs);

        if !self.settings_show_diag {
            self.card(cx, cy + 54, 840, 268, 16.0);
            self.text("常规与显示", cx + 24, cy + 72, 200, 22, 14.5, TEXT_PRI, true, false);
            self.btn(cx + 24, cy + 108, 250, 42, &format!("界面语言：{}", st.config.language.label()), BG_CTRL, HitAction::Send(UiCommand::SetLanguage(st.config.language.next())));
            let next_unit = match st.config.temp_unit { TempUnit::Celsius => TempUnit::Fahrenheit, TempUnit::Fahrenheit => TempUnit::Celsius };
            self.btn(cx + 292, cy + 108, 250, 42, &format!("温度单位：{}", st.config.temp_unit.suffix()), BG_CTRL, HitAction::Send(UiCommand::SetTempUnit(next_unit)));
            let next_rate = match st.config.sample_rate { SampleRate::Low => SampleRate::Mid, SampleRate::Mid => SampleRate::High, SampleRate::High => SampleRate::Low };
            self.btn(cx + 560, cy + 108, 256, 42, &format!("采样频率：{}", st.config.sample_rate.as_str()), BG_CTRL, HitAction::Send(UiCommand::SetSampleRate(next_rate)));

            self.btn(cx + 24, cy + 170, 250, 42, if st.config.sleep_on_lock { "锁屏自动息屏：开启" } else { "锁屏自动息屏：关闭" }, if st.config.sleep_on_lock { GREEN_BG } else { BG_CTRL }, HitAction::Send(UiCommand::ToggleSleepOnLock));
            self.btn(cx + 292, cy + 170, 250, 42, if st.config.autostart { "开机自启：开启" } else { "开机自启：关闭" }, if st.config.autostart { GREEN_BG } else { BG_CTRL }, HitAction::Send(UiCommand::ToggleAutostart));
            self.btn(cx + 560, cy + 170, 256, 42, if st.config.minimize_to_tray { "关闭/最小化进托盘：开启" } else { "关闭/最小化进托盘：关闭" }, if st.config.minimize_to_tray { GREEN_BG } else { BG_CTRL }, HitAction::Send(UiCommand::ToggleMinimizeToTray));

            self.text("开启开机自启后将以 --minimized 静默启动到系统托盘；左键托盘图标还原主窗口，右键可唤醒/息屏/退出。", cx + 24, cy + 232, 792, 22, 12.2, TEXT_MUTED, false, false);
            self.btn(cx + 24, cy + 266, 180, 38, "立即保存配置", [20, 96, 60], HitAction::Send(UiCommand::SaveConfig));
            return;
        }

        // Diagnostics & Side-by-Side CPU + Memory Resource Cards
        let ui_buf_mb = self.rgba.len() as f32 / (1024.0 * 1024.0);
        let preview_mb = st.preview_rgb.len() as f32 / (1024.0 * 1024.0);
        let priv_mb = st.telemetry.process_private_mb;
        let ws_mb = st.telemetry.process_rss_mb;

        // Left Card: CPU Usage & Minimized Power-Saving Status
        let lw = 412;
        self.card(cx, cy + 54, lw, 264, 16.0);
        self.text("CPU 占用与后台节能", cx + 20, cy + 68, 260, 22, 14.5, TEXT_PRI, true, false);

        let proc_cpu = st.telemetry.process_cpu_pct;
        let proc_cpu_col = if proc_cpu < 3.0 {
            GREEN
        } else if proc_cpu >= 8.0 {
            AMBER
        } else {
            ACCENT
        };
        // Two KPI tiles
        self.fill_rr(cx + 20, cy + 98, 180, 54, 10.0, [14, 20, 32]);
        self.text("本程序 CPU", cx + 32, cy + 104, 100, 16, 11.2, TEXT_MUTED, false, false);
        self.text(&format!("{proc_cpu:.1}%"), cx + 32, cy + 120, 156, 26, 20.5, proc_cpu_col, true, false);

        self.fill_rr(cx + 212, cy + 98, 180, 54, 10.0, [14, 20, 32]);
        self.text("系统总 CPU", cx + 224, cy + 104, 100, 16, 11.2, TEXT_MUTED, false, false);
        self.text(
            &format!("{:.1}%", st.telemetry.cpu_usage_pct),
            cx + 224,
            cy + 120,
            156,
            26,
            20.5,
            VIOLET,
            true,
            false,
        );

        let single_core_pct = (st.render_ms as f32 * st.live_fps / 10.0).clamp(0.0, 100.0);
        let usb_ms = st.device_status.last_frame_ms as f32;
        let cpu_bars = [
            ("渲染 / 解码单核负载", single_core_pct, 100.0, format!("{single_core_pct:.1}%"), ACCENT),
            ("USB 推流单帧耗时", usb_ms, 30.0, format!("{usb_ms:.1} ms"), AMBER),
        ];
        for (i, (label, val, max_v, txt, col)) in cpu_bars.iter().enumerate() {
            let y = cy + 166 + i as i32 * 38;
            self.text(label, cx + 20, y, 240, 16, 11.8, TEXT_SEC, false, false);
            self.text(txt, cx + 306, y, 86, 16, 12.0, *col, true, false);
            self.fill_rr(cx + 20, y + 20, 372, 7, 3.5, [26, 36, 54]);
            let fw = ((val / max_v).clamp(0.02, 1.0) * 372.0).round() as i32;
            self.fill_rr(cx + 20, y + 20, fw, 7, 3.5, *col);
        }

        // Minimized On-Demand Sensor Summary Pill
        self.fill_rr(cx + 20, cy + 244, 372, 58, 9.0, [14, 20, 32]);
        let active_n = st.theme_telemetry_mask.active_sensor_count();
        self.text(
            &format!("最小化按需采集（{} 项传感器活跃）", active_n),
            cx + 32,
            cy + 252,
            348,
            18,
            11.8,
            if active_n == 0 { GREEN } else { ACCENT },
            true,
            false,
        );
        let desc = shorten_path_tail(&st.theme_telemetry_mask.describe_active_zh(), 34);
        self.text(&desc, cx + 32, cy + 274, 348, 18, 11.2, TEXT_SEC, false, false);

        // Right Card: Real-Time Memory Breakdown
        let rx = cx + 428;
        let rw = 412;
        self.card(rx, cy + 54, rw, 264, 16.0);
        self.text("实时内存占用", rx + 20, cy + 68, 150, 22, 14.5, TEXT_PRI, true, false);
        self.text(
            &format!("专用 {priv_mb:.1}M · 工作集 {ws_mb:.1}M"),
            rx + 178,
            cy + 71,
            214,
            18,
            11.5,
            ACCENT,
            false,
            false,
        );

        let bars = [
            ("4K UI 帧缓冲（托盘释放为 0 MB）", ui_buf_mb, 32.0, ACCENT),
            ("中文字体缓存（已去重粗体）", 19.0, 40.0, GREEN),
            ("视频解码 + NVML 驱动缓冲", (priv_mb - ui_buf_mb - 20.0 - preview_mb).max(0.0), 120.0, AMBER),
            ("冷头镜像与协议帧队列", preview_mb + 1.2, 8.0, VIOLET),
        ];
        for (i, (label, mb, max_mb, col)) in bars.iter().enumerate() {
            let y = cy + 106 + i as i32 * 48;
            self.text(label, rx + 20, y, 276, 18, 12.0, TEXT_SEC, false, false);
            self.text(&format!("{mb:.1} MB"), rx + 318, y, 74, 18, 12.2, *col, true, false);
            self.fill_rr(rx + 20, y + 22, 372, 8, 4.0, [26, 36, 54]);
            let fw = ((mb / max_mb).clamp(0.02, 1.0) * 372.0).round() as i32;
            self.fill_rr(rx + 20, y + 22, fw, 8, 4.0, *col);
        }

        // Bottom Card: Device Connection & Logs
        self.card(cx, cy + 334, 840, 286, 16.0);
        let d = &st.device_status;
        self.text(&format!("设备状态：{}  ·  实时推流：{}  ·  重连：{} 次", d.state.as_str(), d.realtime_enabled, d.reconnect_count), cx + 24, cy + 352, 480, 24, 14.0, ACCENT, true, false);
        self.btn(cx + 528, cy + 348, 138, 32, "握手探活", BG_CTRL, HitAction::Send(UiCommand::ProbeDevice));
        self.btn(cx + 678, cy + 348, 138, 32, "启用实时模式", [20, 88, 56], HitAction::Send(UiCommand::SetRealtime(true)));

        self.fill_rr(cx + 22, cy + 392, 796, 212, 10.0, [13, 17, 26]);
        for (i, line) in st.logs.iter().rev().take(9).enumerate() {
            self.text(line, cx + 34, cy + 402 + i as i32 * 21, 772, 19, 12.0, TEXT_SEC, false, false);
        }
    }

    // ─── Shared Modern Controls ───────────────────────────────────────────────
    fn draw_slider(&mut self, x: i32, y: i32, w: i32, ratio: f32, kind: SliderKind) {
        let r = ratio.clamp(0.0, 1.0);
        let cy = y + 6;
        self.fill_rr(x, cy, w, 6, 3.0, [30, 40, 60]);
        let fw = (w as f32 * r).round() as i32;
        if fw >= 3 {
            self.fill_rr(x, cy, fw, 6, 3.0, ACCENT);
        }
        let thumb_x = (x + fw - 8).clamp(x, x + w - 16);
        self.fill_rr(thumb_x, cy - 5, 16, 16, 8.0, TEXT_PRI);
        self.fill_rr(thumb_x + 4, cy - 1, 8, 8, 4.0, ACCENT);
        self.zones.push(HitZone {
            x,
            y: y - 4,
            w,
            h: 26,
            action: HitAction::Slider { kind, x, w },
            hoverable: true,
        });
    }

    fn draw_seg_row(&mut self, x: i32, y: i32, w: i32, h: i32, items: &[(&str, bool, HitAction)]) {
        if items.is_empty() {
            return;
        }
        self.fill_rr(x, y, w, h, 9.0, [14, 19, 30]);
        let n = items.len() as i32;
        let iw = (w - 6) / n;
        for (i, (label, active, act)) in items.iter().enumerate() {
            let ix = x + 3 + i as i32 * iw;
            let cur_w = if i == items.len() - 1 { (x + w - 3) - ix } else { iw };
            let hov = self.is_hovered(ix, y + 3, cur_w, h - 6);
            if *active {
                self.fill_rr(ix, y + 3, cur_w, h - 6, 7.0, [28, 62, 92]);
                self.stroke_rr(ix, y + 3, cur_w, h - 6, 7.0, [0, 152, 196], 1.0);
            } else if hov {
                self.fill_rr(ix, y + 3, cur_w, h - 6, 7.0, [24, 32, 48]);
            }
            let fsz = if h <= 28 { 11.8 } else { 12.8 };
            self.text(label, ix + 2, y, (cur_w - 4).max(1) as u32, h as u32, fsz, if *active { ACCENT } else { TEXT_SEC }, *active, true);
            self.zones.push(HitZone { x: ix, y, w: cur_w, h, action: act.clone(), hoverable: true });
        }
    }

    fn btn(&mut self, x: i32, y: i32, w: i32, h: i32, label: &str, col: [u8; 3], action: HitAction) {
        let hov = self.is_hovered(x, y, w, h);
        let bg = if hov { lighten(col, 16) } else { col };
        self.fill_rr(x, y, w, h, 9.0, bg);
        let fsz = if h <= 26 { 11.5 } else if h <= 32 { 12.5 } else { 13.5 };
        self.text(label, x + 4, y, (w - 8).max(1) as u32, h as u32, fsz, TEXT_PRI, true, true);
        self.zones.push(HitZone { x, y, w, h, action, hoverable: true });
    }

    fn card(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32) {
        self.fill_rr(x, y, w, h, radius, BG_CARD);
        self.stroke_rr(x, y, w, h, radius, BORDER_CARD, 1.0);
    }

    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: [u8; 3]) {
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = (self.sx(x + w) - px0).max(1);
        let ph = (self.sx(y + h) - py0).max(1);
        fill_rect_rgba(&mut self.rgba, self.phys_w as u32, self.phys_h as u32, px0, py0, pw, ph, col);
    }

    fn fill_rr(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32, col: [u8; 3]) {
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = (self.sx(x + w) - px0).max(1);
        let ph = (self.sx(y + h) - py0).max(1);
        let r = self.sr(radius);
        let bw = self.phys_w as u32;
        let bh = self.phys_h as u32;
        fill_rounded_rect_rgba(&mut self.rgba, bw, bh, px0, py0, pw, ph, r, col);
    }

    fn stroke_rr(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32, col: [u8; 3], width_l: f32) {
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = (self.sx(x + w) - px0).max(1);
        let ph = (self.sx(y + h) - py0).max(1);
        let r = self.sr(radius);
        let stroke_w = (width_l * self.scale).clamp(1.0, 3.0);
        let bw = self.phys_w as u32;
        let bh = self.phys_h as u32;
        stroke_rounded_rect_rgba(&mut self.rgba, bw, bh, px0, py0, pw, ph, r, stroke_w, col);
    }

    fn blit_rgb(&mut self, src: &[u8], sw: u16, sh: u16, dx: i32, dy: i32, dw: i32, dh: i32) {
        let px0 = self.sx(dx);
        let py0 = self.sx(dy);
        let pw = self.sw(dw);
        let ph = self.sw(dh);
        blit_rgb_to_rgba(&mut self.rgba, self.phys_w as u32, self.phys_h as u32, src, sw, sh, px0, py0, pw, ph);
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, msg: &str, x: i32, y: i32, w: u32, h: u32, px_size: f32, color: [u8; 3], bold: bool, centered: bool) {
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = self.sw(w as i32) as u32;
        let ph = self.sw(h as i32) as u32;
        let scaled_px = px_size * self.scale;
        let bw = self.phys_w as u32;
        let bh = self.phys_h as u32;
        draw_text_aa_rgba(&mut self.rgba, bw, bh, msg, px0, py0, pw, ph, scaled_px, color, bold, centered);
    }
}

/// Launches the native `mirui 0.64` desktop control window (`SoftbufferHost`, 1120x720 logical,
/// rendered directly at native physical pixels in RGBA8888).
pub fn launch_desktop_app(
    shared: Arc<Mutex<UiSharedState>>,
    cmd_tx: mpsc::Sender<UiCommand>,
    on_window_ready: impl FnOnce() + 'static,
    is_window_visible: impl Fn() -> bool + 'static,
) -> Result<(), SoftbufferError> {
    let title = {
        let lang = shared.lock().map(|s| s.config.language).unwrap_or_default();
        UiStrings::localized_title(lang)
    };

    let painter_rc = std::rc::Rc::new(std::cell::RefCell::new(DesktopPainter::new(shared, cmd_tx)));
    let tick_painter = std::rc::Rc::clone(&painter_rc);
    let click_painter = std::rc::Rc::clone(&painter_rc);

    let img_entity_slot: std::rc::Rc<std::cell::Cell<Option<Entity>>> = std::rc::Rc::new(std::cell::Cell::new(None));
    let build_slot = std::rc::Rc::clone(&img_entity_slot);

    SoftbufferHost::new(title, WIN_W, WIN_H).run_with_hooks(
        move |surface: SoftbufferSurface, _waker| {
            on_window_ready();

            let (phys_w_u32, phys_h_u32) = surface.physical_size();
            let (log_w, log_h) = surface.logical_size();
            let scale = surface.scale_factor().to_f32().max(1.0);
            let phys_w = phys_w_u32.clamp(1, u16::MAX as u32) as u16;
            let phys_h = phys_h_u32.clamp(1, u16::MAX as u32) as u16;
            painter_rc.borrow_mut().sync_surface(phys_w, phys_h, log_w, log_h, scale);

            let mut app = App::new(surface);
            let root = app.spawn_root().bg_color(Color::rgba(BG_BASE[0], BG_BASE[1], BG_BASE[2], 255)).id();
            let (initial_rgba, tw, th) = painter_rc
                .borrow_mut()
                .repaint_if_needed()
                .unwrap_or_else(|| (vec![255u8; phys_w as usize * phys_h as usize * 4], phys_w, phys_h));
            let tex = Texture::from_vec(initial_rgba, tw, th, ColorFormat::RGBA8888)
                .expect("valid desktop framebuffer texture");
            let img_entity = mirui::ui::widgets::builtin::spawn_image(&mut app.world, root);
            if let Some(img) = app.world.get_mut::<Image>(img_entity) {
                img.src = ImageSource::from(tex);
            }
            app.world.insert(img_entity, LayoutStyle {
                position: Position::Absolute,
                width: Dimension::Px(Fixed::from_int(log_w as i32)),
                height: Dimension::Px(Fixed::from_int(log_h as i32)),
                ..LayoutStyle::default()
            });
            let _ = build_slot.set(Some(img_entity));

            app.add_plugin(ClickPlugin { painter: click_painter });
            app.world.mark_subtree_dirty(root);
            app
        },
        move |app, _tick: HostTick| {
            // Release 4K UI buffers completely while hidden in tray or minimized!
            if !is_window_visible() {
                if tick_painter.borrow_mut().release_backing_for_tray() {
                    if let Some(entity) = img_entity_slot.get() {
                        if let Ok(tiny) = Texture::from_vec(vec![0, 0, 0, 255], 1, 1, ColorFormat::RGBA8888) {
                            if let Some(img) = app.world.get_mut::<Image>(entity) {
                                img.src = ImageSource::from(tiny);
                            }
                        }
                    }
                }
                return false;
            }
            let (phys_w_u32, phys_h_u32) = app.backend.physical_size();
            let (log_w, log_h) = app.backend.logical_size();
            let scale = app.backend.scale_factor().to_f32().max(1.0);
            let phys_w = phys_w_u32.clamp(1, u16::MAX as u32) as u16;
            let phys_h = phys_h_u32.clamp(1, u16::MAX as u32) as u16;
            let size_changed = tick_painter.borrow_mut().sync_surface(phys_w, phys_h, log_w, log_h, scale);

            if let Some((rgba, tw, th)) = tick_painter.borrow_mut().repaint_if_needed() {
                if let Some(entity) = img_entity_slot.get() {
                    if let Ok(tex) = Texture::from_vec(rgba, tw, th, ColorFormat::RGBA8888) {
                        if let Some(img) = app.world.get_mut::<Image>(entity) {
                            img.src = ImageSource::from(tex);
                        }
                        if size_changed {
                            app.world.insert(entity, LayoutStyle {
                                position: Position::Absolute,
                                width: Dimension::Px(Fixed::from_int(log_w as i32)),
                                height: Dimension::Px(Fixed::from_int(log_h as i32)),
                                ..LayoutStyle::default()
                            });
                        }
                        app.world.mark_subtree_dirty(entity);
                    }
                }
            }
            true
        },
    )
}

#[inline]
fn lighten(col: [u8; 3], delta: u8) -> [u8; 3] {
    [
        col[0].saturating_add(delta),
        col[1].saturating_add(delta),
        col[2].saturating_add(delta),
    ]
}

fn shorten_path_tail(path: &str, max_chars: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max_chars {
        return path.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let tail: String = chars[chars.len() - keep..].iter().collect();
    format!("...{tail}")
}

#[allow(clippy::too_many_arguments)]
fn fill_rect_rgba(rgba: &mut [u8], buf_w: u32, buf_h: u32, x: i32, y: i32, w: i32, h: i32, col: [u8; 3]) {
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(buf_w as i32);
    let y1 = (y + h).min(buf_h as i32);
    for py in y0..y1 {
        let row = (py as usize) * (buf_w as usize) * 4;
        for px in x0..x1 {
            let i = row + (px as usize) * 4;
            rgba[i] = col[0];
            rgba[i + 1] = col[1];
            rgba[i + 2] = col[2];
            rgba[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect_rgba(rgba: &mut [u8], buf_w: u32, buf_h: u32, x: i32, y: i32, w: i32, h: i32, radius: f32, col: [u8; 3]) {
    if w <= 0 || h <= 0 { return; }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let half_w = w as f32 * 0.5 - r;
    let half_h = h as f32 * 0.5 - r;
    let cx = x as f32 + w as f32 * 0.5;
    let cy = y as f32 + h as f32 * 0.5;
    let x0 = x.max(0);
    let y0 = y.max(0);
    let x1 = (x + w).min(buf_w as i32);
    let y1 = (y + h).min(buf_h as i32);
    for py in y0..y1 {
        let dy = ((py as f32 + 0.5) - cy).abs() - half_h;
        let row = (py as usize) * (buf_w as usize) * 4;
        for px in x0..x1 {
            let dx = ((px as f32 + 0.5) - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov <= 0.004 { continue; }
            let i = row + (px as usize) * 4;
            let inv = 1.0 - cov;
            rgba[i] = (col[0] as f32 * cov + rgba[i] as f32 * inv).round() as u8;
            rgba[i + 1] = (col[1] as f32 * cov + rgba[i + 1] as f32 * inv).round() as u8;
            rgba[i + 2] = (col[2] as f32 * cov + rgba[i + 2] as f32 * inv).round() as u8;
            rgba[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect_rgba(rgba: &mut [u8], buf_w: u32, buf_h: u32, x: i32, y: i32, w: i32, h: i32, radius: f32, stroke_w: f32, col: [u8; 3]) {
    if w <= 0 || h <= 0 { return; }
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5).max(0.0);
    let half_w = w as f32 * 0.5 - r;
    let half_h = h as f32 * 0.5 - r;
    let cx = x as f32 + w as f32 * 0.5;
    let cy = y as f32 + h as f32 * 0.5;
    let sw = stroke_w.max(1.0);
    let half_stroke = sw * 0.5;
    let pad = sw.ceil() as i32 + 1;
    let x0 = (x - pad).max(0);
    let y0 = (y - pad).max(0);
    let x1 = (x + w + pad).min(buf_w as i32);
    let y1 = (y + h + pad).min(buf_h as i32);
    for py in y0..y1 {
        let dy = ((py as f32 + 0.5) - cy).abs() - half_h;
        let row = (py as usize) * (buf_w as usize) * 4;
        for px in x0..x1 {
            let dx = ((px as f32 + 0.5) - cx).abs() - half_w;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            let edge_dist = (dist + half_stroke).abs() - half_stroke;
            let cov = (0.5 - edge_dist).clamp(0.0, 1.0);
            if cov <= 0.004 { continue; }
            let i = row + (px as usize) * 4;
            let inv = 1.0 - cov;
            rgba[i] = (col[0] as f32 * cov + rgba[i] as f32 * inv).round() as u8;
            rgba[i + 1] = (col[1] as f32 * cov + rgba[i + 1] as f32 * inv).round() as u8;
            rgba[i + 2] = (col[2] as f32 * cov + rgba[i + 2] as f32 * inv).round() as u8;
            rgba[i + 3] = 255;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_rgb_to_rgba(dst: &mut [u8], buf_w: u32, buf_h: u32, src: &[u8], sw: u16, sh: u16, dx: i32, dy: i32, dw: i32, dh: i32) {
    let sw = sw as usize;
    let sh = sh as usize;
    if sw == 0 || sh == 0 || dw <= 0 || dh <= 0 || src.len() != sw * sh * 3 { return; }
    let bw = buf_w as i32;
    let bh = buf_h as i32;
    if dw as usize == sw && dh as usize == sh {
        for sy in 0..sh {
            let py = dy + sy as i32;
            if py < 0 || py >= bh { continue; }
            for sx in 0..sw {
                let px = dx + sx as i32;
                if px < 0 || px >= bw { continue; }
                let si = (sy * sw + sx) * 3;
                let di = (py as usize * buf_w as usize + px as usize) * 4;
                dst[di] = src[si];
                dst[di + 1] = src[si + 1];
                dst[di + 2] = src[si + 2];
                dst[di + 3] = 255;
            }
        }
        return;
    }
    if dw as usize == sw * 2 && dh as usize == sh * 2 {
        // Exact 2x integer fast-path for 200% 4K HiDPI preview blits.
        let bw_usize = buf_w as usize;
        for sy in 0..sh {
            let py0 = dy + (sy as i32) * 2;
            let py1 = py0 + 1;
            let in_y0 = py0 >= 0 && py0 < bh;
            let in_y1 = py1 >= 0 && py1 < bh;
            if !in_y0 && !in_y1 { continue; }
            let src_row = sy * sw * 3;
            for sx in 0..sw {
                let px0 = dx + (sx as i32) * 2;
                let px1 = px0 + 1;
                if px1 < 0 || px0 >= bw { continue; }
                let si = src_row + sx * 3;
                let r = src[si];
                let g = src[si + 1];
                let b = src[si + 2];
                let p = [r, g, b, 255];
                if in_y0 {
                    let r0 = py0 as usize * bw_usize;
                    if px0 >= 0 && px0 < bw {
                        let di = (r0 + px0 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                    if px1 >= 0 && px1 < bw {
                        let di = (r0 + px1 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                }
                if in_y1 {
                    let r1 = py1 as usize * bw_usize;
                    if px0 >= 0 && px0 < bw {
                        let di = (r1 + px0 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                    if px1 >= 0 && px1 < bw {
                        let di = (r1 + px1 as usize) * 4;
                        dst[di..di + 4].copy_from_slice(&p);
                    }
                }
            }
        }
        return;
    }
    let x_scale = sw as f32 / dw as f32;
    let y_scale = sh as f32 / dh as f32;
    let max_sx = (sw - 1) as f32;
    let max_sy = (sh - 1) as f32;
    let mut x_lut: Vec<(usize, usize, u32)> = Vec::with_capacity(dw as usize);
    for tx in 0..dw {
        let fx = ((tx as f32 + 0.5) * x_scale - 0.5).clamp(0.0, max_sx);
        let x0 = fx.floor() as usize;
        let x1 = (x0 + 1).min(sw - 1);
        let wx = ((fx - x0 as f32) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
        x_lut.push((x0 * 3, x1 * 3, wx));
    }
    for ty in 0..dh {
        let py = dy + ty;
        if py < 0 || py >= bh { continue; }
        let fy = ((ty as f32 + 0.5) * y_scale - 0.5).clamp(0.0, max_sy);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = ((fy - y0 as f32) * 256.0 + 0.5).clamp(0.0, 256.0) as u32;
        let inv_wy = 256 - wy;
        let row0 = y0 * sw * 3;
        let row1 = y1 * sw * 3;
        let row_dst = py as usize * buf_w as usize * 4;
        for (tx, &(ox0, ox1, wx)) in x_lut.iter().enumerate() {
            let px = dx + tx as i32;
            if px < 0 || px >= bw { continue; }
            let inv_wx = 256 - wx;
            let i00 = row0 + ox0;
            let i10 = row0 + ox1;
            let i01 = row1 + ox0;
            let i11 = row1 + ox1;
            let di = row_dst + px as usize * 4;
            for c in 0..3 {
                let top = src[i00 + c] as u32 * inv_wx + src[i10 + c] as u32 * wx;
                let bot = src[i01 + c] as u32 * inv_wx + src[i11 + c] as u32 * wx;
                dst[di + c] = ((top * inv_wy + bot * wy + 32_768) >> 16) as u8;
            }
            dst[di + 3] = 255;
        }
    }
}

struct ClickPlugin {
    painter: std::rc::Rc<std::cell::RefCell<DesktopPainter>>,
}

impl Plugin for ClickPlugin {
    fn build(&mut self, _app: &mut PluginContext<'_>) {}

    fn on_event(&mut self, _world: &mut mirui::ecs::World, event: &mirui::input::event::input::InputEvent) -> bool {
        use mirui::input::event::input::InputEvent;
        match *event {
            InputEvent::PointerDown { x, y, .. } => {
                self.painter.borrow_mut().handle_click(x.to_int(), y.to_int());
                true
            }
            InputEvent::PointerMove { x, y, .. } => {
                self.painter.borrow_mut().handle_pointer_move(x.to_int(), y.to_int());
                false
            }
            InputEvent::PointerUp { .. } => {
                self.painter.borrow_mut().handle_pointer_up();
                false
            }
            InputEvent::Wheel { dy, x, y, .. } => {
                self.painter.borrow_mut().handle_wheel(dy.to_f32(), x.to_int(), y.to_int());
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_bright_pixel(rgba: &[u8], buf_w: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> bool {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * buf_w + x) * 4;
                if rgba[i] > 100 || rgba[i + 1] > 100 || rgba[i + 2] > 100 {
                    return true;
                }
            }
        }
        false
    }

    #[test]
    fn hidpi_2x_renders_and_releases_for_tray() {
        let shared = Arc::new(Mutex::new(UiSharedState::default()));
        let (tx, _rx) = mpsc::channel();
        let mut painter = DesktopPainter::new(Arc::clone(&shared), tx);

        assert!(painter.sync_surface(2240, 1440, 1120, 720, 2.0));
        let (rgba, tw, th) = painter.repaint_if_needed().expect("2x repaint");
        assert_eq!((tw, th), (2240, 1440));
        assert_eq!(rgba.len(), 2240 * 1440 * 4);
        assert!(has_bright_pixel(&rgba, 2240, 40, 36, 400, 120));

        // Click logical coordinate of 2nd nav button (Media & Crop)
        painter.handle_click(60, 198);
        assert_eq!(shared.lock().unwrap().route, AppRoute::Media);

        // Releasing for tray drops the 12.9 MB backing buffer cleanly
        assert!(painter.release_backing_for_tray());
        assert_eq!(painter.rgba.capacity(), 0);
        assert!(painter.repaint_if_needed().is_none());

        // Restoring reallocates and repaints immediately
        assert!(painter.sync_surface(2240, 1440, 1120, 720, 2.0));
        assert!(painter.repaint_if_needed().is_some());
    }

    #[test]
    fn shorten_path_tail_truncates_cleanly() {
        assert_eq!(shorten_path_tail(r"C:\a\b", 26), r"C:\a\b");
        let s = shorten_path_tail(r"C:\Users\Demo\AppData\Roaming\aigo-rs\themes", 26);
        assert!(s.starts_with("..."));
        assert!(s.ends_with("themes"));
    }

    #[test]
    fn all_5_redesigned_tabs_render_cleanly_at_2x() {
        let mut st = UiSharedState::default();
        st.telemetry.cpu_usage_pct = 24.0;
        st.telemetry.cpu_freq_mhz = Some(4650);
        st.telemetry.gpu_temp_c = Some(46.0);
        st.telemetry.gpu_usage_pct = Some(31.0);
        st.telemetry.gpu_power_w = Some(112.0);
        st.telemetry.gpu_freq_mhz = Some(2610);
        st.telemetry.gpu_mem_freq_mhz = Some(14001);
        st.telemetry.gpu_mem_used_mb = Some(4200);
        st.telemetry.gpu_mem_total_mb = Some(16384);
        st.telemetry.mem_usage_pct = 48.0;
        st.telemetry.process_rss_mb = 98.0;
        st.telemetry.process_private_mb = 62.0;
        let shared = Arc::new(Mutex::new(st));
        let (tx, _rx) = mpsc::channel();
        let mut painter = DesktopPainter::new(Arc::clone(&shared), tx);
        painter.sync_surface(2240, 1440, 1120, 720, 2.0);

        for route in AppRoute::ALL {
            shared.lock().unwrap().route = route;
            shared.lock().unwrap().bump();
            let (rgba, tw, th) = painter.repaint_if_needed().expect("route repaint");
            assert_eq!((tw, th), (2240, 1440));
            assert!(has_bright_pixel(&rgba, 2240, 500, 60, 2100, 1200));
        }
    }

    #[test]
    fn partial_blit_updates_preview_pixels_without_full_redraw() {
        let mut st = UiSharedState::default();
        st.route = AppRoute::Media;
        st.config.video_fps = 30;
        st.preview_rgb.fill(10);
        let shared = Arc::new(Mutex::new(st));
        let (tx, _rx) = mpsc::channel();
        let mut painter = DesktopPainter::new(Arc::clone(&shared), tx);
        painter.sync_surface(2240, 1440, 1120, 720, 2.0);
        let _ = painter.repaint_if_needed().expect("initial full draw");

        // Record sidebar/header pixel outside the preview rect.
        let prev_zones_len = painter.zones.len();
        assert!(painter.last_preview_pos.is_some());
        let (px, py) = painter.last_preview_pos.unwrap();
        let prev_draw_at = painter.last_draw;

        // Change ONLY preview_revision and preview_rgb color.
        std::thread::sleep(Duration::from_millis(36));
        {
            let mut g = shared.lock().unwrap();
            g.preview_rgb = vec![200u8; 320 * 320 * 3];
            g.bump_preview();
        }
        let (rgba, tw, th) = painter.repaint_if_needed().expect("partial blit repaint");
        assert_eq!((tw, th), (2240, 1440));
        // Full redraw was skipped so last_draw did not advance and zones stayed intact.
        assert_eq!(painter.last_draw, prev_draw_at);
        assert_eq!(painter.zones.len(), prev_zones_len);
        // Sample center of 2x scaled preview rect.
        let cx = (px + 160) as usize * 2;
        let cy = (py + 160) as usize * 2;
        let i = (cy * 2240 + cx) * 4;
        assert_eq!(&rgba[i..i + 4], &[200, 200, 200, 255]);
    }
}
