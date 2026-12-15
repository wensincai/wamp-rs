//! wamp-cue — CUE sheet parsing, encoding detection and virtual-track
//! resolution, ported from wamp (Swift) `Wamp/CueSheet/`.
//!
//! Module map:
//! - [`model`]     — `CueSheet` / `CueFile` / `CueTrack` + `CueParseError`
//! - [`decoder`]   — byte encoding detection chain (BOM → UTF-8 → statistics → CP1252)
//! - [`parser`]    — line-oriented state machine with line-number diagnostics
//! - [`resolver`]  — expand a parsed sheet into virtual tracks

pub mod decoder;
pub mod flac;
pub mod model;
pub mod parser;
pub mod resolver;

pub use flac::{extract_cue_sheet, FlacCueExtractorError};
pub use model::{CueFile, CueParseError, CueSheet, CueTrack};
pub use parser::CueSheetParser;
pub use resolver::{CueResolver, DurationSource, ResolveError, ResolvedTrack};
