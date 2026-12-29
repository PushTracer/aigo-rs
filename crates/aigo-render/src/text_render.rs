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
    fn load(load: impl Fn(&[(&str, u32)]) -> Option<FontVec>) -> Self {
        let regular = load(&[
            (r"segoeui.ttf", 0),
            (r"segoeuisl.ttf", 0),
            (r"arial.ttf", 0),
        ]);
        let bold = load(&[
            (r"segoeuib.ttf", 0),
            (r"arialbd.ttf", 0),
            (r"segoeui.ttf", 0),
        ]);
        Self { regular, bold }
    }
}

fn latin_fonts() -> &'static LatinFonts {
    static LATIN: OnceLock<LatinFonts> = OnceLock::new();
    LATIN.get_or_init(|| LatinFonts::load(load_first))
}

fn cjk_regular() -> Option<&'static FontVec> {
    static CJK_REG: OnceLock<Option<FontVec>> = OnceLock::new();
    CJK_REG
        .get_or_init(|| {
            load_first(&[
                (r"msyh.ttc", 0),
                (r"simhei.ttf", 0),
                ("simsun.ttc", 0),
                ("msjh.ttc", 0),
            ])
        })
        .as_ref()
}

fn custom_font(family: &str, bold: bool) -> Option<Arc<FontVec>> {
    if family.is_empty()
        || family == "default"
        || !FONT_FAMILIES.iter().any(|(id, _)| *id == family)
    {
        return None;
    }
    type FontCache = HashMap<(String, bool), Option<Arc<FontVec>>>;
    static CACHE: OnceLock<RwLock<FontCache>> = OnceLock::new();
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
                load_first(&[(r"consolab.ttf", 0), (r"consola.ttf", 0)])
            } else {
                load_first(&[(r"consola.ttf", 0)])
            }
        }
        "bahnschrift" => load_first(&[(r"bahnschrift.ttf", 0)]),
        "impact" => load_first(&[(r"impact.ttf", 0)]),
        "georgia" => {
            if bold {
                load_first(&[(r"georgiab.ttf", 0), (r"georgia.ttf", 0)])
            } else {
                load_first(&[(r"georgia.ttf", 0)])
            }
        }
        "kaiti" => load_first(&[(r"simkai.ttf", 0)]),
        "simsun" => load_first(&[(r"simsun.ttc", 0)]),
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

    pick_system(ch, bold, latin_fonts(), cjk_regular)
}

fn pick_system<'a>(
    ch: char,
    bold: bool,
    latin: &'a LatinFonts,
    cjk: impl FnOnce() -> Option<&'a FontVec>,
) -> Option<ResolvedFont<'a>> {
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
    let fallback = cjk();
    if let Some(f) = fallback {
        if f.glyph_id(ch) != GlyphId(0) {
            return Some(ResolvedFont::Static(f, bold));
        }
    }

    primary
        .or(fallback)
        .filter(|f| f.glyph_id('?') != GlyphId(0))
        .map(|f| ResolvedFont::Static(f, bold))
}

fn visible_glyph(font: &FontVec, ch: char) -> GlyphId {
    let id = font.glyph_id(ch);
    if id == GlyphId(0) {
        font.glyph_id('?')
    } else {
        id
    }
}

fn load_first(candidates: &[(&str, u32)]) -> Option<FontVec> {
    let root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)?
        .join("Fonts");
    for &(name, index) in candidates {
        let path = root.join(name);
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

// Cache only the exact TrueType coverage. Color and destination stay dynamic.
// All resolved fonts are held for the lifetime of the process. A thread-local
// cache keeps UI and renderer independent and never shares font pointers.
#[derive(Hash, Eq, PartialEq)]
struct GlyphKey {
    font: *const FontVec,
    id: GlyphId,
    size: u32,
    fraction: u32,
    synth_bold: bool,
}

struct Coverage {
    x: i32,
    y: i32,
    alpha: f32,
}

#[derive(Default)]
struct GlyphCache {
    entries: HashMap<GlyphKey, Box<[Coverage]>>,
    bytes: usize,
}

thread_local! {
    static COVERAGE: std::cell::RefCell<GlyphCache> = Default::default();
}

/// Release this thread's glyph coverage when the desktop is hidden.
pub fn release_coverage_cache() {
    COVERAGE.with_borrow_mut(|cache| *cache = Default::default());
}

impl GlyphCache {
    const BUDGET: usize = 2 * 1024 * 1024;
    fn draw(&mut self, key: GlyphKey, font: &FontVec, mut put: impl FnMut(i32, i32, f32)) {
        if let Some(pixels) = self.entries.get(&key) {
            for p in pixels {
                put(p.x, p.y, p.alpha);
            }
            return;
        }
        let glyph = key.id.with_scale_and_position(
            PxScale::from(f32::from_bits(key.size)),
            ab_glyph::point(f32::from_bits(key.fraction), 0.0),
        );
        let mut pixels = Vec::new();
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            let ox = bounds.min.x.floor() as i32;
            let oy = bounds.min.y.floor() as i32;
            let cacheable = bounds.width() * bounds.height() <= 16384.;
            outlined.draw(|gx, gy, cov| {
                let mut alpha = cov.clamp(0.0, 1.0);
                if alpha <= 0.004 {
                    return;
                }
                if key.synth_bold {
                    alpha = alpha.powf(0.72);
                }
                let x = ox + gx as i32;
                let y = oy + gy as i32;
                put(x, y, alpha);
                if cacheable {
                    pixels.push(Coverage { x, y, alpha });
                }
            });
            if !cacheable {
                return;
            }
        }
        let bytes = pixels.len() * std::mem::size_of::<Coverage>();
        if self.entries.len() >= 2048 || self.bytes + bytes > Self::BUDGET {
            self.entries.clear();
            self.bytes = 0;
        }
        self.entries.insert(key, pixels.into_boxed_slice());
        self.bytes += bytes;
    }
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

    if !has_system_fonts() {
        static WARN: std::sync::Once = std::sync::Once::new();
        WARN.call_once(|| {
            eprintln!("No supported TrueType system font available; text rendering disabled")
        });
        return;
    }

    let scale = PxScale::from(px_size.max(8.0));
    let mut total_width = 0.0f32;
    let mut max_ascent = 0.0f32;
    let mut min_descent = 0.0f32;
    let mut prev_glyph: Option<(*const FontVec, GlyphId)> = None;

    // Retain the last prefix that leaves room for a single ellipsis.
    // Only desktop labels use this policy. LCD themes own their text layout.
    let mut prefix = 0;
    let mut overflow = false;
    let mut ellipsis = None;
    for (at, ch) in text.char_indices() {
        let Some(font) = pick_font(ch, font_family, bold) else {
            continue;
        };
        let sf = font.as_ref().as_scaled(scale);
        let gid = visible_glyph(font.as_ref(), ch);
        let fp = font.ptr();
        if let Some((prev_fp, prev_gid)) = prev_glyph {
            if prev_fp == fp {
                total_width += sf.kern(prev_gid, gid);
            }
        }
        total_width += sf.h_advance(gid);
        if channels == 4 {
            if total_width > box_w as f32 {
                overflow = true;
                break;
            }
            let reserve = *ellipsis.get_or_insert_with(|| {
                pick_font('…', font_family, bold)
                    .map(|f| {
                        f.as_ref()
                            .as_scaled(scale)
                            .h_advance(visible_glyph(f.as_ref(), '…'))
                    })
                    .unwrap_or_default()
            });
            if total_width + reserve <= box_w as f32 {
                prefix = at + ch.len_utf8();
            }
        }
        max_ascent = max_ascent.max(sf.ascent());
        min_descent = min_descent.min(sf.descent());
        prev_glyph = Some((fp, gid));
    }

    if overflow {
        if &text[prefix..] == "…" {
            return;
        }
        let label = format!("{}…", &text[..prefix]);
        return draw_text_aa_buf(
            buf,
            channels,
            buf_w,
            buf_h,
            &label,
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
        let gid = visible_glyph(font.as_ref(), ch);
        let fp = font.ptr();
        let synth_bold = font.synth_bold();
        if let Some((prev_fp, prev_gid)) = prev_glyph {
            if prev_fp == fp {
                pen_x += sf.kern(prev_gid, gid);
            }
        }

        let key = GlyphKey {
            font: fp,
            id: gid,
            size: scale.x.to_bits(),
            fraction: pen_x.fract().to_bits(),
            synth_bold,
        };
        COVERAGE.with_borrow_mut(|cache| {
            cache.draw(key, font.as_ref(), |dx, dy, alpha| {
                let px = pen_x as i32 + dx;
                let py = baseline_y as i32 + dy;
                if px >= 0
                    && py >= 0
                    && px < bw
                    && py < bh
                    && (channels != 4
                        || (px >= x
                            && py >= y
                            && px < x.saturating_add_unsigned(box_w)
                            && py < y.saturating_add_unsigned(box_h)))
                {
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
        });

        pen_x += sf.h_advance(gid);
        prev_glyph = Some((fp, gid));
    }
}

#[test]
fn cached_true_type_coverage_preserves_color_fraction_and_clipping() {
    let paint = |x, color| {
        let mut rgb = vec![19; 160 * 60 * 3];
        draw_text_aa(
            &mut rgb,
            160,
            60,
            "12:34 °C 温度",
            x,
            0,
            160,
            60,
            23.5,
            color,
            true,
            false,
        );
        rgb
    };
    let first = paint(-7, [255, 200, 42]);
    assert!(first.iter().any(|&x| x != 19));
    assert_ne!(first, paint(-7, [0, 0, 255]));
    assert_eq!(first, paint(-7, [255, 200, 42]));
    let warm = paint(3, [12, 34, 56]);
    COVERAGE.with_borrow_mut(|c| *c = Default::default());
    assert_eq!(warm, paint(3, [12, 34, 56]));
}

#[test]
fn missing_fonts_use_outline_fallback_or_disable_text() {
    let latin = LatinFonts::load(|list| load_first(&list[1..]));
    let backup = load_first(&[("simhei.ttf", 0), ("simsun.ttc", 0), ("msyh.ttc", 0)]);
    for bold in [false, true] {
        for c in "温度溫度CPU 99% °C °F".chars() {
            let f = pick_system(c, bold, &latin, || backup.as_ref()).unwrap();
            assert_ne!(f.as_ref().glyph_id(c), GlyphId(0));
        }
        let f = pick_system('温', bold, &latin, || None).unwrap();
        assert_eq!(visible_glyph(f.as_ref(), '温'), f.as_ref().glyph_id('?'));
        assert!(pick_system('9', bold, &LatinFonts::load(|_| None), || None).is_none());
    }
}

#[test]
fn long_desktop_labels_cannot_overpaint_nearby_controls() {
    for centered in [true, false] {
        let mut rgba = vec![0; 160 * 64 * 4];
        draw_text_aa_rgba(
            &mut rgba,
            160,
            64,
            &"监控溫度 100% CPU".repeat(100),
            20,
            16,
            96,
            24,
            22.,
            [255; 3],
            true,
            centered,
        );
        assert!(rgba.contains(&255));
        for (n, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
            if !(20..116).contains(&(n % 160)) || !(16..40).contains(&(n / 160)) {
                assert_eq!(*p, [0; 4]);
            }
        }
    }
}
