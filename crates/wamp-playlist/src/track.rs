//! Track model. Port of `Wamp/Models/Track.swift` (minus the AVFoundation
//! metadata probing, which becomes [`super::manager::MediaSource::load_track`]
//! and lands with the symphonia engine in M4).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// File extensions the player accepts.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "mp3", "aac", "m4a", "flac", "wav", "aiff", "aif", "ogg", "ape",
];

pub fn is_supported_extension(ext: &str) -> bool {
    SUPPORTED_EXTENSIONS.contains(&ext)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: Uuid,
    pub url: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub bitrate: u32,
    #[serde(default)]
    pub sample_rate: u32,
    #[serde(default = "default_channels")]
    pub channels: u32,
    /// For CUE-derived virtual tracks: start offset in the underlying audio
    /// file (seconds). `None` for whole-file tracks.
    #[serde(default, rename = "cueStart")]
    pub cue_start: Option<f64>,
    /// End offset (seconds, exclusive). `None` means play to EOF.
    #[serde(default, rename = "cueEnd")]
    pub cue_end: Option<f64>,
}

fn default_channels() -> u32 {
    2
}

impl Track {
    pub fn new(
        url: impl Into<PathBuf>,
        title: impl Into<String>,
        artist: impl Into<String>,
        album: impl Into<String>,
        duration: f64,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            url: url.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            duration,
            genre: String::new(),
            bitrate: 0,
            sample_rate: 0,
            channels: 2,
            cue_start: None,
            cue_end: None,
        }
    }

    /// Filename-stem fallback used when a file has no readable metadata.
    /// Port of `Track.fromURL`'s catch path (title = filename without
    /// extension, artist = "Unknown Artist").
    pub fn from_path(url: impl AsRef<Path>) -> Self {
        let url = url.as_ref();
        let stem = url
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        Self::new(url, stem, "Unknown Artist", "", 0.0)
    }

    pub fn is_cue_virtual(&self) -> bool {
        self.cue_start.is_some()
    }

    pub fn display_title(&self) -> String {
        if self.artist.is_empty() || self.artist == "Unknown Artist" {
            return self.title.clone();
        }
        format!("{} - {}", self.artist, self.title)
    }

    /// `M:SS` (zero-padded seconds).
    pub fn formatted_duration(&self) -> String {
        let total_seconds = self.duration as i64;
        let minutes = total_seconds / 60;
        let seconds = total_seconds % 60;
        format!("{}:{:02}", minutes, seconds)
    }

    pub fn is_stereo(&self) -> bool {
        self.channels >= 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_title_formats_artist_and_title() {
        let track = Track::new("/tmp/x.m4a", "Song", "Band", "", 0.0);
        assert_eq!(track.display_title(), "Band - Song");
    }

    #[test]
    fn display_title_without_artist_returns_title_only() {
        let track = Track::new("/tmp/x.m4a", "Song", "Unknown Artist", "", 0.0);
        assert_eq!(track.display_title(), "Song");
    }

    #[test]
    fn formatted_duration_minutes_and_seconds() {
        let track = Track::new("/tmp/x.m4a", "", "", "", 125.0);
        assert_eq!(track.formatted_duration(), "2:05");
    }

    #[test]
    fn is_cue_virtual_false_by_default() {
        let t = Track::new("/tmp/x.flac", "x", "", "", 1.0);
        assert_eq!(t.cue_start, None);
        assert_eq!(t.cue_end, None);
        assert!(!t.is_cue_virtual());
    }

    #[test]
    fn is_cue_virtual_true_when_cue_start_set() {
        let mut t = Track::new("/tmp/x.flac", "x", "", "", 30.0);
        t.cue_start = Some(10.0);
        t.cue_end = Some(40.0);
        assert!(t.is_cue_virtual());
    }

    #[test]
    fn codable_round_trip_preserves_cue_range() {
        let mut t = Track::new("/tmp/x.flac", "x", "", "", 30.0);
        t.cue_start = Some(10.5);
        t.cue_end = Some(40.25);
        let json = serde_json::to_string(&t).unwrap();
        let decoded: Track = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.cue_start, Some(10.5));
        assert_eq!(decoded.cue_end, Some(40.25));
        // camelCase keys match the Swift Codable field names
        assert!(json.contains("\"cueStart\":10.5"));
        assert!(json.contains("\"sampleRate\":0"));
    }

    #[test]
    fn from_path_uses_filename_stem() {
        let track = Track::from_path("/tmp/nonexistent.m4a");
        assert_eq!(track.title, "nonexistent");
        assert_eq!(track.duration, 0.0);
    }
}
