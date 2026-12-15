//! EQ response-curve colors sampled from eqmain.bmp. Port of
//! `Wamp/Skinning/EqGraphColorsParser.swift`, minus the CGContext round-trip:
//! [`Rgba8Image`] is already top-down RGBA, so pixels are read directly.
//!
//! Sampling positions (matching Webamp's sprite definitions):
//! - `EQ_GRAPH_LINE_COLORS` — x=115, y=294..312 (vertical strip to the right
//!   of the graph; top row = +12 dB, bottom row = −12 dB)
//! - `EQ_PREAMP_LINE` — x=0, y=314

use crate::color::Rgb8;
use crate::image::Rgba8Image;

/// Samples 19 line colors and 1 preamp color from eqmain.bmp.
///
/// Returns `([], green)` when the sheet is too short for y=312. Preamp falls
/// back to green when y=314 is not present. If every sampled line pixel is
/// Winamp's transparency key `#FF00FF`, `lines` is returned empty so the view
/// falls back to its built-in hue gradient.
pub fn parse_eq_graph_colors(eqmain: &Rgba8Image) -> EqGraphColors {
    let fallback_preamp = Rgb8::new(0, 255, 0);
    if eqmain.height <= 312 || eqmain.width <= 115 {
        return EqGraphColors {
            lines: Vec::new(),
            preamp: fallback_preamp,
        };
    }

    let raw_lines: Vec<Rgb8> = (0..19).map(|i| eqmain.rgb_at(115, 294 + i)).collect();
    let lines = if raw_lines.iter().all(|px| px.is_transparency_key()) {
        Vec::new()
    } else {
        raw_lines
    };

    let preamp = if eqmain.height > 314 {
        let raw = eqmain.rgb_at(0, 314);
        if raw.is_transparency_key() {
            fallback_preamp
        } else {
            raw
        }
    } else {
        fallback_preamp
    };

    EqGraphColors { lines, preamp }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqGraphColors {
    /// 19 colors, top = +12 dB, bottom = −12 dB. Empty when unavailable.
    pub lines: Vec<Rgb8>,
    /// Preamp line color.
    pub preamp: Rgb8,
}
