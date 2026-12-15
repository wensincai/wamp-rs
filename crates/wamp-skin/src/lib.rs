//! wamp-skin — Winamp 2.x classic skin (`.wsz`) engine, ported from wamp
//! (Swift) `Wamp/Skinning/`.
//!
//! Coordinate convention: all sprite rects and sampled pixels use Winamp's
//! top-down Y (row 0 = image top). The renderer (wamp-ui) works top-down too,
//! so no Y-flip is performed anywhere in this crate — unlike the Swift code,
//! which flipped for AppKit's bottom-up CG coordinates.
//!
//! Module map:
//! - [`archive`]  — zip extraction with zip-bomb caps
//! - [`image`]    — BMP/PNG decode into RGBA8 buffers, sheet loading, nums_ex cascade
//! - [`sprites`]  — sprite coordinate catalog (ported from Webamp)
//! - [`ini`]      — generic INI parser
//! - [`style`]    — playlist style (pledit.txt) + default viscolor palette
//! - [`viscolors`]— viscolor.txt palette parser
//! - [`region`]   — region.txt main-window mask polygons
//! - [`eqgraph`]  — EQ curve colors sampled from eqmain.bmp
//! - [`skin`]     — orchestration: [`SkinParser`] → [`SkinModel`]

pub mod archive;
pub mod color;
pub mod eqgraph;
pub mod image;
pub mod ini;
pub mod region;
pub mod skin;
pub mod sprites;
pub mod style;
pub mod viscolors;

pub use color::Rgb8;
pub use skin::{SkinModel, SkinParser, SkinParserError};
pub use sprites::{SpriteInfo, SpriteKey, SpriteRect};
pub use style::PlaylistStyle;
