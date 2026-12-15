//! Playlist colors and font. Port of `PlaylistStyle` in
//! `Wamp/Skinning/SkinModel.swift` and `PlaylistStyleParser.swift`.

use crate::color::Rgb8;
use crate::ini;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistStyle {
    pub normal: Rgb8,
    pub current: Rgb8,
    pub normal_bg: Rgb8,
    pub selected_bg: Rgb8,
    pub font: String,
}

impl Default for PlaylistStyle {
    fn default() -> Self {
        Self {
            normal: Rgb8::new(0, 255, 0),
            current: Rgb8::new(255, 255, 255),
            normal_bg: Rgb8::new(0, 0, 0),
            selected_bg: Rgb8::new(0, 0, 255),
            font: "Arial".to_string(),
        }
    }
}

/// Parses the `[Text]` section of `pledit.txt`.
pub fn parse_pledit(text: &str) -> PlaylistStyle {
    let ini = ini::parse(text);
    let Some(section) = ini.get("text") else {
        return PlaylistStyle::default();
    };
    let d = PlaylistStyle::default();
    PlaylistStyle {
        normal: section
            .get("normal")
            .and_then(|v| Rgb8::parse_hex(v))
            .unwrap_or(d.normal),
        current: section
            .get("current")
            .and_then(|v| Rgb8::parse_hex(v))
            .unwrap_or(d.current),
        normal_bg: section
            .get("normalbg")
            .and_then(|v| Rgb8::parse_hex(v))
            .unwrap_or(d.normal_bg),
        selected_bg: section
            .get("selectedbg")
            .and_then(|v| Rgb8::parse_hex(v))
            .unwrap_or(d.selected_bg),
        font: section.get("font").cloned().unwrap_or(d.font),
    }
}

/// Default Winamp visualization colors (24 entries from Webamp baseSkin.json).
pub const DEFAULT_VISCOLORS: [Rgb8; 24] = [
    Rgb8::new(0, 0, 0),
    Rgb8::new(24, 33, 41),
    Rgb8::new(239, 49, 16),
    Rgb8::new(206, 41, 16),
    Rgb8::new(214, 90, 0),
    Rgb8::new(214, 102, 0),
    Rgb8::new(214, 115, 0),
    Rgb8::new(198, 123, 8),
    Rgb8::new(222, 165, 24),
    Rgb8::new(214, 181, 33),
    Rgb8::new(189, 222, 41),
    Rgb8::new(148, 222, 33),
    Rgb8::new(41, 206, 16),
    Rgb8::new(50, 190, 16),
    Rgb8::new(57, 181, 16),
    Rgb8::new(49, 156, 8),
    Rgb8::new(41, 148, 0),
    Rgb8::new(24, 132, 8),
    Rgb8::new(255, 255, 255),
    Rgb8::new(214, 214, 222),
    Rgb8::new(181, 189, 189),
    Rgb8::new(160, 170, 175),
    Rgb8::new(148, 156, 165),
    Rgb8::new(150, 150, 150),
];
