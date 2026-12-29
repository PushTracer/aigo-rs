//! All coordinates here are logical. The painter converts to physical pixels just once.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Viewport {
    pub(super) size: (u16, u16),
    level: i32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}
impl Viewport {
    pub(super) fn sync(&mut self, route: AppRoute, size: (u16, u16)) {
        if route == AppRoute::ThemeEditor && self.size == size && self.w > 0 {
            return;
        }
        self.size = size;
        self.fit();
    }
    pub(super) fn fit(&mut self) {
        self.level = 0;
        self.resize();
    }
    pub(super) fn magnification(self) -> i32 {
        1 << self.level
    }
    fn resize(&mut self) {
        let (w, h) = (i32::from(self.size.0), i32::from(self.size.1));
        let side = 320 << self.level;
        let max = w.max(h).max(1);
        self.w = ((w * side + max / 2) / max).max(1);
        self.h = ((h * side + max / 2) / max).max(1);
        self.x = (320 - self.w) / 2;
        self.y = (320 - self.h) / 2;
    }
    pub(super) fn bounds(self, px: i32, py: i32) -> (i32, i32, i32, i32) {
        (
            px + self.x.max(0),
            py + self.y.max(0),
            self.w.min(320),
            self.h.min(320),
        )
    }
    pub(super) fn zoom(&mut self, delta: f32, x: i32, y: i32) -> bool {
        let (l, t, w, h) = self.bounds(0, 0);
        if delta == 0. || !(l..l + w).contains(&x) || !(t..t + h).contains(&y) {
            return false;
        }
        let prev = *self;
        self.level = (self.level + if delta > 0. { 1 } else { -1 }).clamp(0, 3);
        if prev.level == self.level {
            return false;
        }
        self.resize();
        if self.w > 320 {
            self.x = (x - (x - prev.x) * self.w / prev.w).clamp(320 - self.w, 0);
        }
        if self.h > 320 {
            self.y = (y - (y - prev.y) * self.h / prev.h).clamp(320 - self.h, 0);
        }
        true
    }
    pub(super) fn point(self, x: i32, y: i32) -> (i32, i32) {
        (
            (x.clamp(0, 320) - self.x).clamp(0, self.w) * i32::from(self.size.0) / self.w.max(1),
            (y.clamp(0, 320) - self.y).clamp(0, self.h) * i32::from(self.size.1) / self.h.max(1),
        )
    }
    fn project(self, x: i32, y: i32) -> (i32, i32) {
        (
            self.x + x * self.w / i32::from(self.size.0.max(1)),
            self.y + y * self.h / i32::from(self.size.1.max(1)),
        )
    }
}
impl DesktopPainter {
    pub(super) fn paint_preview(&mut self, rgb: &[u8], size: (u16, u16), px: i32, py: i32) {
        let v = self.viewport;
        if v.w < 320 || v.h < 320 || rgb.len() != usize::from(size.0) * usize::from(size.1) * 3 {
            self.fill_rect(px, py, 320, 320, [5, 7, 11]);
        }
        let (dx, dy) = (self.sx(px + v.x), self.sx(py + v.y));
        let (w, h) = (self.sx(px + v.x + v.w) - dx, self.sx(py + v.y + v.h) - dy);
        let clip = (
            self.sx(px),
            self.sx(py),
            self.sx(px + 320),
            self.sx(py + 320),
        );
        painter::blit_rgb_to_rgba(
            &mut self.rgba,
            self.phys_w.into(),
            self.phys_h.into(),
            rgb,
            size.0,
            size.1,
            dx,
            dy,
            w,
            h,
            Some(clip),
        );
    }
    pub(super) fn draw_editor_selection_overlay(
        &mut self,
        editor: &aigo_render::OsdEditorState,
        px: i32,
        py: i32,
    ) {
        let v = self.viewport;
        let theme = editor.theme();
        if v.size != (theme.width, theme.height) {
            return;
        }
        let (left, top, width, height) = v.bounds(px, py);
        let marquee = self.marquee;
        let mut rect = |x: i32, y: i32, w: i32, h: i32, c| {
            let l = x.max(left);
            let t = y.max(top);
            let r = (x + w).min(left + width);
            let b = (y + h).min(top + height);
            if r > l && b > t {
                self.fill_rect(l, t, r - l, b - t, c);
            }
        };
        let ids = editor.selected_ids();
        for sel in theme.widgets.iter().filter(|w| ids.contains(&w.id)) {
            let (x, y) = v.project(sel.x, sel.y);
            let (r, b) = v.project(sel.x + sel.w as i32, sel.y + sel.h as i32);
            let (x, y, w, h) = (x + px, y + py, (r - x).max(2), (b - y).max(2));
            let col = if sel.visible { ACCENT } else { TEXT_MUTED };
            for a in [x, x + w - 2] {
                rect(a, y, 2, h, col);
            }
            for a in [y, y + h - 2] {
                rect(x, a, w, 2, col);
            }
            for a in [x, x + w] {
                for b in [y, y + h] {
                    rect(a - 3, b - 3, 6, 6, col);
                }
            }
        }
        if let Some((x, y, ex, ey)) = marquee {
            let (x, y, ex, ey) = (
                x,
                y,
                ex.clamp(left, left + width - 1),
                ey.clamp(top, top + height - 1),
            );
            for a in [x, ex] {
                rect(a, y.min(ey), 1, (ey - y).abs() + 1, ACCENT);
            }
            for a in [y, ey] {
                rect(x.min(ex), a, (ex - x).abs() + 1, 1, ACCENT);
            }
        } else if self.guides && matches!(self.drag, Some(ActiveDrag::Widget { .. })) {
            let (x, y) = v.project(i32::from(theme.width) / 2, i32::from(theme.height) / 2);
            self.fill_guide(px + x, py + y, left, top, width, height);
        }
    }
    fn fill_guide(&mut self, x: i32, y: i32, l: i32, t: i32, w: i32, h: i32) {
        if (l..l + w).contains(&x) {
            self.fill_rect(x, t, 1, h, ACCENT);
        }
        if (t..t + h).contains(&y) {
            self.fill_rect(l, y, w, 1, ACCENT);
        }
    }
}

#[test]
fn all_canvas_sizes_keep_coordinates_and_clip_partial_blits() {
    for (w, h) in [(320u16, 320u16), (480, 480), (1480, 720), (1920, 462)] {
        let mut theme = aigo_render::preset_clean_clock();
        theme.width = w;
        theme.height = h;
        theme.widgets.truncate(1);
        let widget = &mut theme.widgets[0];
        widget.x = i32::from(w) / 2 - 50;
        widget.y = i32::from(h) / 2 - 50;
        widget.w = 100;
        widget.h = 100;
        let mut st = UiSharedState {
            route: AppRoute::ThemeEditor,
            preview_w: w,
            preview_h: h,
            preview_rgb: Arc::new([19, 62, 90].repeat(usize::from(w) * usize::from(h))),
            ..Default::default()
        };
        st.editor.set_theme(theme);
        let shared = Arc::new(Mutex::new(st));
        let (tx, _rx) = mpsc::channel();
        let mut p = DesktopPainter::new(shared.clone(), tx);
        for scale in [1., 1.25, 1.5, 2.] {
            let (pw, ph) = ((1120. * scale) as u16, (720. * scale) as u16);
            p.sync_surface(pw, ph, 1120, 720, scale);
            p.repaint_if_needed().unwrap();
            let (x, y) = p.last_preview_pos.unwrap();
            let zone = p
                .zones
                .iter()
                .find(|z| matches!(z.action, HitAction::CanvasDrag { .. }))
                .unwrap();
            assert_eq!((zone.x, zone.y, zone.w, zone.h), p.viewport.bounds(x, y));
            if w > h {
                assert!(zone.y > y && zone.h < 320);
                p.handle_wheel(1., x + 10, y + 10);
                assert_eq!(p.viewport.level, 0);
            }
            p.handle_click(x + 160, y + 160);
            assert!(p.drag.is_some());
            p.handle_pointer_up();
            for _ in 0..3 {
                p.handle_wheel(1., x + 160, y + 160);
            }
            let (cx, cy) = p.viewport.point(160, 160);
            assert!((cx - i32::from(w) / 2).abs() <= 1 && (cy - i32::from(h) / 2).abs() <= 1);
            p.repaint_if_needed().unwrap();
            let old = p.rgba.clone();
            {
                let mut st = shared.lock().unwrap();
                let rgb = Arc::make_mut(&mut st.preview_rgb);
                for (i, pixel) in rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                    let x = i % usize::from(w);
                    let y = i / usize::from(w);
                    *pixel = [
                        (x * 200 / usize::from(w)) as u8,
                        (y * 200 / usize::from(h)) as u8,
                        90,
                    ];
                }
                st.bump_preview();
            }
            p.last_preview_draw = Instant::now() - Duration::from_secs(1);
            let (_, a, b) = p.repaint_if_needed().unwrap();
            assert_eq!((a, b), ((320. * scale) as u16, (320. * scale) as u16));
            let partial = p.rgba.clone();
            let ix = (p.sx(y + 151) as usize * pw as usize + p.sx(x + 89) as usize) * 4;
            let (sx, sy) = p.viewport.point(89, 151);
            assert!((i32::from(partial[ix]) - sx * 200 / i32::from(w)).abs() <= 2);
            assert!((i32::from(partial[ix + 1]) - sy * 200 / i32::from(h)).abs() <= 2);
            for (row, (before, after)) in old
                .chunks_exact(pw as usize * 4)
                .zip(partial.chunks_exact(pw as usize * 4))
                .enumerate()
            {
                if (p.sx(y)..p.sx(y + 320)).contains(&(row as i32)) {
                    let l = p.sx(x) as usize * 4;
                    let r = p.sx(x + 320) as usize * 4;
                    assert!(before[..l] == after[..l] && before[r..] == after[r..]);
                } else {
                    assert!(before == after);
                }
            }
            assert!(p.release_backing_for_tray());
            assert_eq!(p.rgba.capacity(), 0);
            p.sync_surface(pw, ph, 1120, 720, scale);
            p.repaint_if_needed().unwrap();
            assert!(p.rgba == partial);
            if scale == 2. {
                let z = p
                    .zones
                    .iter()
                    .find(|z| matches!(z.action, HitAction::FitCanvas))
                    .unwrap();
                p.handle_click(z.x + 2, z.y + 2);
            } else {
                for _ in 0..3 {
                    p.handle_wheel(-1., x + 160, y + 160);
                }
            }
            assert_eq!(p.viewport.level, 0);
            if w == 1920 && scale == 2. {
                p.repaint_if_needed().unwrap();
                if let Some(dir) = std::env::var_os("AIGO_TEST_SHOTS") {
                    image::save_buffer(
                        std::path::Path::new(&dir).join("wide.png"),
                        &p.rgba,
                        pw.into(),
                        ph.into(),
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
    }
}
