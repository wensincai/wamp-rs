//! Expand a parsed CUE sheet into virtual tracks. Port of
//! `Wamp/CueSheet/CueResolver.swift`.
//!
//! Audio duration probing is abstracted behind [`DurationSource`] so this crate
//! stays free of decoder dependencies; the symphonia-based implementation
//! lands in `wamp-audio` (M4).

use crate::model::CueSheet;
use std::path::{Path, PathBuf};

/// Errors from resolving a cue sheet into tracks.
#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    #[error("audio file missing: {0}")]
    AudioFileMissing(PathBuf),
    #[error("audio file unreadable: {0}")]
    AudioFileUnreadable(PathBuf),
}

/// A source of total-duration information for audio files.
/// Implemented by the audio engine; tests provide a stub.
pub trait DurationSource {
    /// Total duration of the audio file in seconds, or an error when the
    /// file cannot be probed.
    fn duration_secs(&self, path: &Path) -> Result<f64, ResolveError>;
}

/// One virtual track: a time segment of a concrete audio file.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTrack {
    pub url: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Duration in seconds (clamped at ≥ 0).
    pub duration: f64,
    pub genre: String,
    /// Segment start in seconds (0 for whole-file playback).
    pub cue_start: f64,
    /// Segment end in seconds; `None` = play to EOF.
    pub cue_end: Option<f64>,
}

pub struct CueResolver;

impl CueResolver {
    /// Resolve a parsed CUE sheet into one track per CUE-track entry.
    ///
    /// - The audio file referenced by each FILE entry must exist relative to
    ///   `cue_dir`.
    /// - The end of track N is the start of track N+1, or EOF for the last
    ///   track in a FILE.
    /// - Cues ripped elsewhere often carry absolute (or Windows-style) FILE
    ///   paths while the audio sits right next to the `.cue` — retried with
    ///   just the basename, like Winamp/foobar do.
    pub fn resolve_tracks<S: DurationSource + ?Sized>(
        cue: &CueSheet,
        cue_dir: &Path,
        source: &S,
    ) -> Result<Vec<ResolvedTrack>, ResolveError> {
        let mut resolved: Vec<ResolvedTrack> = Vec::new();
        for file_entry in &cue.files {
            let mut audio_path = cue_dir.join(&file_entry.path);
            if !audio_path.is_file() {
                let basename = file_entry.path.rsplit(['/', '\\']).next().unwrap_or("");
                if !basename.is_empty() {
                    audio_path = cue_dir.join(basename);
                }
                if !audio_path.is_file() {
                    return Err(ResolveError::AudioFileMissing(audio_path));
                }
            }

            let total_duration = source.duration_secs(&audio_path)?;

            for (i, t) in file_entry.tracks.iter().enumerate() {
                let start = CueSheet::frames_to_seconds(t.start_frames);
                let end = if i + 1 < file_entry.tracks.len() {
                    Some(CueSheet::frames_to_seconds(
                        file_entry.tracks[i + 1].start_frames,
                    ))
                } else {
                    None // play to EOF
                };
                let track_duration = end.unwrap_or(total_duration) - start;
                let title = t
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("Track {}", t.number));
                let artist = t
                    .performer
                    .clone()
                    .or_else(|| cue.performer.clone())
                    .unwrap_or_else(|| "Unknown Artist".to_string());
                let album = cue.title.clone().unwrap_or_default();
                resolved.push(ResolvedTrack {
                    url: audio_path.clone(),
                    title,
                    artist,
                    album,
                    duration: track_duration.max(0.0),
                    genre: cue.genre.clone().unwrap_or_default(),
                    cue_start: start,
                    cue_end: end,
                });
            }
        }
        Ok(resolved)
    }
}
