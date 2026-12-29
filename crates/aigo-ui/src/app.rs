//! Redesigned modern obsidian & icy-cyan 5-tab desktop control center built on `mirui 0.65`.
//!
//! Features:
//! - Direct RGBA8888 HiDPI physical-pixel rendering (zero duplicate RGB buffer).
//! - Releases the 4K UI framebuffer completely when hidden in the system tray.
//! - Tactile hover highlights, interactive drag sliders, segmented pills, circular color dots,
//!   realistic R360 cold-head bezel, mouse pan/wheel zoom for images/GIFs/videos,
//!   3-tab Theme Studio inspector, grouped telemetry with mini bars, and live memory breakdown.

use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use aigo_media::{FitMode, MediaKind};
use aigo_render::{draw_text_aa_rgba, font_family_label, normalize_font_px, WidgetKind};
use aigo_telemetry::{SampleRate, TempUnit};
use mirui::prelude::*;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::softbuffer::{HostTick, SoftbufferError, SoftbufferHost, SoftbufferSurface};
use mirui::ui::widgets::{Image, ImageSource};
use mirui::{ecs::World, ui::Style};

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
    LibraryPage(usize, usize),
    MediaFilter,
    RenameMedia(String),
    Send(UiCommand),
    EditorTab(EditorSubTab),
    SensorSources,
    SysSubTab(bool),      // true = specs
    SettingsSubTab(bool), // true = diagnostics & memory
    Slider { kind: SliderKind, x: i32, w: i32 },
    MediaPan,
    CanvasDrag { ox: i32, oy: i32 },
    FitCanvas,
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
    AddDecoration(u8),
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
    EditField(usize),
    BindMetric(&'static str),
    ToggleSmoothing,
    Snap,
    Pause,
    Variant,
    Lock,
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
    sys_show_sources: bool,
    sys_show_specs: bool,
    settings_show_diag: bool,
    nudge_step: i32,
    field: Option<(usize, String)>,
    rename_media: Option<(String, String)>,
    media_filter: usize,
    library_pages: [usize; 3],
    requested_thumbnails: Vec<String>,
    clip: Vec<aigo_render::OsdWidget>,
    guides: bool,
    marquee: Option<(i32, i32, i32, i32)>,
    hover: Option<(i32, i32)>,
    drag: Option<ActiveDrag>,
    viewport: Viewport,
    media_preview_rect: Option<(i32, i32, i32, i32)>,
    patch_pos: Option<(i32, i32)>,
    last_preview_pos: Option<(i32, i32)>,
    last_route: AppRoute,
    rgba: Vec<u8>,
    zones: Vec<HitZone>,
    last_revision: u64,
    last_preview_revision: u64,
    last_draw: Instant,
    last_preview_draw: Instant,
}

mod viewport;
use viewport::Viewport;
fn snap_edge(value: i32, extent: i32, canvas: i32) -> i32 {
    [0, (canvas - extent) / 2, canvas - extent]
        .into_iter()
        .find(|target| (value - target).abs() <= (canvas / 100).max(2))
        .unwrap_or(value)
}

mod components;
mod input;
mod metrics;
mod pages;
mod painter;
mod sources;
use painter::*;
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
            sys_show_sources: false,
            sys_show_specs: false,
            settings_show_diag: false,
            nudge_step: 4,
            field: None,
            rename_media: None,
            media_filter: 0,
            library_pages: [0; 3],
            requested_thumbnails: vec![],
            clip: Vec::new(),
            guides: true,
            marquee: None,
            hover: None,
            drag: None,
            viewport: Viewport::default(),
            media_preview_rect: None,
            patch_pos: None,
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
        aigo_render::text_render::release_coverage_cache();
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
        let scale_changed = (self.scale * 100.0).round() as i32 != (scale * 100.0).round() as i32;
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

    fn repaint_if_needed(&mut self) -> Option<(Vec<u8>, u16, u16)> {
        if self.released_for_tray {
            return None;
        }
        let shared = Arc::clone(&self.shared);
        let st = shared.try_lock().ok()?;
        let ui_changed = self.force_redraw || st.revision != self.last_revision;
        let shows_preview = matches!(
            st.route,
            AppRoute::Overview | AppRoute::Media | AppRoute::ThemeEditor
        );
        let target_ms = (1000u64 / st.config.video_fps.clamp(10, 30) as u64)
            .saturating_sub(2)
            .max(16);
        let preview_due = shows_preview
            && st.preview_revision != self.last_preview_revision
            && self.last_preview_draw.elapsed() >= Duration::from_millis(target_ms);
        if !ui_changed && !preview_due {
            return None;
        }

        // Fast partial-blit path: when ONLY preview_revision changed, overwrite only the 320x320
        // preview rectangle directly into self.rgba, skipping all SDF cards and TrueType text.
        if !ui_changed
            && preview_due
            && self.drag.is_none()
            && self.last_route == st.route
            && self.viewport.size == (st.preview_w, st.preview_h)
        {
            if let Some((px, py)) = self.last_preview_pos {
                let rgb = Arc::clone(&st.preview_rgb);
                let size = (st.preview_w, st.preview_h);
                let editor = (st.route == AppRoute::ThemeEditor && st.mirx_active_name.is_none())
                    .then(|| st.editor.clone());
                self.last_preview_revision = st.preview_revision;
                drop(st);
                self.paint_preview(&rgb, size, px, py);
                if let Some(editor) = editor {
                    self.draw_editor_selection_overlay(&editor, px, py);
                }
                self.last_preview_draw = Instant::now();
                let x = self.sx(px);
                let y = self.sx(py);
                let width = self.sx(px + 320) - x;
                let height = self.sx(py + 320) - y;
                if x >= 0
                    && y >= 0
                    && x + width <= self.phys_w as i32
                    && y + height <= self.phys_h as i32
                {
                    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
                    for line in y..y + height {
                        let start = (line as usize * self.phys_w as usize + x as usize) * 4;
                        pixels.extend_from_slice(&self.rgba[start..start + width as usize * 4]);
                    }
                    self.patch_pos = Some((px, py));
                    return Some((pixels, width as u16, height as u16));
                }
                self.patch_pos = None;
                return Some((self.rgba.clone(), self.phys_w, self.phys_h));
            }
        }

        // Share large buffers, history and catalogues. Do not hold the application
        // mutex across CPU rasterization, texture allocation or text layout.
        let snapshot = st.clone();
        drop(st);
        let st = snapshot;

        self.patch_pos = None;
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
        fill_rect_rgba(
            &mut self.rgba,
            bw,
            bh,
            sb_w - div_w,
            0,
            div_w,
            bh as i32,
            BORDER_CARD,
        );

        // Brand Mark + Wordmark
        self.fill_rr(20, 22, 34, 34, 10.0, [14, 34, 52]);
        self.stroke_rr((20, 22, 34, 34), 10.0, ACCENT, 1.5);
        self.fill_rr(31, 33, 12, 12, 6.0, ACCENT);
        self.text("AIGO-RS", 64, 20, 136, 24, 19.5, TEXT_PRI, true, false);
        self.text(
            UiStrings::preferences(st.config.language)[14],
            64,
            43,
            136,
            16,
            11.5,
            TEXT_MUTED,
            false,
            false,
        );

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
            let fg = if active {
                ACCENT
            } else if hov {
                TEXT_PRI
            } else {
                TEXT_SEC
            };
            if active || hov {
                self.fill_rr(14, y, SIDEBAR_W - 28, 42, 11.0, bg);
            }
            if active {
                self.fill_rr(14, y + 9, 4, 24, 2.0, ACCENT);
            }
            // Small geometric dot indicator instead of riskier unicode glyphs
            let dot_c = if active { ACCENT } else { [66, 86, 116] };
            self.fill_rr(28, y + 18, 6, 6, 3.0, dot_c);
            self.text(
                label,
                44,
                y,
                (SIDEBAR_W - 64) as u32,
                42,
                14.5,
                fg,
                active,
                false,
            );
            self.zones.push(HitZone {
                x: 14,
                y,
                w: SIDEBAR_W - 28,
                h: 42,
                action: HitAction::Route(*route),
                hoverable: true,
            });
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
            &format!(
                "RAM {priv_mb:.1}M · CPU {:.1}%",
                st.telemetry.process_cpu_pct
            ),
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
            &format!(
                "RSS {:.0}M · {:.1} ms",
                st.telemetry.process_rss_mb, st.render_ms
            ),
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
        self.stroke_rr((x - 16, y - 16, 352, 352), 30.0, [44, 58, 86], 1.5);
        self.fill_rr(x - 6, y - 6, 332, 332, 18.0, [5, 7, 11]);
        self.stroke_rr((x - 6, y - 6, 332, 332), 18.0, BORDER_CARD, 1.0);
        let size = (st.preview_w, st.preview_h);
        self.viewport.sync(st.route, size);
        self.paint_preview(&st.preview_rgb, size, x, y);
    }
}

/// Launches the native `mirui 0.65` desktop control window (`SoftbufferHost`, 1120x720 logical,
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

    let layers = std::rc::Rc::new(std::cell::Cell::new(None::<Layers>));
    let build_slot = layers.clone();

    SoftbufferHost::new(title, WIN_W, WIN_H).run_with_hooks(
        move |surface: SoftbufferSurface, _waker| {
            on_window_ready();

            let (phys_w_u32, phys_h_u32) = surface.physical_size();
            let (log_w, log_h) = surface.logical_size();
            let scale = surface.scale_factor().to_f32().max(1.0);
            let phys_w = phys_w_u32.clamp(1, u16::MAX as u32) as u16;
            let phys_h = phys_h_u32.clamp(1, u16::MAX as u32) as u16;
            painter_rc
                .borrow_mut()
                .sync_surface(phys_w, phys_h, log_w, log_h, scale);

            let mut app = App::new(surface);
            let root = app
                .spawn_root()
                .bg_color(Color::rgba(BG_BASE[0], BG_BASE[1], BG_BASE[2], 255))
                .id();
            let layers = Layers::new(&mut app.world, root);
            layers.paint(&mut app.world, &mut painter_rc.borrow_mut());
            build_slot.set(Some(layers));

            app.add_plugin(ClickPlugin {
                painter: click_painter,
            });
            app.world.mark_subtree_dirty(root);
            app
        },
        move |app, _tick: HostTick| {
            // Release 4K UI buffers completely while hidden in tray or minimized!
            if !is_window_visible() {
                if tick_painter.borrow_mut().release_backing_for_tray() {
                    layers.get().unwrap().release(&mut app.world);
                }
                return false;
            }
            let (phys_w_u32, phys_h_u32) = app.backend.physical_size();
            let (log_w, log_h) = app.backend.logical_size();
            let scale = app.backend.scale_factor().to_f32().max(1.0);
            let phys_w = phys_w_u32.clamp(1, u16::MAX as u32) as u16;
            let phys_h = phys_h_u32.clamp(1, u16::MAX as u32) as u16;
            let mut painter = tick_painter.borrow_mut();
            painter.sync_surface(phys_w, phys_h, log_w, log_h, scale);
            layers.get().unwrap().paint(&mut app.world, &mut painter);
            true
        },
    )
}

#[derive(Clone, Copy)]
struct Layers {
    full: Entity,
    preview: Entity,
}

impl Layers {
    fn new(world: &mut World, root: Entity) -> Self {
        let mut spawn = || {
            let entity = mirui::ui::widgets::builtin::spawn_image(world, root);
            world.get_mut::<Style>(entity).unwrap().layout = LayoutStyle {
                position: Position::Absolute,
                width: Dimension::Px(Fixed::ZERO),
                height: Dimension::Px(Fixed::ZERO),
                ..Default::default()
            };
            entity
        };
        Self {
            full: spawn(),
            preview: spawn(),
        }
    }

    fn clear(world: &mut World, entity: Entity) {
        world.get_mut::<Image>(entity).unwrap().src = ImageSource::default();
        world.invalidate_visual(entity);
    }

    fn release(self, world: &mut World) {
        Self::clear(world, self.preview);
        Self::clear(world, self.full);
    }

    fn paint(self, world: &mut World, painter: &mut DesktopPainter) {
        let Some((rgba, w, h)) = painter.repaint_if_needed() else {
            return;
        };
        let (entity, x, y) = if let Some((x, y)) = painter.patch_pos {
            (self.preview, painter.sx(x), painter.sx(y))
        } else {
            Self::clear(world, self.preview);
            (self.full, 0, 0)
        };
        // Mirui 0.65 reads Style.layout. A standalone LayoutStyle leaves the
        // image stretched over its parent. Match the painter's snapped pixels.
        let px = |v: i32| Dimension::Px(Fixed::from_int(v) / Fixed::from_f32(painter.scale));
        let layout = LayoutStyle {
            position: Position::Absolute,
            left: px(x),
            top: px(y),
            width: px(w.into()),
            height: px(h.into()),
            ..Default::default()
        };
        let tex =
            Texture::from_vec(rgba, w, h, ColorFormat::RGBA8888).expect("valid desktop texture");
        world.get_mut::<Image>(entity).unwrap().src = ImageSource::from(tex);
        if world.get::<Style>(entity).unwrap().layout != layout {
            world.get_mut::<Style>(entity).unwrap().layout = layout;
            world.invalidate(entity);
        } else {
            world.invalidate_visual(entity);
        }
    }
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
        use mirui::input::event::input::InputEvent;
        match *event {
            InputEvent::Key {
                physical: Some(key),
                pressed: true,
                modifiers,
                ..
            } => self
                .painter
                .borrow_mut()
                .key(key, modifiers.unwrap_or_default()),
            InputEvent::TextCommitted(ref text) => {
                let mut painter = self.painter.borrow_mut();
                let painter = &mut *painter;
                if let Some(value) = painter
                    .field
                    .as_mut()
                    .map(|(_, v)| v)
                    .or_else(|| painter.rename_media.as_mut().map(|(_, v)| v))
                {
                    let remaining = 96usize.saturating_sub(value.chars().count());
                    value.extend(
                        text.text()
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(remaining),
                    );
                    painter.force_redraw = true;
                    return true;
                }
                false
            }
            InputEvent::PointerDown { x, y, .. } => {
                self.painter
                    .borrow_mut()
                    .handle_click(x.to_int(), y.to_int());
                true
            }
            InputEvent::PointerMove { x, y, .. } => {
                self.painter
                    .borrow_mut()
                    .handle_pointer_move(x.to_int(), y.to_int());
                false
            }
            InputEvent::PointerUp { .. } => {
                self.painter.borrow_mut().handle_pointer_up();
                false
            }
            InputEvent::Wheel { dy, x, y, .. } => {
                self.painter
                    .borrow_mut()
                    .handle_wheel(dy.to_f32(), x.to_int(), y.to_int());
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_bright_pixel(
        rgba: &[u8],
        buf_w: usize,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
    ) -> bool {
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

    fn test_shot(name: &str, painter: &mut DesktopPainter) {
        let (rgba, w, h) = painter.repaint_if_needed().unwrap();
        if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &rgba,
                w.into(),
                h.into(),
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    }

    #[test]
    fn library_paging_filter_and_rename_are_bound_to_stable_ids() {
        let mut st = UiSharedState {
            route: AppRoute::Media,
            ..Default::default()
        };
        st.config.language = crate::Language::EnUs;
        for n in 0..11 {
            let id = format!("media_{n}");
            Arc::make_mut(&mut st.media_items).push(aigo_media::MediaItem {
                id: id.clone(),
                name: format!("Aurora night {n}.png"),
                path: format!("fixture{n}.png").into(),
                kind: aigo_media::MediaKind::Image,
                width: 320,
                height: 320,
                thumbnail_path: None,
                crop: Default::default(),
                added_at_ms: n,
                last_used_ms: n,
                favorite: n == 5,
            });
            Arc::make_mut(&mut st.media_thumbnails).insert(id, [24, 120, 170].repeat(48 * 48));
        }
        let shared = Arc::new(Mutex::new(st));
        let (tx, rx) = mpsc::channel();
        let mut p = DesktopPainter::new(shared.clone(), tx);
        p.sync_surface(2240, 1440, 1120, 720, 2.);
        p.repaint_if_needed().unwrap();
        assert!(matches!(rx.try_recv().unwrap(),UiCommand::MediaThumbnails(ids) if ids.len()==5));
        p.last_draw = Instant::now() - Duration::from_secs(3);
        assert!(p.repaint_if_needed().is_none());
        let click = |p: &mut DesktopPainter, pred: fn(&HitAction) -> bool| {
            let z = p.zones.iter().find(|z| pred(&z.action)).unwrap();
            p.handle_click(z.x + z.w / 2, z.y + z.h / 2);
        };
        click(&mut p, |a| matches!(a, HitAction::LibraryPage(0, 1)));
        test_shot("library", &mut p);
        assert!(
            matches!(rx.try_recv().unwrap(),UiCommand::MediaThumbnails(ids) if ids[0]=="media_5")
        );
        click(&mut p, |a| matches!(a, HitAction::MediaFilter));
        p.repaint_if_needed().unwrap();
        assert!(
            matches!(rx.try_recv().unwrap(),UiCommand::MediaThumbnails(ids) if ids==["media_5"])
        );
        click(&mut p, |a| matches!(a, HitAction::RenameMedia(_)));
        p.rename_media.as_mut().unwrap().1 = "星空".into();
        p.key(
            mirui::input::event::input::PhysicalKey::Enter,
            Default::default(),
        );
        assert!(
            matches!(rx.try_recv().unwrap(),UiCommand::RenameMedia(id,name) if id=="media_5" && name=="星空")
        );
        let mut s = shared.lock().unwrap();
        s.route = AppRoute::ThemeEditor;
        s.config.language = crate::Language::ZhCn;
        for n in 0..7 {
            Arc::make_mut(&mut s.saved_themes)
                .push((format!("custom_{n}"), format!("custom_{n}.json").into()));
            Arc::make_mut(&mut s.mirx_themes).push(aigo_render::MirxThemeEntry {
                name: format!("Module {n}"),
                path: format!("{n}.mirx").into(),
                modified: None,
                size_bytes: 20,
            });
        }
        s.bump();
        drop(s);
        p.editor_tab = EditorSubTab::Themes;
        test_shot("catalog", &mut p);
        {
            let mut s = shared.lock().unwrap();
            s.mirx_active_name = Some("Module 0.mirx".into());
            s.config.active_mirx_path = Some("1.mirx".into());
            Arc::make_mut(&mut s.mirx_themes)[1].name = "Module 0".into();
            Arc::make_mut(&mut s.saved_themes)[0].1 = "custom_0.aigo/layout.json".into();
            s.vm_paused = true;
            s.vm_stats = (12, 15, 48);
            s.mirx_error = Some("VM trap in reactive callback after model update".into());
            s.bump();
        }
        test_shot("catalog-paused", &mut p);
        assert!(p
            .zones
            .iter()
            .any(|z| matches!(z.action, HitAction::Send(UiCommand::ReloadMirx))));
        click(&mut p, |a| matches!(a, HitAction::LibraryPage(1, 1)));
        p.repaint_if_needed().unwrap();
        assert!(p.zones.iter().any(|z|matches!(&z.action,HitAction::Send(UiCommand::LoadSavedTheme(path)) if path.ends_with("custom_6.json"))));
        click(&mut p, |a| matches!(a, HitAction::LibraryPage(2, 2)));
        p.repaint_if_needed().unwrap();
        assert!(p.zones.iter().any(|z|matches!(&z.action,HitAction::Send(UiCommand::LoadMirx(path)) if path.ends_with("6.mirx"))));
    }

    #[test]
    fn metric_picker_binds_and_undo_restores_the_original_key() {
        let mut st = UiSharedState {
            route: AppRoute::ThemeEditor,
            ..Default::default()
        };
        st.config.language = crate::Language::ZhTw;
        st.editor.add_metric_widget("cpu_usage", "CPU ", ACCENT);
        let shared = Arc::new(Mutex::new(st));
        let (tx, _rx) = mpsc::channel();
        let mut p = DesktopPainter::new(shared.clone(), tx);
        p.sync_surface(2240, 1440, 1120, 720, 2.);
        p.field = Some((4, "溫度".into()));
        test_shot("metric-search", &mut p);
        let z = p
            .zones
            .iter()
            .find(|z| matches!(z.action, HitAction::BindMetric("ssd_temp")))
            .unwrap();
        p.handle_click(z.x + 5, z.y + 5);
        let mut s = shared.lock().unwrap();
        assert!(
            matches!(&s.editor.selected_widget().unwrap().kind,WidgetKind::Metric{key,..} if key=="ssd_temp")
        );
        assert!(s.editor.undo());
        assert!(
            matches!(&s.editor.selected_widget().unwrap().kind,WidgetKind::Metric{key,..} if key=="cpu_usage")
        );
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
            if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
                image::save_buffer(
                    std::path::Path::new(&dir).join(format!("page-{route:?}.png")),
                    &rgba,
                    tw.into(),
                    th.into(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            assert_eq!((tw, th), (2240, 1440));
            assert!(has_bright_pixel(&rgba, 2240, 500, 60, 2100, 1200));
        }
    }

    #[test]
    fn partial_blit_updates_preview_pixels_without_full_redraw() {
        let mut st = UiSharedState {
            route: AppRoute::Media,
            ..Default::default()
        };
        st.config.video_fps = 30;
        Arc::make_mut(&mut st.preview_rgb).fill(10);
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
            g.preview_rgb = Arc::new(vec![200u8; 320 * 320 * 3]);
            g.bump_preview();
        }
        let (rgba, tw, th) = painter.repaint_if_needed().expect("partial blit repaint");
        assert_eq!((tw, th), (640, 640));
        assert_eq!(rgba.len(), 640 * 640 * 4);
        assert_eq!(painter.patch_pos, Some((px, py)));
        assert_eq!(painter.last_draw, prev_draw_at);
        assert_eq!(painter.zones.len(), prev_zones_len);
        let i = (320 * 640 + 320) * 4;
        assert_eq!(&rgba[i..i + 4], &[200, 200, 200, 255]);
        shared.lock().unwrap().bump();
        let (_, tw, th) = painter.repaint_if_needed().unwrap();
        assert_eq!((tw, th), (2240, 1440));
        assert!(painter.patch_pos.is_none());
    }

    #[test]
    fn every_page_renders_at_each_language_and_dpi() {
        use crate::Language;
        for language in [Language::ZhCn, Language::ZhTw, Language::EnUs] {
            let shared = Arc::new(Mutex::new(UiSharedState::default()));
            shared.lock().unwrap().config.language = language;
            let (tx, _rx) = mpsc::channel();
            let mut painter = DesktopPainter::new(shared.clone(), tx);
            for scale in [1., 1.25, 1.5, 2.] {
                let (width, height) = ((1120. * scale) as u16, (720. * scale) as u16);
                painter.sync_surface(width, height, 1120, 720, scale);
                for route in AppRoute::ALL {
                    {
                        let mut s = shared.lock().unwrap();
                        s.route = route;
                        s.bump();
                    }
                    let (pixels, w, h) = painter.repaint_if_needed().unwrap();
                    if scale == 2.0 {
                        if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
                            image::save_buffer(
                                std::path::Path::new(&dir)
                                    .join(format!("{language:?}-{route:?}.png")),
                                &pixels,
                                w.into(),
                                h.into(),
                                image::ColorType::Rgba8,
                            )
                            .unwrap();
                        }
                    }
                    assert_eq!((w, h), (width, height));
                    assert_eq!(pixels.len(), w as usize * h as usize * 4);
                    assert!(painter.zones.len() >= 5);
                    assert!(
                        painter.zones.iter().all(|z| z.w > 0
                            && z.h > 0
                            && z.x >= 0
                            && z.y >= 0
                            && z.x + z.w <= 1120
                            && z.y + z.h <= 720),
                        "{route:?} {language:?} {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn temperature_buttons_and_widget_input_do_not_overlap() {
        use mirui::input::event::input::PhysicalKey;
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Mutex::new(UiSharedState {
            route: AppRoute::Settings,
            ..Default::default()
        }));
        let mut p = DesktopPainter::new(shared.clone(), tx);
        p.sync_surface(2240, 1440, 1120, 720, 2.);
        let click = |p: &mut DesktopPainter, pred: fn(&HitAction) -> bool| {
            let z = p.zones.iter().find(|z| pred(&z.action)).unwrap();
            p.handle_click(z.x + z.w / 2, z.y + z.h / 2);
        };
        p.repaint_if_needed().unwrap();
        click(&mut p, |a| {
            matches!(a, HitAction::Send(UiCommand::ToggleTemperatureAlert))
        });
        assert!(matches!(
            rx.try_recv().unwrap(),
            UiCommand::ToggleTemperatureAlert
        ));
        for limit in [40, 85, 115] {
            let mut s = shared.lock().unwrap();
            s.config.temperature_alert_c = Some(limit);
            s.temperature_hot = Some(true);
            s.config.temp_unit = if limit == 115 {
                TempUnit::Fahrenheit
            } else {
                TempUnit::Celsius
            };
            s.bump();
            drop(s);
            test_shot(&format!("temperature-{limit}"), &mut p);
            for delta in [-1, 1] {
                let z=p.zones.iter().find(|z|matches!(z.action,HitAction::Send(UiCommand::AdjustTemperatureAlert(d)) if d==delta));
                assert_eq!(
                    z.is_some(),
                    (limit != 40 || delta > 0) && (limit != 115 || delta < 0)
                );
                if let Some(z) = z {
                    p.handle_click(z.x + z.w / 2, z.y + z.h / 2);
                    assert!(
                        matches!(rx.try_recv().unwrap(),UiCommand::AdjustTemperatureAlert(d) if d==delta)
                    );
                }
            }
        }
        let mut s = shared.lock().unwrap();
        s.route = AppRoute::ThemeEditor;
        s.editor.select_id(Some("cpu_arc".into()));
        s.bump();
        drop(s);
        p.repaint_if_needed().unwrap();
        click(&mut p, |a| matches!(a, HitAction::EditField(6)));
        p.field.as_mut().unwrap().1 = "101".into();
        p.key(PhysicalKey::Enter, Default::default());
        assert!(p.field.is_some() && rx.try_recv().is_err());
        p.field.as_mut().unwrap().1 = "85".into();
        p.key(PhysicalKey::Enter, Default::default());
        assert!(matches!(rx.try_recv().unwrap(), UiCommand::ApplyTheme(_)));
        test_shot("widget-alert", &mut p);
        let mut s = shared.lock().unwrap();
        assert_eq!(
            s.editor.selected_widget().unwrap().options.warn_at,
            Some(0.85)
        );
        s.mirx_active_name = Some("dynamic.mirx".into());
        s.bump();
        drop(s);
        p.repaint_if_needed().unwrap();
        assert!(!p.zones.iter().any(|z| matches!(
            z.action,
            HitAction::EditField(5 | 6) | HitAction::CanvasDrag { .. }
        )));
    }

    #[test]
    fn update_controls_at_all_scales() {
        use crate::i18n::Language;
        for language in [Language::ZhCn, Language::ZhTw, Language::EnUs] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let mut state = UiSharedState {
                    route: AppRoute::Settings,
                    ..Default::default()
                };
                state.config.language = language;
                state.update.last_success = "2026-12-28 10:30".into();
                state.update.result = crate::state::UpdateResult::Available("v2.0.0".into());
                let shared = Arc::new(Mutex::new(state));
                let (tx, rx) = mpsc::channel();
                let mut painter = DesktopPainter::new(shared, tx);
                painter.sync_surface(
                    (1120. * scale) as u16,
                    (720. * scale) as u16,
                    1120,
                    720,
                    scale,
                );
                let (rgba, w, h) = painter.repaint_if_needed().unwrap();
                if scale == 2.0 {
                    if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
                        image::save_buffer(
                            std::path::Path::new(&dir).join(format!("settings-{language:?}.png")),
                            &rgba,
                            w.into(),
                            h.into(),
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                    }
                }
                let zone = painter
                    .zones
                    .iter()
                    .find(|z| {
                        matches!(
                            z.action,
                            HitAction::Send(UiCommand::SetAutoCheckUpdates(false))
                        )
                    })
                    .unwrap();
                painter.handle_click(zone.x + 8, zone.y + 8);
                assert!(matches!(
                    rx.try_recv(),
                    Ok(UiCommand::SetAutoCheckUpdates(false))
                ));
            }
        }
    }
}

#[cfg(test)]
mod presentation;
