//! Real `mirui 0.65` headless rendering surface (`App::headless` + `Canvas` + `SwRenderer`).

use aigo_telemetry::{TelemetrySnapshot, TempUnit};
use image::imageops;
use image::{ImageBuffer, Rgb};
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use mirui::prelude::*;
use mirui::ui::widgets::Canvas;

use crate::text_render::{draw_text_aa_styled, normalize_font_px};
use crate::theme::{BackgroundSpec, ThemeManifest, WidgetKind};

const MAX_PREFERRED_JPEG_BYTES: usize = 35_000;

/// Offscreen `mirui 0.65` rendering surface backed by `App::headless` (`FramebufSurface`).
pub struct MiruiHeadlessSurface {
    app: App<
        mirui::surface::framebuf::FramebufSurface<mirui::app::HeadlessFlush>,
        mirui::app::SwRendererFactory,
    >,
    canvas_entity: Entity,
    width: u16,
    height: u16,
}

impl MiruiHeadlessSurface {
    pub fn new(width: u16, height: u16) -> Self {
        let mut app = App::headless(width, height);
        let root = app.spawn_root().bg_color(Color::rgba(0, 0, 0, 0)).id();
        let canvas_entity = mirui::ui::widgets::builtin::spawn_canvas(&mut app.world, root);
        app.world
            .get_mut::<mirui::ui::Style>(canvas_entity)
            .unwrap()
            .layout = LayoutStyle {
            position: Position::Absolute,
            width: Dimension::Px(Fixed::from(width)),
            height: Dimension::Px(Fixed::from(height)),
            ..Default::default()
        };
        app.world.mark_subtree_dirty(root);

        Self {
            app,
            canvas_entity,
            width,
            height,
        }
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.app.resize(width, height);
        if let Some(style) = self
            .app
            .world
            .get_mut::<mirui::ui::Style>(self.canvas_entity)
        {
            style.layout.width = Dimension::Px(Fixed::from_int(width as i32));
            style.layout.height = Dimension::Px(Fixed::from_int(height as i32));
        }
    }

    /// Renders a [`ThemeManifest`] + live [`TelemetrySnapshot`] into an RGB888 buffer.
    /// Vector cards, gauges, bars, and sparklines are rasterized by `mirui 0.65`'s `SwRenderer`
    /// via a retained ECS `Canvas` widget; crisp text overlays are composited cleanly on top.
    pub fn render_theme(
        &mut self,
        theme: &ThemeManifest,
        snap: &TelemetrySnapshot,
        history: &[TelemetrySnapshot],
        unit: TempUnit,
        background_rgb: Option<&[u8]>,
    ) -> Vec<u8> {
        self.render_reusing(theme, snap, history, unit, background_rgb, Vec::new())
    }

    pub(crate) fn render_reusing(
        &mut self,
        theme: &ThemeManifest,
        snap: &TelemetrySnapshot,
        history: &[TelemetrySnapshot],
        unit: TempUnit,
        background_rgb: Option<&[u8]>,
        buffer: Vec<u8>,
    ) -> Vec<u8> {
        self.resize(theme.width, theme.height);
        let w = theme.width as usize;
        let h = theme.height as usize;

        // Step 1: Prepare background RGB888 canvas.
        let mut out_rgb = build_background_rgb(theme, w, h, background_rgb, buffer);

        if !theme.osd_enabled {
            return out_rgb;
        }

        // Step 2: Populate mirui 0.65 Canvas widget ops from ThemeManifest.
        let widgets = theme.visible_widgets_sorted();
        if let Some(canvas) = self.app.world.get_mut::<Canvas>(self.canvas_entity) {
            canvas.clear();
            for widget in &widgets {
                match &widget.kind {
                    WidgetKind::Rect {
                        svg,
                        color,
                        alpha,
                        border_color,
                        border_radius,
                    } => {
                        if let Some(icon) = svg {
                            if let Ok(points) = crate::theme::parse_icon(icon) {
                                let pos = |(x, y): (u8, u8)| {
                                    (
                                        widget.x + (x as i32 * widget.w as i32) / 24,
                                        widget.y + (y as i32 * widget.h as i32) / 24,
                                    )
                                };
                                for pair in points.windows(2) {
                                    let (x1, y1) = pos(pair[0]);
                                    let (x2, y2) = pos(pair[1]);
                                    canvas.line(
                                        x1,
                                        y1,
                                        x2,
                                        y2,
                                        (widget.w.min(widget.h) / 16).max(1) as i32,
                                        Color::rgba(color[0], color[1], color[2], *alpha),
                                    );
                                }
                            }
                            continue;
                        }
                        if widget.options.variant == 1 {
                            // Mask the background only. OSD widgets stay above its antialiased edge.
                            let r = widget.w.min(widget.h) as f32 * 0.5;
                            let cx = widget.x as f32 + widget.w as f32 * 0.5;
                            let cy = widget.y as f32 + widget.h as f32 * 0.5;
                            for (i, pixel) in out_rgb.as_chunks_mut::<3>().0.iter_mut().enumerate()
                            {
                                let dx = (i % w) as f32 + 0.5 - cx;
                                let dy = (i / w) as f32 + 0.5 - cy;
                                let edge = ((dx * dx + dy * dy).sqrt() - r + 0.5).clamp(0., 1.);
                                if edge > 0. {
                                    for (v, tint) in pixel.iter_mut().zip(color) {
                                        *v = (*v as f32 * (1. - edge) + *tint as f32 * edge).round()
                                            as u8;
                                    }
                                }
                            }
                            continue;
                        }
                        canvas.fill_rounded_rect(
                            widget.x,
                            widget.y,
                            widget.w as i32,
                            widget.h as i32,
                            *border_radius as i32,
                            Color::rgba(color[0], color[1], color[2], *alpha),
                        );
                        if let Some(bc) = border_color {
                            canvas.stroke_rect(
                                widget.x,
                                widget.y,
                                widget.w as i32,
                                widget.h as i32,
                                *border_radius as i32,
                                2,
                                Color::rgba(bc[0], bc[1], bc[2], 255),
                            );
                        }
                    }
                    WidgetKind::ProgressBar {
                        key,
                        fill_color,
                        track_color,
                        border_radius,
                    } => {
                        let measured = widget.options.ratio(snap, key);
                        let ratio = if widget.options.smooth {
                            widget.options.plot_ratio(snap, key, history)
                        } else {
                            measured
                        }
                        .unwrap_or_default();
                        canvas.fill_rounded_rect(
                            widget.x,
                            widget.y,
                            widget.w as i32,
                            widget.h as i32,
                            *border_radius as i32,
                            Color::rgba(track_color[0], track_color[1], track_color[2], 255),
                        );
                        let fill_color = widget.options.tint(measured, *fill_color);
                        if widget.options.variant != 0 {
                            let n = if widget.options.variant == 1 { 10 } else { 20 };
                            let stride = widget.w as i32 / n;
                            for i in 0..(ratio * n as f32).round() as i32 {
                                canvas.fill_rounded_rect(
                                    widget.x + i * stride,
                                    widget.y,
                                    (stride - 2).max(1),
                                    widget.h as i32,
                                    2,
                                    Color::rgba(fill_color[0], fill_color[1], fill_color[2], 255),
                                );
                            }
                            continue;
                        }
                        let fill_w = ((widget.w as f32) * ratio).round().max(0.0) as i32;
                        if fill_w > 2 {
                            canvas.fill_rounded_rect(
                                widget.x,
                                widget.y,
                                fill_w,
                                widget.h as i32,
                                *border_radius as i32,
                                Color::rgba(fill_color[0], fill_color[1], fill_color[2], 255),
                            );
                        }
                    }
                    WidgetKind::ArcGauge {
                        key,
                        color,
                        track_color,
                        thickness,
                        ..
                    } => {
                        let cx = widget.x + (widget.w as i32) / 2;
                        let cy = widget.y + (widget.h as i32) / 2;
                        let r = (widget.w.min(widget.h) as i32) / 2 - (*thickness as i32) / 2 - 2;
                        let measured = widget.options.ratio(snap, key);
                        let ratio = if widget.options.smooth {
                            widget.options.plot_ratio(snap, key, history)
                        } else {
                            measured
                        }
                        .unwrap_or_default();
                        let color = widget.options.tint(measured, *color);
                        let (start_deg, sweep_full) = if widget.options.variant == 1 {
                            (-90, 360)
                        } else {
                            (135, 270)
                        };
                        let sweep_val = ((sweep_full as f32) * ratio)
                            .round()
                            .clamp(0.0, sweep_full as f32)
                            as i32;

                        canvas.arc(
                            cx,
                            cy,
                            r.max(8),
                            start_deg,
                            start_deg + sweep_full,
                            *thickness as i32,
                            Color::rgba(track_color[0], track_color[1], track_color[2], 255),
                        );
                        if measured.is_none() {
                            continue;
                        }
                        if widget.options.variant == 2 {
                            let angle = ((start_deg + sweep_val) as f32).to_radians();
                            canvas.line(
                                cx,
                                cy,
                                cx + (angle.cos() * r as f32) as i32,
                                cy + (angle.sin() * r as f32) as i32,
                                3,
                                Color::rgba(color[0], color[1], color[2], 255),
                            );
                            continue;
                        }
                        if sweep_val == 0 {
                            continue;
                        }
                        canvas.arc(
                            cx,
                            cy,
                            r.max(8),
                            start_deg,
                            start_deg + sweep_val,
                            *thickness as i32,
                            Color::rgba(color[0], color[1], color[2], 255),
                        );
                    }
                    WidgetKind::Sparkline {
                        key,
                        color,
                        fill_alpha,
                    } => {
                        canvas.fill_rounded_rect(
                            widget.x,
                            widget.y,
                            widget.w as i32,
                            widget.h as i32,
                            6,
                            Color::rgba(14, 24, 38, (*fill_alpha).max(60)),
                        );
                        if history.len() >= 2 {
                            let n = history.len();
                            let pad = 3.0f32;
                            let plot_w = (widget.w as f32 - pad * 2.0).max(1.0);
                            let plot_h = (widget.h as f32 - pad * 2.0).max(1.0);
                            for i in 0..n - 1 {
                                let Some(r1) =
                                    widget.options.plot_ratio(&history[i], key, &history[..i])
                                else {
                                    continue;
                                };
                                let Some(r2) =
                                    widget
                                        .options
                                        .plot_ratio(&history[i + 1], key, &history[..=i])
                                else {
                                    continue;
                                };
                                let x1 =
                                    widget.x as f32 + pad + (i as f32 / (n - 1) as f32) * plot_w;
                                let x2 = widget.x as f32
                                    + pad
                                    + ((i + 1) as f32 / (n - 1) as f32) * plot_w;
                                let y1 = widget.y as f32 + pad + (1.0 - r1) * plot_h;
                                let y2 = widget.y as f32 + pad + (1.0 - r2) * plot_h;
                                let color = widget.options.tint(
                                    widget.options.ratio(&history[i + 1], key),
                                    if widget.options.variant == 1 {
                                        [
                                            (r2 * 255.) as u8,
                                            (210. - 110. * r2) as u8,
                                            (255. - 170. * r2) as u8,
                                        ]
                                    } else {
                                        *color
                                    },
                                );
                                if widget.options.variant == 2 {
                                    let secondary = if key == "cpu_usage" {
                                        "gpu_usage"
                                    } else {
                                        "cpu_usage"
                                    };
                                    let secondary_options = crate::theme::WidgetOptions {
                                        smooth: widget.options.smooth,
                                        ..Default::default()
                                    };
                                    if let (Some(a), Some(b)) = (
                                        secondary_options.plot_ratio(
                                            &history[i],
                                            secondary,
                                            &history[..i],
                                        ),
                                        secondary_options.plot_ratio(
                                            &history[i + 1],
                                            secondary,
                                            &history[..=i],
                                        ),
                                    ) {
                                        canvas.line(
                                            x1.round() as i32,
                                            (widget.y as f32 + pad + (1. - a) * plot_h).round()
                                                as i32,
                                            x2.round() as i32,
                                            (widget.y as f32 + pad + (1. - b) * plot_h).round()
                                                as i32,
                                            2,
                                            Color::rgba(164, 125, 255, 255),
                                        );
                                    }
                                }
                                canvas.line(
                                    x1.round() as i32,
                                    y1.round() as i32,
                                    x2.round() as i32,
                                    y2.round() as i32,
                                    2,
                                    Color::rgba(color[0], color[1], color[2], 255),
                                );
                            }
                        }
                    }
                    WidgetKind::Clock { color, .. } if widget.options.variant != 0 => {
                        let middle = (
                            widget.x + widget.w as i32 / 2,
                            widget.y + widget.h as i32 / 2,
                        );
                        let r = (widget.w.min(widget.h) as i32 / 2 - 2).max(1);
                        let mut parts = snap
                            .clock_hms
                            .split(':')
                            .map(|s| s.parse::<f32>().unwrap_or(0.));
                        let hour = parts.next().unwrap_or_default();
                        let minute = parts.next().unwrap_or_default();
                        let second = parts.next().unwrap_or_default();
                        canvas.arc(
                            middle.0,
                            middle.1,
                            r,
                            0,
                            360,
                            2,
                            Color::rgba(color[0], color[1], color[2], 200),
                        );
                        for (value, size, stroke) in [
                            ((hour + minute / 60.) / 12., 0.55, 3),
                            (minute / 60., 0.8, 2),
                            (second / 60., 0.94, 1),
                        ] {
                            let angle = value * std::f32::consts::TAU;
                            let len = size * r as f32;
                            canvas.line(
                                middle.0,
                                middle.1,
                                middle.0 + (len * angle.sin()).round() as i32,
                                middle.1 - (len * angle.cos()).round() as i32,
                                stroke,
                                Color::rgba(color[0], color[1], color[2], 255),
                            );
                        }
                    }
                    WidgetKind::Label { .. }
                    | WidgetKind::Metric { .. }
                    | WidgetKind::Clock { .. } => {}
                }
            }
        }
        self.app.world.mark_subtree_dirty(self.canvas_entity);
        let _ = self.app.tick();

        // Step 3: Alpha-composite mirui RGBA8888 framebuffer over background RGB888.
        let rgba = self.app.backend.pixels();
        composite(&mut out_rgb, rgba);

        // Step 4: Smooth anti-aliased TrueType text overlays for labels, metrics, clocks, and gauges.
        let bw = theme.width as u32;
        let bh = theme.height as u32;
        for widget in &widgets {
            match &widget.kind {
                WidgetKind::Label {
                    text,
                    font_size,
                    color,
                } => {
                    draw_text_aa_styled(
                        &mut out_rgb,
                        bw,
                        bh,
                        text,
                        widget.x,
                        widget.y,
                        widget.w,
                        widget.h,
                        normalize_font_px(*font_size),
                        *color,
                        &widget.font_family,
                        widget.bold,
                        false,
                    );
                }
                WidgetKind::Metric {
                    key,
                    prefix,
                    suffix,
                    font_size,
                    color,
                } => {
                    let text = format!("{prefix}{}{suffix}", snap.metric_by_key(key, unit));
                    let px = normalize_font_px(*font_size);
                    let centered = widget.id.starts_with("ring_") || key == "date";
                    draw_text_aa_styled(
                        &mut out_rgb,
                        bw,
                        bh,
                        &text,
                        widget.x,
                        widget.y,
                        widget.w,
                        widget.h,
                        px,
                        widget.options.tint(widget.options.ratio(snap, key), *color),
                        &widget.font_family,
                        widget.bold,
                        centered,
                    );
                }
                WidgetKind::Clock {
                    show_seconds,
                    font_size,
                    color,
                } => {
                    if widget.options.variant != 0 {
                        continue;
                    }
                    let text = if *show_seconds {
                        &snap.clock_hms
                    } else {
                        &snap.clock_hm
                    };
                    draw_text_aa_styled(
                        &mut out_rgb,
                        bw,
                        bh,
                        text,
                        widget.x,
                        widget.y,
                        widget.w,
                        widget.h,
                        normalize_font_px(*font_size),
                        *color,
                        &widget.font_family,
                        widget.bold,
                        true,
                    );
                }
                WidgetKind::ArcGauge {
                    key, label, color, ..
                } => {
                    let val = snap.metric_by_key(key, unit);
                    let measured = widget.options.ratio(snap, key);
                    let (value_px, label_px, val_y_off, lbl_y_off) = if widget.w >= 200 {
                        (56.0, 18.0, -34, 24)
                    } else {
                        (30.0, 13.0, -20, 14)
                    };
                    let mid_y = widget.y + (widget.h as i32) / 2;
                    draw_text_aa_styled(
                        &mut out_rgb,
                        bw,
                        bh,
                        &val,
                        widget.x,
                        mid_y + val_y_off,
                        widget.w,
                        value_px as u32 + 6,
                        value_px,
                        widget.options.tint(measured, [246, 250, 255]),
                        &widget.font_family,
                        widget.bold,
                        true,
                    );
                    draw_text_aa_styled(
                        &mut out_rgb,
                        bw,
                        bh,
                        label,
                        widget.x,
                        mid_y + lbl_y_off,
                        widget.w,
                        label_px as u32 + 6,
                        label_px,
                        widget.options.tint(measured, *color),
                        &widget.font_family,
                        false,
                        true,
                    );
                }
                WidgetKind::ProgressBar { .. }
                | WidgetKind::Sparkline { .. }
                | WidgetKind::Rect { .. } => {}
            }
        }

        out_rgb
    }
}

/// Rotates an RGB888 frame clockwise by `0|90|180|270` degrees and encodes a baseline
/// `SOF0` JPEG with adaptive quality (`initial_quality` -> `75` -> `65`) to stay ≤ 35 KB.
pub fn encode_frame_jpeg(
    rgb: &[u8],
    width: u16,
    height: u16,
    rotation: u16,
    initial_quality: u8,
) -> Result<(Vec<u8>, u8), String> {
    encode_reusing(rgb, width, height, rotation, initial_quality, Vec::new())
}

pub(crate) fn encode_reusing(
    rgb: &[u8],
    width: u16,
    height: u16,
    rotation: u16,
    initial_quality: u8,
    mut out: Vec<u8>,
) -> Result<(Vec<u8>, u8), String> {
    let (enc_rgb, ew, eh) = if rotation == 0 {
        (std::borrow::Cow::Borrowed(rgb), width, height)
    } else {
        let img = ImageBuffer::<Rgb<u8>, _>::from_raw(width as u32, height as u32, rgb)
            .ok_or_else(|| "RGB buffer length mismatch".to_string())?;
        let rotated = match rotation {
            90 => imageops::rotate90(&img),
            180 => imageops::rotate180(&img),
            270 => imageops::rotate270(&img),
            other => return Err(format!("unsupported rotation {other}")),
        };
        let (rw, rh) = (rotated.width() as u16, rotated.height() as u16);
        (std::borrow::Cow::Owned(rotated.into_raw()), rw, rh)
    };

    let mut q = initial_quality.clamp(45, 95);
    out.clear();
    out.reserve(24_000);
    loop {
        out.clear();
        let mut enc = Encoder::new(&mut out, q);
        enc.set_sampling_factor(SamplingFactor::R_4_2_0);
        enc.encode(&enc_rgb, ew, eh, ColorType::Rgb)
            .map_err(|e| format!("JPEG encode failed: {e}"))?;

        if out.len() <= MAX_PREFERRED_JPEG_BYTES || q <= 65 {
            return Ok((out, q));
        }
        q = q.saturating_sub(10).max(65);
    }
}

fn build_background_rgb(
    theme: &ThemeManifest,
    w: usize,
    h: usize,
    override_rgb: Option<&[u8]>,
    mut rgb: Vec<u8>,
) -> Vec<u8> {
    if let Some(bg) = override_rgb {
        if bg.len() == w * h * 3 {
            rgb.clear();
            rgb.extend_from_slice(bg);
            return rgb;
        }
    }
    rgb.resize(w * h * 3, 0);
    match theme.background {
        BackgroundSpec::Solid { rgb: c } => {
            for px in rgb.as_chunks_mut::<3>().0 {
                px.copy_from_slice(&c);
            }
        }
        BackgroundSpec::Gradient { top, bottom } => {
            let denom = (h.saturating_sub(1)).max(1) as f32;
            for y in 0..h {
                let t = y as f32 / denom;
                let r = (top[0] as f32 + (bottom[0] as f32 - top[0] as f32) * t).round() as u8;
                let g = (top[1] as f32 + (bottom[1] as f32 - top[1] as f32) * t).round() as u8;
                let b = (top[2] as f32 + (bottom[2] as f32 - top[2] as f32) * t).round() as u8;
                let row_start = y * w * 3;
                for x in 0..w {
                    let i = row_start + x * 3;
                    rgb[i] = r;
                    rgb[i + 1] = g;
                    rgb[i + 2] = b;
                }
            }
        }
        _ => {
            for px in rgb.as_chunks_mut::<3>().0 {
                px.copy_from_slice(&[10, 14, 22]);
            }
        }
    }
    rgb
}

/// Most pixels in a UI layer are fully transparent or opaque. Preserve the
/// original integer blend (including truncation) for antialiased edges.
pub(crate) fn composite(rgb: &mut [u8], rgba: &[u8]) {
    for (dst, &[r, g, b, alpha]) in rgb
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(rgba.as_chunks::<4>().0)
    {
        match alpha {
            0 => (),
            255 => *dst = [r, g, b],
            _ => {
                let a = u16::from(alpha);
                for (d, src) in dst.iter_mut().zip([r, g, b]) {
                    *d = ((u16::from(src) * a + u16::from(*d) * (255 - a)) / 255) as u8;
                }
            }
        }
    }
}

#[test]
fn compositing_matches_reference_for_every_alpha() {
    for a in 0..=255u8 {
        let mut rgb = [255, 77, 0];
        composite(&mut rgb, &[255, 127, 255, a]);
        assert_eq!(
            rgb,
            [
                255,
                ((127 * u32::from(a) + 77 * (255 - u32::from(a))) / 255) as u8,
                a
            ]
        );
    }
}
