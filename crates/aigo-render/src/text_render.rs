//! Lazy-loaded smooth anti-aliased TrueType/OpenType text renderer powered by `ab_glyph`
//! and runtime-loaded Windows system fonts.
//!
//! Memory optimization: loads ONLY `msyh.ttc` (never duplicate 16.1 MB `msyhbd.ttc`),
//! applying crisp synthetic bold coverage when `bold == true` on CJK fallback glyphs.
//! Supports direct drawing into both RGB888 (cold-head LCD) and RGBA8888 (HiDPI desktop UI).

use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, OnceLock, RwLock};

use ab_glyph::{Font, FontVec, GlyphId, PxScale, ScaleFont};

use crate::bitmap_font::draw_text_in_box;

/// Built-in selectable Windows TrueType font families `(id, zh_display_name)`.
pub const FONT_FAMILIES: &[(&str, &str)] = &[
    ("default", "微软雅黑 / Segoe"),
    ("consolas", "Consolas 等宽"),
    ("bahnschrift", "Bahnschrift 工业"),
    ("impact", "Impact 粗仪表"),
    ("georgia", "Georgia 衬线"),
    ("kaiti", "楷体 SimKai"),
    ("simsun", "宋体 SimSun"),
];

pub fn font_family_label(id: &str) -> &'static str {
    let key = if id.is_empty() { "default" } else { id };
    FONT_FAMILIES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, label)| *label)
        .unwrap_or("微软雅黑 / Segoe")
}

struct LatinFonts {
    regular: Option<FontVec>,
    bold: Option<FontVec>,
}

impl LatinFonts {
    fn load() -> Self {
        let regular = load_first(&[
            (r"C:\Windows\Fonts\segoeui.ttf", 0),
            (r"C:\Windows\Fonts\segoeuisl.ttf", 0),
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

fn custom_font(family: &str, bold: bool) -> Option<Arc<FontVec>> {
    if family.is_empty() || family == "default" {
        return None;
    }
    static CACHE: OnceLock<RwLock<HashMap<(String, bool), Option<Arc<FontVec>>>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let key = (family.to_string(), bold);

    if let Ok(r) = cache.read() {
        if let Some(found) = r.get(&key) {
            return found.clone();
        }
    }

    let loaded = load_family_candidates(family, bold).map(Arc::new);
    if let Ok(mut w) = cache.write() {
        w.insert(key, loaded.clone());
    }
    loaded
}

fn load_family_candidates(family: &str, bold: bool) -> Option<FontVec> {
    match family {
        "consolas" => {
            if bold {
                load_first(&[
                    (r"C:\Windows\Fonts\consolab.ttf", 0),
                    (r"C:\Windows\Fonts\consola.ttf", 0),
                ])
            } else {
                load_first(&[(r"C:\Windows\Fonts\consola.ttf", 0)])
            }
        }
        "bahnschrift" => load_first(&[(r"C:\Windows\Fonts\bahnschrift.ttf", 0)]),
        "impact" => load_first(&[(r"C:\Windows\Fonts\impact.ttf", 0)]),
        "georgia" => {
            if bold {
                load_first(&[
                    (r"C:\Windows\Fonts\georgiab.ttf", 0),
                    (r"C:\Windows\Fonts\georgia.ttf", 0),
                ])
            } else {
                load_first(&[(r"C:\Windows\Fonts\georgia.ttf", 0)])
            }
        }
        "kaiti" => load_first(&[(r"C:\Windows\Fonts\simkai.ttf", 0)]),
        "simsun" => load_first(&[(r"C:\Windows\Fonts\simsun.ttc", 0)]),
        _ => None,
    }
}

enum ResolvedFont<'a> {
    Static(&'a FontVec, bool),
    Cached(Arc<FontVec>, bool),
}

impl<'a> ResolvedFont<'a> {
    #[inline]
    fn as_ref(&self) -> &FontVec {
        match self {
            Self::Static(f, _) => f,
            Self::Cached(a, _) => a.as_ref(),
        }
    }

    #[inline]
    fn synth_bold(&self) -> bool {
        match self {
            Self::Static(_, b) | Self::Cached(_, b) => *b,
        }
    }

    #[inline]
    fn ptr(&self) -> *const FontVec {
        self.as_ref() as *const FontVec
    }
}

fn pick_font<'a>(ch: char, family: &str, bold: bool) -> Option<ResolvedFont<'a>> {
    if let Some(custom) = custom_font(family, bold) {
        if custom.glyph_id(ch) != GlyphId(0) {
            return Some(ResolvedFont::Cached(custom, false));
        }
    }

    let latin = latin_fonts();
    let primary = if bold {
        latin.bold.as_ref().or(latin.regular.as_ref())
    } else {
        latin.regular.as_ref().or(latin.bold.as_ref())
    };
    if let Some(p) = primary {
        if p.glyph_id(ch) != GlyphId(0) {
            return Some(ResolvedFont::Static(p, false));
        }
    }

    // Single CJK TTC (`msyh.ttc`) with synthetic bold coverage saves 16.1 MB RAM.
    if let Some(f) = cjk_regular() {
        if f.glyph_id(ch) != GlyphId(0) {
            return Some(ResolvedFont::Static(f, bold));
        }
    }

    primary
        .or_else(cjk_regular)
        .map(|f| ResolvedFont::Static(f, bold))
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

pub fn has_system_fonts() -> bool {
    let l = latin_fonts();
    l.regular.is_some() || l.bold.is_some() || cjk_regular().is_some()
}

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

/// Draws smooth anti-aliased text into an RGB888 buffer (default system fonts).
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
    draw_text_aa_buf(
        rgb, 3, buf_w, buf_h, text, x, y, box_w, box_h, px_size, color, "default", bold, centered,
    );
}

/// Draws smooth anti-aliased text directly into an RGBA8888 buffer (zero extra RGB copy).
#[allow(clippy::too_many_arguments)]
pub fn draw_text_aa_rgba(
    rgba: &mut [u8],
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
    draw_text_aa_buf(
        rgba, 4, buf_w, buf_h, text, x, y, box_w, box_h, px_size, color, "default", bold, centered,
    );
}

/// Draws smooth anti-aliased text into an RGB888 buffer with a selectable font family.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_aa_styled(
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
    font_family: &str,
    bold: bool,
    centered: bool,
) {
    draw_text_aa_buf(
        rgb,
        3,
        buf_w,
        buf_h,
        text,
        x,
        y,
        box_w,
        box_h,
        px_size,
        color,
        font_family,
        bold,
        centered,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_text_aa_buf(
    buf: &mut [u8],
    channels: usize,
    buf_w: u32,
    buf_h: u32,
    text: &str,
    x: i32,
    y: i32,
    box_w: u32,
    box_h: u32,
    px_size: f32,
    color: [u8; 3],
    font_family: &str,
    bold: bool,
    centered: bool,
) {
    if text.is_empty() {
        return;
    }

    if !has_system_fonts() && channels == 3 {
        let legacy_scale = (px_size / 8.0).round().max(1.0) as u16;
        draw_text_in_box(
            buf,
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
        let Some(font) = pick_font(ch, font_family, bold) else {
            continue;
        };
        let sf = font.as_ref().as_scaled(scale);
        let gid = sf.glyph_id(ch);
        let fp = font.ptr();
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
        (x as f32 + (box_w as f32 - total_width) * 0.5).round()
    } else {
        (x as f32).round()
    };
    let baseline_y = (y as f32 + (box_h as f32 + max_ascent + min_descent) * 0.5).round();
    let bw = buf_w as i32;
    let bh = buf_h as i32;
    prev_glyph = None;

    for ch in text.chars() {
        let Some(font) = pick_font(ch, font_family, bold) else {
            continue;
        };
        let sf = font.as_ref().as_scaled(scale);
        let gid = sf.glyph_id(ch);
        let fp = font.ptr();
        let synth_bold = font.synth_bold();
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
                let mut alpha = cov.clamp(0.0, 1.0);
                if alpha <= 0.004 {
                    return;
                }
                if synth_bold {
                    alpha = alpha.powf(0.72);
                }
                let px = ox + gx as i32;
                let py = oy + gy as i32;
                if px >= 0 && py >= 0 && px < bw && py < bh {
                    let idx = (py as u32 * buf_w + px as u32) as usize * channels;
                    let inv = 1.0 - alpha;
                    buf[idx] = (color[0] as f32 * alpha + buf[idx] as f32 * inv).round() as u8;
                    buf[idx + 1] =
                        (color[1] as f32 * alpha + buf[idx + 1] as f32 * inv).round() as u8;
                    buf[idx + 2] =
                        (color[2] as f32 * alpha + buf[idx + 2] as f32 * inv).round() as u8;
                    if channels == 4 {
                        buf[idx + 3] = 255;
                    }
                }
            });
        }

        pen_x += sf.h_advance(gid);
        prev_glyph = Some((fp, gid));
    }
}
