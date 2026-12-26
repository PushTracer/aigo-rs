//! Real `mirui 0.64` headless rendering surface (`App::headless` + `Canvas` + `SwRenderer`).

use aigo_telemetry::{TelemetrySnapshot, TempUnit};
use image::imageops;
use image::RgbImage;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use mirui::prelude::*;
use mirui::ui::widgets::Canvas;

use crate::text_render::{draw_text_aa_styled, normalize_font_px};
use crate::theme::{BackgroundSpec, ThemeManifest, WidgetKind};

const MAX_PREFERRED_JPEG_BYTES: usize = 35_000;

/// Offscreen `mirui 0.64` rendering surface backed by `App::headless` (`FramebufSurface`).
pub struct MiruiHeadlessSurface {
    app: App<mirui::surface::framebuf::FramebufSurface<mirui::app::HeadlessFlush>, mirui::app::SwRendererFactory>,
    canvas_entity: Entity,
    width: u16,
    height: u16,
}

impl MiruiHeadlessSurface {
    pub fn new(width: u16, height: u16) -> Self {
        let mut app = App::headless(width, height);
        let root = app.spawn_root().bg_color(Color::rgba(0, 0, 0, 0)).id();
        let canvas_entity = mirui::ui::widgets::builtin::spawn_canvas(&mut app.world, root);
        app.world.insert(
            canvas_entity,
            LayoutStyle {
                position: Position::Absolute,
                width: Dimension::Px(Fixed::from_int(width as i32)),
                height: Dimension::Px(Fixed::from_int(height as i32)),
                ..LayoutStyle::default()
            },
        );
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
        if let Some(style) = self.app.world.get_mut::<LayoutStyle>(self.canvas_entity) {
            style.width = Dimension::Px(Fixed::from_int(width as i32));
            style.height = Dimension::Px(Fixed::from_int(height as i32));
        }
    }

    /// Renders a [`ThemeManifest`] + live [`TelemetrySnapshot`] into an RGB888 buffer.
    /// Vector cards, gauges, bars, and sparklines are rasterized by `mirui 0.64`'s `SwRenderer`
    /// via a retained ECS `Canvas` widget; crisp text overlays are composited cleanly on top.
    pub fn render_theme(
        &mut self,
        theme: &ThemeManifest,
        snap: &TelemetrySnapshot,
        history: &[TelemetrySnapshot],
        unit: TempUnit,
        background_rgb: Option<&[u8]>,
    ) -> Vec<u8> {
        self.resize(theme.width, theme.height);
        let w = theme.width as usize;
        let h = theme.height as usize;

        // Step 1: Prepare background RGB888 canvas.
        let mut out_rgb = build_background_rgb(theme, w, h, background_rgb);

        if !theme.osd_enabled {
            return out_rgb;
        }

        // Step 2: Populate mirui 0.64 Canvas widget ops from ThemeManifest.
        let widgets = theme.visible_widgets_sorted();
        if let Some(canvas) = self.app.world.get_mut::<Canvas>(self.canvas_entity) {
            canvas.clear();
            for widget in &widgets {
                match &widget.kind {
                    WidgetKind::Rect {
                        color,
                        alpha,
                        border_color,
                        border_radius,
                    } => {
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
                        let ratio = snap.metric_ratio_by_key(key);
                        canvas.fill_rounded_rect(
                            widget.x,
                            widget.y,
                            widget.w as i32,
                            widget.h as i32,
                            *border_radius as i32,
                            Color::rgba(track_color[0], track_color[1], track_color[2], 255),
                        );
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
                        let ratio = snap.metric_ratio_by_key(key);
                        let start_deg = 135;
                        let sweep_full = 270;
                        let sweep_val = ((sweep_full as f32) * ratio).round().clamp(1.0, 270.0) as i32;

                        canvas.arc(
                            cx,
                            cy,
                            r.max(8),
                            start_deg,
                            start_deg + sweep_full,
                            *thickness as i32,
                            Color::rgba(track_color[0], track_color[1], track_color[2], 255),
                        );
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
                                let r1 = history[i].metric_ratio_by_key(key);
                                let r2 = history[i + 1].metric_ratio_by_key(key);
                                let x1 = widget.x as f32 + pad + (i as f32 / (n - 1) as f32) * plot_w;
                                let x2 =
                                    widget.x as f32 + pad + ((i + 1) as f32 / (n - 1) as f32) * plot_w;
                                let y1 = widget.y as f32 + pad + (1.0 - r1) * plot_h;
                                let y2 = widget.y as f32 + pad + (1.0 - r2) * plot_h;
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
        let px_count = (w * h).min(rgba.len() / 4);
        for i in 0..px_count {
            let a = rgba[i * 4 + 3] as u32;
            if a == 0 {
                continue;
            }
            let inv = 255 - a;
            let dst = i * 3;
            out_rgb[dst] = ((rgba[i * 4] as u32 * a + out_rgb[dst] as u32 * inv) / 255) as u8;
            out_rgb[dst + 1] =
                ((rgba[i * 4 + 1] as u32 * a + out_rgb[dst + 1] as u32 * inv) / 255) as u8;
            out_rgb[dst + 2] =
                ((rgba[i * 4 + 2] as u32 * a + out_rgb[dst + 2] as u32 * inv) / 255) as u8;
        }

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
                        *color,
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
                        [246, 250, 255],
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
                        *color,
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
    let (enc_rgb, ew, eh) = if rotation == 0 {
        (rgb.to_vec(), width, height)
    } else {
        let img = RgbImage::from_raw(width as u32, height as u32, rgb.to_vec())
            .ok_or_else(|| "RGB buffer length mismatch".to_string())?;
        let rotated = match rotation {
            90 => imageops::rotate90(&img),
            180 => imageops::rotate180(&img),
            270 => imageops::rotate270(&img),
            other => return Err(format!("unsupported rotation {other}")),
        };
        let (rw, rh) = (rotated.width() as u16, rotated.height() as u16);
        (rotated.into_raw(), rw, rh)
    };

    let mut q = initial_quality.clamp(45, 95);
    loop {
        let mut out = Vec::with_capacity(24_000);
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
) -> Vec<u8> {
    if let Some(bg) = override_rgb {
        if bg.len() == w * h * 3 {
            return bg.to_vec();
        }
    }
    let mut rgb = vec![0u8; w * h * 3];
    match theme.background {
        BackgroundSpec::Solid { rgb: c } => {
            for px in rgb.chunks_exact_mut(3) {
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
            for px in rgb.chunks_exact_mut(3) {
                px.copy_from_slice(&[10, 14, 22]);
            }
        }
    }
    rgb
}
