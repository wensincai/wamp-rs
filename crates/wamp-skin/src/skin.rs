//! Skin assembly. Port of `Wamp/Skinning/SkinParser.swift` + `SkinModel.swift`.

use crate::archive;
use crate::color::Rgb8;
use crate::eqgraph;
use crate::image::{self, Rgba8Image};
use crate::region::{self, Point};
use crate::style::{self, PlaylistStyle};
use crate::viscolors;
use std::collections::HashMap;
use std::path::Path;

/// Assembled skin. Port of Swift `SkinModel` (CGImage → `Rgba8Image`).
#[derive(Debug, Clone)]
pub struct SkinModel {
    /// Sprite sheets keyed by lowercase basename (e.g. `"main"`, `"cbuttons"`).
    /// `numbers.bmp` and `nums_ex.bmp` both populate the `"numbers"` key
    /// (last write wins).
    pub images: HashMap<String, Rgba8Image>,

    /// 24 visualization colors. Defaults if viscolor.txt absent.
    pub viscolors: Vec<Rgb8>,

    /// Playlist colors and font. Defaults if pledit.txt absent.
    pub playlist_style: PlaylistStyle,

    /// Main window region — one or more polygons (Winamp top-down
    /// coordinates) whose union forms the mask. `None` if region.txt or its
    /// `[Normal]` section is absent.
    pub main_window_region: Option<Vec<Vec<Point>>>,

    /// 19 colors sampled from the eqmain.bmp vertical strip at x=115,
    /// y=294..312 (top = +12 dB, bottom = −12 dB). Empty if eqmain.bmp
    /// absent or fully transparent-keyed.
    pub eq_graph_line_colors: Vec<Rgb8>,

    /// Preamp line color (default green when unavailable).
    pub eq_preamp_line_color: Rgb8,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkinParserError {
    #[error("skin file is not a valid ZIP archive")]
    InvalidArchive,
    #[error("required skin file missing: {0}")]
    MissingRequiredFile(String),
}

pub struct SkinParser;

impl SkinParser {
    /// Parse a `.wsz` file from disk.
    pub fn parse_file(path: impl AsRef<Path>) -> Result<SkinModel, SkinParserError> {
        let data = std::fs::read(path).map_err(|_| SkinParserError::InvalidArchive)?;
        Self::parse(&data)
    }

    /// Parse a `.wsz` archive from bytes.
    pub fn parse(data: &[u8]) -> Result<SkinModel, SkinParserError> {
        let entries = archive::extract_zip(data).map_err(|_| SkinParserError::InvalidArchive)?;

        // main.bmp is the only required file
        if image::load_image("main", &entries).is_none() {
            return Err(SkinParserError::MissingRequiredFile("main.bmp".to_string()));
        }

        // All sprite sheets (with nums_ex unification)
        let images = image::load_all_sheets(&entries);

        // viscolor.txt
        let viscolors = skin_parse_text(&entries, "viscolor.txt")
            .map(|text| viscolors::parse_viscolors(&text))
            .unwrap_or_else(|| style::DEFAULT_VISCOLORS.to_vec());

        // pledit.txt
        let playlist_style = skin_parse_text(&entries, "pledit.txt")
            .map(|text| style::parse_pledit(&text))
            .unwrap_or_default();

        // region.txt — main window only
        let main_window_region = skin_parse_text(&entries, "region.txt")
            .and_then(|text| region::parse_main_window_region(&text));

        // eqmain.bmp graph line colors
        let (eq_graph_line_colors, eq_preamp_line_color) = match images.get("eqmain") {
            Some(eqmain) => {
                let parsed = eqgraph::parse_eq_graph_colors(eqmain);
                (parsed.lines, parsed.preamp)
            }
            None => (Vec::new(), Rgb8::new(0, 255, 0)),
        };

        Ok(SkinModel {
            images,
            viscolors,
            playlist_style,
            main_window_region,
            eq_graph_line_colors,
            eq_preamp_line_color,
        })
    }
}

/// Read a text entry, decoding UTF-8 first and windows-1252 as fallback
/// (Swift: `String(data:encoding:.utf8) ?? String(data:encoding:.windowsCP1252)`).
fn skin_parse_text(entries: &HashMap<String, Vec<u8>>, name: &str) -> Option<String> {
    let data = entries.get(name)?;
    if let Ok(s) = std::str::from_utf8(data) {
        return Some(s.to_string());
    }
    let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(data);
    Some(cow.into_owned())
}
