//! Lazy-loaded smooth anti-aliased TrueType/OpenType text renderer powered by `ab_glyph`
//! and runtime-loaded Windows system fonts (`Segoe UI` + on-demand `Microsoft YaHei` CJK).
//!
//! CJK fonts (~18 MB each) are loaded strictly on demand when a non-Latin glyph is actually
//! drawn, keeping ASCII-only headless cold-head streaming memory near ~34 MB RSS.

use std::fs;
use std::sync::OnceLock;

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont};

use crate::bitmap_font::draw_text_in_box;

struct LatinFonts {
    regular: Option<FontVec>,
    bold: Option<FontVec>,
}

impl LatinFonts {
    fn load() -> Self {
        let regular = load_first(&[
            (r"C:\Windows\Fonts\segoeuisl.ttf", 0),
            (r"C:\Windows\Fonts\segoeui.ttf", 0),
            (r"C:\Windows\Fonts\arial.ttf", 0),
        ]);
        let bold = load_first(&[
            (r"C:\Windows\Fonts\segoeuib.ttf", 0),
            (r"C:\Windows\Fonts\arialbd.ttf", 0),
            (r"C:\Windows\Fonts\segoeui.ttf", 0),
        ]);
        Self { regular, bold }
    }
}

fn latin_fonts() -> &'static LatinFonts {
    static LATIN: OnceLock<LatinFonts> = OnceLock::new();
    LATIN.get_or_init(LatinFonts::load)
}

fn cjk_regular() -> Option<&'static FontVec> {
    static CJK_REG: OnceLock<Option<FontVec>> = OnceLock::new();
    CJK_REG
        .get_or_init(|| {
            load_first(&[
                (r"C:\Windows\Fonts\msyh.ttc", 0),
                (r"C:\Windows\Fonts\simhei.ttf", 0),
            ])
        })
        .as_ref()
}

fn cjk_bold() -> Option<&'static FontVec> {
    static CJK_BOLD: OnceLock<Option<FontVec>> = OnceLock::new();
    CJK_BOLD
        .get_or_init(|| {
            load_first(&[
                (r"C:\Windows\Fonts\msyhbd.ttc", 0),
                (r"C:\Windows\Fonts\msyh.ttc", 0),
                (r"C:\Windows\Fonts\simhei.ttf", 0),
            ])
        })
        .as_ref()
}

fn pick_font(ch: char, bold: bool) -> Option<&'static FontVec> {
    let latin = latin_fonts();
    let primary = if bold {
        latin.bold.as_ref().or(latin.regular.as_ref())
    } else {
        latin.regular.as_ref().or(latin.bold.as_ref())
    };

    if let Some(p) = primary {
        if p.glyph_id(ch) != GlyphId(0) {
            return Some(p);
        }
    }

    // Only touch large CJK TTC files when a character is actually absent from Segoe UI.
    let fallback = if bold {
        cjk_bold().or_else(cjk_regular)
    } else {
        cjk_regular().or_else(cjk_bold)
    };

    if let Some(f) = fallback {
        if f.glyph_id(ch) != GlyphId(0) {
            return Some(f);
        }
    }
    primary.or(fallback)
}

fn load_first(candidates: &[(&str, u32)]) -> Option<FontVec> {
    for &(path, index) in candidates {
        if let Ok(bytes) = fs::read(path) {
            if let Ok(font) = FontVec::try_from_vec_and_index(bytes, index) {
                return Some(font);
            }
        }
    }
    None
}

/// Returns `true` when at least one system TrueType/OpenType font is available.
pub fn has_system_fonts() -> bool {
    let l = latin_fonts();
    l.regular.is_some() || l.bold.is_some() || cjk_regular().is_some()
}

/// Converts legacy small integer scale values (`1..=8`) to smooth pixel heights,
/// while passing explicit pixel sizes (`> 8`) straight through.
#[inline]
pub fn normalize_font_px(raw_size: u16) -> f32 {
    match raw_size {
        0 | 1 => 13.0,
        2 => 17.0,
        3 => 26.0,
        4 => 34.0,
        5 => 42.0,
        6 => 52.0,
        7 => 60.0,
        8 => 68.0,
        px => px as f32,
    }
}

/// Draws smooth anti-aliased text into an RGB888 buffer with lazy Latin+CJK fallback.
/// Falls back to the legacy bitmap font only if no system TrueType fonts exist.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_aa(
    rgb: &mut [u8],
    buf_w: u32,
    buf_h: u32,
    text: &str,
    x: i32,
    y: i32,
    box_w: u32,
    box_h: u32,
    px_size: f32,
    color: [u8; 3],
    bold: bool,
    centered: bool,
) {
    if text.is_empty() {
        return;
    }

    if !has_system_fonts() {
        let legacy_scale = (px_size / 8.0).round().max(1.0) as u16;
        draw_text_in_box(
            rgb,
            buf_w,
            buf_h,
            text,
            x,
            y,
            box_w,
            box_h,
            legacy_scale,
            color,
            centered,
        );
        return;
    }

    let scale = PxScale::from(px_size.max(8.0));
    let mut total_width = 0.0f32;
    let mut max_ascent = 0.0f32;
    let mut min_descent = 0.0f32;
    let mut prev_glyph: Option<(*const FontVec, GlyphId)> = None;

    for ch in text.chars() {
        let Some(font) = pick_font(ch, bold) else {
            continue;
        };
        let sf = font.as_scaled(scale);
        let gid = sf.glyph_id(ch);
        let fp = font as *const FontVec;
        if let Some((prev_fp, prev_gid)) = prev_glyph {
            if prev_fp == fp {
                total_width += sf.kern(prev_gid, gid);
            }
        }
        total_width += sf.h_advance(gid);
        max_ascent = max_ascent.max(sf.ascent());
        min_descent = min_descent.min(sf.descent());
        prev_glyph = Some((fp, gid));
    }

    let mut pen_x = if centered {
        x as f32 + (box_w as f32 - total_width) * 0.5
    } else {
        x as f32
    };
    let baseline_y = y as f32 + (box_h as f32 + max_ascent + min_descent) * 0.5;
    let bw = buf_w as i32;
    let bh = buf_h as i32;
    prev_glyph = None;

    for ch in text.chars() {
        let Some(font) = pick_font(ch, bold) else {
            continue;
        };
        let sf = font.as_scaled(scale);
        let gid = sf.glyph_id(ch);
        let fp = font as *const FontVec;
        if let Some((prev_fp, prev_gid)) = prev_glyph {
            if prev_fp == fp {
                pen_x += sf.kern(prev_gid, gid);
            }
        }

        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, baseline_y));
        if let Some(outlined) = sf.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let ox = bounds.min.x.floor() as i32;
            let oy = bounds.min.y.floor() as i32;
            outlined.draw(|gx, gy, cov| {
                let alpha = cov.clamp(0.0, 1.0);
                if alpha <= 0.004 {
                    return;
                }
                let px = ox + gx as i32;
                let py = oy + gy as i32;
                if px >= 0 && py >= 0 && px < bw && py < bh {
                    let idx = ((py as u32 * buf_w + px as u32) * 3) as usize;
                    let inv = 1.0 - alpha;
                    rgb[idx] = (color[0] as f32 * alpha + rgb[idx] as f32 * inv).round() as u8;
                    rgb[idx + 1] =
                        (color[1] as f32 * alpha + rgb[idx + 1] as f32 * inv).round() as u8;
                    rgb[idx + 2] =
                        (color[2] as f32 * alpha + rgb[idx + 2] as f32 * inv).round() as u8;
                }
            });
        }

        pen_x += sf.h_advance(gid);
        prev_glyph = Some((fp, gid));
    }
}
