//! Error types for the audio crate.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("io error at {0}: {1}")]
    Io(PathBuf, #[source] std::io::Error),
    #[error("could not probe audio format: {0}")]
    Probe(String),
    #[error("no audio track found in {0}")]
    NoAudioTrack(PathBuf),
    #[error("decoder error: {0}")]
    Decode(String),
    #[error("no audio output device available")]
    NoOutputDevice,
    #[error("audio stream error: {0}")]
    Stream(String),
    #[error("invalid segment bounds: {0}")]
    InvalidSegment(String),
}
