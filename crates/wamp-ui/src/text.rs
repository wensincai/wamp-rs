//! Text rendering for skinned windows.
//!
//! Winamp skins only ship a 5×6 pixel bitmap font (`text.bmp`) covering
//! ASCII, so anything outside that table — Chinese titles in particular —
//! used to disappear. ASCII still uses the authentic skin glyph sheet, while
//! characters missing from it are rasterized from a system CJK font with
//! `ab_glyph` and alpha-blended in the requested playlist/text colour.

use crate::framebuffer::{crop, Framebuffer};
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use wamp_skin::{Rgb8, SkinModel};

const GLYPH_W: u32 = 5;
const GLYPH_H: u32 = 6;

/// Map a character to a cell in the skin's 31×3 `text.bmp` glyph sheet.
pub(crate) fn glyph_cell(ch: char) -> Option<(u32, u32)> {
    let lowered = ch.to_lowercase().next().unwrap_or(ch);
    // Strip common Latin diacritics so accented titles degrade to base letters.
    let base = match lowered {
        'á' | 'à' | 'â' | 'ã' | 'ą' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'ę' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ø' | 'ő' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'ű' => 'u',
        'ñ' | 'ń' => 'n',
        'ç' | 'ć' | 'č' => 'c',
        'ß' => 's',
        other => other,
    };
    let cell = match base {
        'a'..='z' => (0, base as u32 - 'a' as u32),
        '"' => (0, 26),
        '@' => (0, 27),
        ' ' => (0, 30),
        '0'..='9' => (1, base as u32 - '0' as u32),
        '\u{2026}' => (1, 10),
        '.' => (1, 11),
        ':' => (1, 12),
        '(' => (1, 13),
        ')' => (1, 14),
        '-' => (1, 15),
        '\'' => (1, 16),
        '!' => (1, 17),
        '_' => (1, 18),
        '+' => (1, 19),
        '\\' => (1, 20),
        '/' => (1, 21),
        '[' => (1, 22),
        ']' => (1, 23),
        '^' => (1, 24),
        '&' => (1, 25),
        '%' => (1, 26),
        ',' => (1, 27),
        '=' => (1, 28),
        '$' => (1, 29),
        '#' => (1, 30),
        'å' => (2, 0),
        'ö' => (2, 1),
        'ä' => (2, 2),
        '?' => (2, 3),
        '*' => (2, 4),
        _ => return None,
    };
    Some(cell)
}

/// Load a system font with CJK coverage, once per process.
fn cjk_font() -> Option<&'static FontVec> {
    static FONT: OnceLock<Option<FontVec>> = OnceLock::new();
    FONT.get_or_init(|| {
        // Single-face TTF first, then TTC collections (face index 0).
        let candidates: &[(&str, u32)] = &[
            ("C:/Windows/Fonts/msyh.ttc", 0),
            ("C:/Windows/Fonts/simhei.ttf", 0),
            ("C:/Windows/Fonts/Deng.ttf", 0),
            ("C:/Windows/Fonts/simsun.ttc", 0),
            ("C:/Windows/Fonts/msyh.ttf", 0),
            ("/System/Library/Fonts/PingFang.ttc", 0),
            ("/System/Library/Fonts/STHeiti Medium.ttc", 0),
            ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
            ("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc", 0),
            ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
        ];
        for (path, index) in candidates {
            let Ok(bytes) = std::fs::read(path) else {
                continue;
            };
            match FontVec::try_from_vec_and_index(bytes, *index) {
                Ok(font) => return Some(font),
                Err(e) => log::debug!("font {} unusable: {}", path, e),
            }
        }
        log::warn!("no CJK-capable system font found; non-ASCII text will be skipped");
        None
    })
    .as_ref()
}

/// Whether a system fallback font is available (used by tests).
pub fn has_fallback_font() -> bool {
    cjk_font().is_some()
}

#[derive(Clone)]
struct CachedGlyph {
    width: u32,
    height: u32,
    left: i32,
    top: i32,
    advance: i32,
    coverage: Vec<u8>,
}

type GlyphCache = Mutex<HashMap<(char, u32), Option<CachedGlyph>>>;

fn glyph_cache() -> &'static GlyphCache {
    static CACHE: OnceLock<GlyphCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn rasterize(ch: char, px: u32) -> Option<CachedGlyph> {
    let key = (ch, px);
    if let Some(hit) = glyph_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
    {
        return hit.clone();
    }
    let result = cjk_font().and_then(|font| {
        let scale = PxScale::from(px as f32);
        let scaled = font.as_scaled(scale);
        let id = font.glyph_id(ch);
        let advance = scaled.h_advance(id).round().max(1.0) as i32;
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
        let outlined = font.outline_glyph(glyph)?;
        let bounds = outlined.px_bounds();
        let width = bounds.width().ceil() as u32;
        let height = bounds.height().ceil() as u32;
        if width == 0 || height == 0 {
            return Some(CachedGlyph {
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                advance,
                coverage: Vec::new(),
            });
        }
        let mut coverage = vec![0u8; (width * height) as usize];
        outlined.draw(|gx, gy, c| {
            if gx < width && gy < height {
                let idx = (gy * width + gx) as usize;
                let value = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                if value > coverage[idx] {
                    coverage[idx] = value;
                }
            }
        });
        Some(CachedGlyph {
            width,
            height,
            left: bounds.min.x.floor() as i32,
            top: bounds.min.y.floor() as i32,
            advance,
            coverage,
        })
    });
    glyph_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, result.clone());
    result
}

fn blend_pixel(fb: &mut Framebuffer, x: i32, y: i32, color: Rgb8, alpha: u8) {
    if x < 0 || y < 0 || x >= fb.width as i32 || y >= fb.height as i32 {
        return;
    }
    let o = ((y as u32 * fb.width + x as u32) * 4) as usize;
    if o + 3 >= fb.pixels.len() {
        return;
    }
    if alpha == 255 {
        fb.pixels[o] = color.r;
        fb.pixels[o + 1] = color.g;
        fb.pixels[o + 2] = color.b;
    } else {
        let a = alpha as u32;
        let inv = 255 - a;
        fb.pixels[o] = ((fb.pixels[o] as u32 * inv + color.r as u32 * a) / 255) as u8;
        fb.pixels[o + 1] = ((fb.pixels[o + 1] as u32 * inv + color.g as u32 * a) / 255) as u8;
        fb.pixels[o + 2] = ((fb.pixels[o + 2] as u32 * inv + color.b as u32 * a) / 255) as u8;
    }
    fb.pixels[o + 3] = 255;
}

/// Style parameters for [`draw_text`].
#[derive(Debug, Clone, Copy)]
pub struct TextStyle {
    pub scale: u32,
    pub color: Rgb8,
    /// Clip boundary in physical pixels; text is not drawn beyond this x.
    pub clip_right: i32,
}

/// Draw a single line of text with a fixed 13-logical-pixel line box.
///
/// `x` and `y` are physical pixels of the line's top-left corner. `style`
/// carries the integer UI scale, the fallback text colour and the right
/// clipping boundary so long titles never spill over a border.
pub fn draw_text(
    fb: &mut Framebuffer,
    skin: &SkinModel,
    text: &str,
    x: i32,
    y: i32,
    style: TextStyle,
) {
    let TextStyle {
        scale,
        color,
        clip_right,
    } = style;
    let s = scale.max(1) as i32;
    let sheet = skin.images.get("text");
    let baseline = y + 11 * s;
    let mut cx = x;
    for ch in text.chars() {
        if cx >= clip_right {
            break;
        }
        let cell = glyph_cell(ch);
        if let (Some((row, col)), Some(sheet)) = (cell, sheet) {
            let sx = col * GLYPH_W;
            let sy = row * GLYPH_H;
            if sx + GLYPH_W <= sheet.width && sy + GLYPH_H <= sheet.height {
                let sub = crop(sheet, sx, sy, GLYPH_W, GLYPH_H);
                let top = baseline - 7 * s;
                // Draw glyph pixels individually so clipping works.
                for py in 0..GLYPH_H as i32 {
                    for px in 0..GLYPH_W as i32 {
                        let so = ((py as u32 * GLYPH_W + px as u32) * 4) as usize;
                        if so + 3 >= sub.pixels.len() {
                            continue;
                        }
                        let r = sub.pixels[so];
                        let g = sub.pixels[so + 1];
                        let b = sub.pixels[so + 2];
                        let a = sub.pixels[so + 3];
                        if a == 0 || Rgb8::new(r, g, b) == Rgb8::TRANSPARENCY_KEY {
                            continue;
                        }
                        let bx = cx + px * s;
                        let by = top + py * s;
                        for oy in 0..s {
                            for ox in 0..s {
                                let dx = bx + ox;
                                if dx < clip_right && dx >= x {
                                    fb.put_pixel(dx, by + oy, Rgb8::new(r, g, b));
                                }
                            }
                        }
                    }
                }
            }
            cx += GLYPH_W as i32 * s;
            continue;
        }

        if ch == ' ' || ch == '\u{3000}' {
            cx += if ch == ' ' { 4 * s } else { 12 * s };
            continue;
        }
        if ch.is_control() {
            continue;
        }
        let px = 12 * scale.max(1);
        let Some(g) = rasterize(ch, px) else {
            // No fallback font: show a placeholder box so the text is at least
            // visibly truncated rather than silently vanishing.
            if !ch.is_ascii() {
                cx += 6 * s;
            }
            continue;
        };
        let ink_x = cx + g.left;
        let ink_y = baseline + g.top;
        for gy in 0..g.height {
            let dy = ink_y + gy as i32;
            for gx in 0..g.width {
                let dx = ink_x + gx as i32;
                if dx >= clip_right || dx < x {
                    continue;
                }
                let a = g.coverage[(gy * g.width + gx) as usize];
                if a > 0 {
                    blend_pixel(fb, dx, dy, color, a);
                }
            }
        }
        cx += g.advance;
    }
}

/// Measure the width in logical pixels of `text` using the same rules as
/// [`draw_text`] (used for centering where needed).
pub fn measure_text(text: &str, scale: u32) -> i32 {
    let s = scale.max(1) as i32;
    let mut width = 0;
    for ch in text.chars() {
        if glyph_cell(ch).is_some() {
            width += GLYPH_W as i32 * s;
        } else if ch == ' ' {
            width += 4 * s;
        } else if ch == '\u{3000}' {
            width += 12 * s;
        } else if let Some(g) = rasterize(ch, 12 * scale.max(1)) {
            width += g.advance;
        } else if !ch.is_ascii() {
            width += 6 * s;
        }
    }
    width
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_cell_covers_ascii_and_rejects_cjk() {
        assert!(glyph_cell('a').is_some());
        assert!(glyph_cell('Z').is_some());
        assert!(glyph_cell('?').is_some());
        assert!(glyph_cell('听').is_none());
    }

    #[test]
    fn draws_cjk_glyphs_when_font_available() {
        if !has_fallback_font() {
            return;
        }
        let skin = SkinModel {
            images: Default::default(),
            viscolors: Vec::new(),
            playlist_style: Default::default(),
            main_window_region: None,
            eq_graph_line_colors: Vec::new(),
            eq_preamp_line_color: Rgb8::new(0, 255, 0),
        };
        let mut fb = Framebuffer::new(200, 26);
        fb.clear(Rgb8::new(0, 0, 0));
        draw_text(
            &mut fb,
            &skin,
            "听说？",
            0,
            0,
            TextStyle {
                scale: 1,
                color: Rgb8::new(0, 255, 0),
                clip_right: 200,
            },
        );
        let ink = fb
            .pixels
            .chunks_exact(4)
            .filter(|p| p[1] > p[0] && p[1] > p[2])
            .count();
        assert!(ink > 30, "expected CJK glyph pixels, got {}", ink);
    }
}
