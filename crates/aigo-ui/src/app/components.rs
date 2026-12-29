use super::*;
impl DesktopPainter {
    // ─── Shared Modern Controls ───────────────────────────────────────────────
    pub(super) fn draw_slider(&mut self, x: i32, y: i32, w: i32, ratio: f32, kind: SliderKind) {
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

    pub(super) fn draw_seg_row(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        items: &[(&str, bool, HitAction)],
    ) {
        if items.is_empty() {
            return;
        }
        self.fill_rr(x, y, w, h, 9.0, [14, 19, 30]);
        let n = items.len() as i32;
        let iw = (w - 6) / n;
        for (i, (label, active, act)) in items.iter().enumerate() {
            let ix = x + 3 + i as i32 * iw;
            let cur_w = if i == items.len() - 1 {
                (x + w - 3) - ix
            } else {
                iw
            };
            let hov = self.is_hovered(ix, y + 3, cur_w, h - 6);
            if *active {
                self.fill_rr(ix, y + 3, cur_w, h - 6, 7.0, [28, 62, 92]);
                self.stroke_rr((ix, y + 3, cur_w, h - 6), 7.0, [0, 152, 196], 1.0);
            } else if hov {
                self.fill_rr(ix, y + 3, cur_w, h - 6, 7.0, [24, 32, 48]);
            }
            let fsz = if h <= 28 { 11.8 } else { 12.8 };
            self.text(
                label,
                ix + 2,
                y,
                (cur_w - 4).max(1) as u32,
                h as u32,
                fsz,
                if *active { ACCENT } else { TEXT_SEC },
                *active,
                true,
            );
            self.zones.push(HitZone {
                x: ix,
                y,
                w: cur_w,
                h,
                action: act.clone(),
                hoverable: true,
            });
        }
    }

    pub(super) fn btn(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        label: &str,
        col: [u8; 3],
        action: HitAction,
    ) {
        let hov = self.is_hovered(x, y, w, h);
        let bg = if hov { lighten(col, 16) } else { col };
        self.fill_rr(x, y, w, h, 9.0, bg);
        let fsz = if h <= 26 {
            11.5
        } else if h <= 32 {
            12.5
        } else {
            13.5
        };
        self.text(
            label,
            x + 4,
            y,
            (w - 8).max(1) as u32,
            h as u32,
            fsz,
            TEXT_PRI,
            true,
            true,
        );
        self.zones.push(HitZone {
            x,
            y,
            w,
            h,
            action,
            hoverable: true,
        });
    }

    pub(super) fn card(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32) {
        self.fill_rr(x, y, w, h, radius, BG_CARD);
        self.stroke_rr((x, y, w, h), radius, BORDER_CARD, 1.0);
    }

    pub(super) fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, col: [u8; 3]) {
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = (self.sx(x + w) - px0).max(1);
        let ph = (self.sx(y + h) - py0).max(1);
        fill_rect_rgba(
            &mut self.rgba,
            self.phys_w as u32,
            self.phys_h as u32,
            px0,
            py0,
            pw,
            ph,
            col,
        );
    }

    pub(super) fn fill_rr(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32, col: [u8; 3]) {
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = (self.sx(x + w) - px0).max(1);
        let ph = (self.sx(y + h) - py0).max(1);
        let r = self.sr(radius);
        let bw = self.phys_w as u32;
        let bh = self.phys_h as u32;
        fill_rounded_rect_rgba(&mut self.rgba, bw, bh, px0, py0, pw, ph, r, col);
    }

    pub(super) fn stroke_rr(
        &mut self,
        (x, y, w, h): (i32, i32, i32, i32),
        radius: f32,
        col: [u8; 3],
        width_l: f32,
    ) {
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

    pub(super) fn blit_rgb(
        &mut self,
        src: &[u8],
        (sw, sh): (u16, u16),
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
    ) {
        let px0 = self.sx(dx);
        let py0 = self.sx(dy);
        let pw = self.sw(dw);
        let ph = self.sw(dh);
        blit_rgb_to_rgba(
            &mut self.rgba,
            self.phys_w as u32,
            self.phys_h as u32,
            src,
            sw,
            sh,
            px0,
            py0,
            pw,
            ph,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn text(
        &mut self,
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
        let px0 = self.sx(x);
        let py0 = self.sx(y);
        let pw = self.sw(w as i32) as u32;
        let ph = self.sw(h as i32) as u32;
        let scaled_px = px_size * self.scale;
        let bw = self.phys_w as u32;
        let bh = self.phys_h as u32;
        draw_text_aa_rgba(
            &mut self.rgba,
            bw,
            bh,
            msg,
            px0,
            py0,
            pw,
            ph,
            scaled_px,
            color,
            bold,
            centered,
        );
    }
}
