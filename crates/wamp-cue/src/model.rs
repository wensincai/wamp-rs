//! Data model for a parsed CUE sheet. Port of `Wamp/CueSheet/CueSheet.swift`.

/// A parsed CUE sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueSheet {
    pub title: Option<String>,
    pub performer: Option<String>,
    pub genre: Option<String>,
    pub date: Option<String>,
    pub files: Vec<CueFile>,
}

impl CueSheet {
    /// Convert CD-frame count (1/75 sec) to seconds.
    pub fn frames_to_seconds(frames: i64) -> f64 {
        frames as f64 / 75.0
    }
}

/// A `FILE` entry with the tracks declared under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueFile {
    pub path: String,
    /// Upper-cased format token (`WAVE`, `MP3`, …). May be empty.
    pub format: String,
    pub tracks: Vec<CueTrack>,
}

/// A `TRACK` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueTrack {
    pub number: i64,
    pub title: Option<String>,
    pub performer: Option<String>,
    /// 1/75-second units, as authored in `INDEX 01`.
    pub start_frames: i64,
}

/// Errors surfaced by CUE parsing. Mirrors `CueParseError` in Swift.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CueParseError {
    #[error("could not decode cue bytes in any supported encoding")]
    Encoding,
    #[error("line {line}: {reason}")]
    Malformed { line: usize, reason: String },
    #[error("cue sheet contains no tracks")]
    NoTracks,
}
