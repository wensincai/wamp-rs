//! OS media-control integration via `souvlaki` (SMTC on Windows,
//! MPRIS on Linux, Now Playing on macOS).
//!
//! The session is optional: if the OS refuses to attach (no window handle,
//! headless CI, missing DBus), construction fails softly and the app keeps
//! running without media-key support.

use crate::actions::{map_media_event, ShellAction};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

/// Metadata pushed to the OS "now playing" surface.
#[derive(Debug, Clone, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<Duration>,
}

/// A received media-control notification, decoupled from OS enums.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaNotification {
    Action(ShellAction),
    SetPosition(Duration),
    SetVolume(f32),
}

/// Converts a souvlaki event to our notification type. Kept as a free function
/// so it compiles and is testable even on targets without media controls.
pub fn translate_event(
    debug_name: &str,
    position: Option<Duration>,
    volume: Option<f32>,
) -> Option<MediaNotification> {
    if debug_name == "SetPosition" {
        return Some(MediaNotification::SetPosition(position.unwrap_or_default()));
    }
    if debug_name == "SetVolume" {
        return Some(MediaNotification::SetVolume(volume.unwrap_or(0.5)));
    }
    map_media_event(debug_name).map(MediaNotification::Action)
}

/// A channel-based media session facade. The platform glue pushes decoded
/// notifications into `tx`; the app polls `try_recv` on `rx` in its loop.
pub struct MediaSession {
    tx: Sender<MediaNotification>,
    rx: Receiver<MediaNotification>,
}

impl Default for MediaSession {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaSession {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx }
    }

    pub fn sender(&self) -> Sender<MediaNotification> {
        self.tx.clone()
    }

    pub fn try_recv(&self) -> Option<MediaNotification> {
        self.rx.try_recv().ok()
    }

    pub fn drain(&self) -> Vec<MediaNotification> {
        let mut out = Vec::new();
        while let Ok(n) = self.rx.try_recv() {
            out.push(n);
        }
        out
    }
}

/// Describe playback state in a platform-neutral way for OS status updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackStatus {
    Stopped,
    Paused,
    Playing,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_media_keys() {
        assert_eq!(
            translate_event("Play", None, None),
            Some(MediaNotification::Action(ShellAction::Play))
        );
        assert_eq!(
            translate_event("Toggle", None, None),
            Some(MediaNotification::Action(ShellAction::TogglePlayPause))
        );
    }

    #[test]
    fn translates_position_and_volume() {
        let d = Duration::from_secs(42);
        assert_eq!(
            translate_event("SetPosition", Some(d), None),
            Some(MediaNotification::SetPosition(d))
        );
        assert_eq!(
            translate_event("SetVolume", None, Some(0.7)),
            Some(MediaNotification::SetVolume(0.7))
        );
    }

    #[test]
    fn unknown_event_is_none() {
        assert_eq!(translate_event("Shuffle", None, None), None);
    }

    #[test]
    fn session_drain() {
        let s = MediaSession::new();
        let tx = s.sender();
        tx.send(MediaNotification::Action(ShellAction::Next))
            .unwrap();
        tx.send(MediaNotification::Action(ShellAction::Pause))
            .unwrap();
        let all = s.drain();
        assert_eq!(all.len(), 2);
        assert!(s.drain().is_empty());
    }
}
