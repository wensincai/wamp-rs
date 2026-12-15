//! BMP/PNG decode and sprite-sheet loading. Port of `SkinParserUtils`
//! image functions (Swift + NSImage/CGImage), rebuilt on the `image` crate.

use crate::archive::extract_zip;
use image::DynamicImage;
use std::collections::HashMap;

/// An RGBA8 image with top-down row order (row 0 = image top), matching
/// Winamp's coordinate system.
#[derive(Debug, Clone)]
pub struct Rgba8Image {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, row-major, top-down.
    pub pixels: Vec<u8>,
}

impl Rgba8Image {
    pub fn from_dynamic(img: DynamicImage) -> Self {
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        Self {
            width,
            height,
            pixels: rgba.into_raw(),
        }
    }

    /// Pixel color at Winamp coordinates (top-down). Returns the transparency
    /// key for out-of-bounds coordinates so callers fail soft.
    pub fn rgb_at(&self, x: u32, y: u32) -> crate::color::Rgb8 {
        if x >= self.width || y >= self.height {
            return crate::color::Rgb8::TRANSPARENCY_KEY;
        }
        let offset = (y * self.width + x) as usize * 4;
        crate::color::Rgb8::new(
            self.pixels[offset],
            self.pixels[offset + 1],
            self.pixels[offset + 2],
        )
    }
}

/// Decodes BMP/PNG data into an [`Rgba8Image`].
pub fn decode_image(data: &[u8]) -> Option<Rgba8Image> {
    let img = image::load_from_memory(data).ok()?;
    Some(Rgba8Image::from_dynamic(img))
}

/// Loads a named image (tries `.bmp` then `.png`) from extracted entries.
pub fn load_image(name: &str, entries: &HashMap<String, Vec<u8>>) -> Option<Rgba8Image> {
    // Port of (name as NSString).deletingPathExtension.lowercased()
    let base = match name.rfind('.') {
        Some(pos) if pos > 0 => &name[..pos],
        _ => name,
    }
    .to_lowercase();
    for ext in ["bmp", "png"] {
        let key = format!("{}.{}", base, ext);
        if let Some(data) = entries.get(&key) {
            if let Some(img) = decode_image(data) {
                return Some(img);
            }
        }
    }
    None
}

/// Sheet base names from the skin spec, in load order.
pub const SHEET_BASE_NAMES: &[&str] = &[
    "main", "titlebar", "cbuttons", "numbers", "playpaus", "monoster", "posbar", "volume",
    "balance", "shufrep", "eqmain", "pledit", "text",
];

/// Loads all sprite sheets into `[basename: Rgba8Image]`.
/// Special case: `numbers.bmp` and `nums_ex.bmp` both populate the "numbers"
/// key (last write wins). Mirrors Webamp's CSS-cascade behavior where
/// DIGIT_N and DIGIT_N_EX both target `.digit-N`.
pub fn load_all_sheets(entries: &HashMap<String, Vec<u8>>) -> HashMap<String, Rgba8Image> {
    let mut images: HashMap<String, Rgba8Image> = HashMap::new();
    for name in SHEET_BASE_NAMES {
        if let Some(img) = load_image(name, entries) {
            images.insert((*name).to_string(), img);
        }
    }
    // nums_ex.bmp overwrites "numbers" if present (matches Webamp cascade order)
    if let Some(nums_ex) = load_image("nums_ex", entries) {
        images.insert("numbers".to_string(), nums_ex);
    }
    images
}

/// Full archive → sheets convenience wrapper.
pub fn sheets_from_wsz(
    data: &[u8],
) -> Result<HashMap<String, Rgba8Image>, crate::archive::ZipError> {
    let entries = extract_zip(data)?;
    Ok(load_all_sheets(&entries))
}
