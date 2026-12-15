//! Device-independent RGBA software framebuffer.
//!
//! This is the heart of M5's renderer: everything is drawn into a plain
//! `Vec<u8>` in Winamp top-down coordinates, so the exact same code can be
//! unit-tested headlessly and later blitted into a `softbuffer` surface.
//!
//! Transparency follows the classic Winamp skin convention: pixels equal to
//! the magenta transparency key (255, 0, 255) are skipped. `Rgba8Image` from
//! `wamp-skin` already stores decoded RGBA with the key preserved.

use wamp_skin::image::Rgba8Image;
use wamp_skin::sprites::{resolve, SpriteKey};
use wamp_skin::Rgb8;

/// A top-down RGBA8 framebuffer.
#[derive(Debug, Clone)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    pub fn clear(&mut self, color: Rgb8) {
        for chunk in self.pixels.chunks_exact_mut(4) {
            chunk[0] = color.r;
            chunk[1] = color.g;
            chunk[2] = color.b;
            chunk[3] = 255;
        }
    }

    /// Set one pixel (top-down). Out-of-bounds writes are ignored.
    #[inline]
    pub fn put_pixel(&mut self, x: i32, y: i32, color: Rgb8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let o = ((y as u32 * self.width + x as u32) * 4) as usize;
        self.pixels[o] = color.r;
        self.pixels[o + 1] = color.g;
        self.pixels[o + 2] = color.b;
        self.pixels[o + 3] = 255;
    }

    #[inline]
    pub fn pixel(&self, x: u32, y: u32) -> Rgb8 {
        if x >= self.width || y >= self.height {
            return Rgb8::TRANSPARENCY_KEY;
        }
        let o = ((y * self.width + x) * 4) as usize;
        Rgb8::new(self.pixels[o], self.pixels[o + 1], self.pixels[o + 2])
    }

    /// Blit an RGBA image at (dx, dy), skipping transparent pixels.
    /// Optionally scale by an integer factor (for Double Size mode).
    pub fn blit(&mut self, img: &Rgba8Image, dx: i32, dy: i32, scale: u32) {
        let scale = scale.max(1);
        for sy in 0..img.height {
            for sx in 0..img.width {
                let s = ((sy * img.width + sx) * 4) as usize;
                if s + 3 >= img.pixels.len() {
                    continue;
                }
                let r = img.pixels[s];
                let g = img.pixels[s + 1];
                let b = img.pixels[s + 2];
                let a = img.pixels[s + 3];
                if a == 0 || Rgb8::new(r, g, b) == Rgb8::TRANSPARENCY_KEY {
                    continue;
                }
                let color = Rgb8::new(r, g, b);
                let bx = dx + sx as i32 * scale as i32;
                let by = dy + sy as i32 * scale as i32;
                for oy in 0..scale {
                    for ox in 0..scale {
                        self.put_pixel(bx + ox as i32, by + oy as i32, color);
                    }
                }
            }
        }
    }

    /// Blit a sprite resolved from a skin sheet. Missing sheets are a no-op,
    /// which lets a partially loaded skin degrade gracefully.
    pub fn blit_sprite(
        &mut self,
        sheets: &std::collections::HashMap<String, Rgba8Image>,
        key: SpriteKey,
        dx: i32,
        dy: i32,
        scale: u32,
    ) {
        let info = resolve(key);
        let Some(img) = sheets.get(info.sheet) else {
            return;
        };
        let r = info.rect;
        let sub = crop(img, r.x, r.y, r.width, r.height);
        self.blit(&sub, dx, dy, scale);
    }

    /// Fill a rectangle (solid color).
    pub fn fill_rect(&mut self, x: i32, y: i32, w: u32, h: u32, color: Rgb8) {
        for yy in 0..h {
            for xx in 0..w {
                self.put_pixel(x + xx as i32, y + yy as i32, color);
            }
        }
    }
}

/// Crop a sub-image from a sheet. Returns an empty 0×0 image if out of range.
pub fn crop(img: &Rgba8Image, x: u32, y: u32, w: u32, h: u32) -> Rgba8Image {
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y.saturating_add(h) {
        for col in x..x.saturating_add(w) {
            if col < img.width && row < img.height {
                let o = ((row * img.width + col) * 4) as usize;
                pixels.extend_from_slice(&img.pixels[o..o + 4]);
            } else {
                pixels.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    Rgba8Image {
        width: w,
        height: h,
        pixels,
    }
}

/// Seven-segment digit bitmaps, Webamp-compatible, 9×13 each.
/// Segment layout: a(top), b(top-right), c(bottom-right), d(bottom),
/// e(bottom-left), f(top-left), g(middle). Bit 0 = a ... bit 6 = g.
const SEGMENTS: [u8; 10] = [
    0b0111111, // 0
    0b0000110, // 1
    0b1011011, // 2
    0b1001111, // 3
    0b1100110, // 4
    0b1101101, // 5
    0b1111101, // 6
    0b0000111, // 7
    0b1111111, // 8
    0b1101111, // 9
];

/// Draw a time string like "01:23" using the classic 9×13 bitmap font.
/// `on` is bright green, `off` segments are dim (Winamp draws both).
pub fn draw_time(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    text: &str,
    on: Rgb8,
    off: Rgb8,
    scale: u32,
) {
    let mut cx = x;
    for ch in text.chars() {
        if ch == ':' {
            // colon dot at x+3, rows 3 and 8 (9×13 cell)
            fb.put_pixel(cx + 3, y + 3, on);
            fb.put_pixel(cx + 3, y + 8, on);
            cx += 5;
            continue;
        }
        let d = ch.to_digit(10).unwrap_or(0) as usize;
        let mask = SEGMENTS[d];
        draw_digit_segments(fb, cx, y, mask, on, off, scale);
        cx += 9 * scale as i32;
    }
}

fn draw_digit_segments(
    fb: &mut Framebuffer,
    x: i32,
    y: i32,
    mask: u8,
    on: Rgb8,
    off: Rgb8,
    scale: u32,
) {
    // (segment bit, pixels as (px, py) within the 9×13 cell)
    const A: [(i32, i32); 5] = [(2, 0), (3, 0), (4, 0), (5, 0), (6, 0)];
    const B: [(i32, i32); 5] = [(7, 1), (7, 2), (7, 3), (7, 4), (7, 5)];
    const C: [(i32, i32); 5] = [(7, 7), (7, 8), (7, 9), (7, 10), (7, 11)];
    const D: [(i32, i32); 5] = [(2, 12), (3, 12), (4, 12), (5, 12), (6, 12)];
    const E: [(i32, i32); 5] = [(1, 7), (1, 8), (1, 9), (1, 10), (1, 11)];
    const F: [(i32, i32); 5] = [(1, 1), (1, 2), (1, 3), (1, 4), (1, 5)];
    const G: [(i32, i32); 5] = [(2, 6), (3, 6), (4, 6), (5, 6), (6, 6)];
    let segs: [(u8, &[(i32, i32)]); 7] = [
        (0, &A),
        (1, &B),
        (2, &C),
        (3, &D),
        (4, &E),
        (5, &F),
        (6, &G),
    ];
    for (bit, pts) in segs {
        let lit = mask & (1 << bit) != 0;
        let color = if lit { on } else { off };
        for &(px, py) in pts {
            for oy in 0..scale {
                for ox in 0..scale {
                    fb.put_pixel(
                        x + px * scale as i32 + ox as i32,
                        y + py * scale as i32 + oy as i32,
                        color,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Rgb8 {
        Rgb8::TRANSPARENCY_KEY
    }

    #[test]
    fn framebuffer_starts_transparent_black() {
        let fb = Framebuffer::new(4, 4);
        assert_eq!(fb.pixel(0, 0), Rgb8::new(0, 0, 0));
        assert_eq!(fb.pixels.len(), 4 * 4 * 4);
    }

    #[test]
    fn put_pixel_and_oob() {
        let mut fb = Framebuffer::new(2, 2);
        fb.put_pixel(1, 1, Rgb8::new(10, 20, 30));
        assert_eq!(fb.pixel(1, 1), Rgb8::new(10, 20, 30));
        fb.put_pixel(-1, 0, Rgb8::new(9, 9, 9));
        fb.put_pixel(2, 0, Rgb8::new(9, 9, 9));
        assert_eq!(fb.pixel(0, 0), Rgb8::new(0, 0, 0));
    }

    #[test]
    fn blit_skips_transparency_key() {
        let img = Rgba8Image {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 255, 255, 0, 255, 255],
        };
        let mut fb = Framebuffer::new(2, 1);
        fb.clear(Rgb8::new(50, 50, 50));
        fb.blit(&img, 0, 0, 1);
        assert_eq!(fb.pixel(0, 0), Rgb8::new(1, 2, 3));
        // magenta key pixel is skipped, so the background (50,50,50) remains
        assert_eq!(fb.pixel(1, 0), Rgb8::new(50, 50, 50));
        let _ = key;
    }

    #[test]
    fn blit_alpha_zero_is_skipped() {
        let img = Rgba8Image {
            width: 1,
            height: 1,
            pixels: vec![200, 10, 10, 0],
        };
        let mut fb = Framebuffer::new(1, 1);
        fb.clear(Rgb8::new(50, 50, 50));
        fb.blit(&img, 0, 0, 1);
        // alpha 0 leaves opaque background untouched (clear set a=255)
        let o = 0usize;
        assert_eq!(&fb.pixels[o..o + 3], &[50, 50, 50]);
    }

    #[test]
    fn blit_scale_doubles_each_pixel() {
        let img = Rgba8Image {
            width: 1,
            height: 1,
            pixels: vec![7, 8, 9, 255],
        };
        let mut fb = Framebuffer::new(2, 2);
        fb.blit(&img, 0, 0, 2);
        for y in 0..2 {
            for x in 0..2 {
                assert_eq!(fb.pixel(x, y), Rgb8::new(7, 8, 9));
            }
        }
    }

    #[test]
    fn crop_subrect() {
        let img = Rgba8Image {
            width: 4,
            height: 2,
            pixels: (0..32).map(|i| i as u8).collect(),
        };
        let c = crop(&img, 1, 0, 2, 2);
        assert_eq!(c.width, 2);
        assert_eq!(c.height, 2);
        // first cropped pixel = source (1,0) = bytes 4..8
        assert_eq!(&c.pixels[0..4], &img.pixels[4..8]);
    }

    #[test]
    fn time_digit_zero_lights_six_segments() {
        let mut fb = Framebuffer::new(9, 13);
        draw_time(
            &mut fb,
            0,
            0,
            "0",
            Rgb8::new(0, 224, 0),
            Rgb8::new(0, 40, 0),
            1,
        );
        // segment a top-center lit
        assert_eq!(fb.pixel(4, 0), Rgb8::new(0, 224, 0));
        // segment g (middle) should be dim for '0'
        assert_eq!(fb.pixel(4, 6), Rgb8::new(0, 40, 0));
    }

    #[test]
    fn time_colon_advances_five_pixels() {
        let mut fb = Framebuffer::new(20, 13);
        draw_time(
            &mut fb,
            0,
            0,
            "1:2",
            Rgb8::new(0, 224, 0),
            Rgb8::new(0, 40, 0),
            1,
        );
        // colon dots at x=9 (after first digit's 9px)
        assert_eq!(fb.pixel(9 + 3, 3), Rgb8::new(0, 224, 0));
    }
}
