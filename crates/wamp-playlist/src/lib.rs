//! wamp-playlist — track model, M3U/PLS parsing, Jump-to-File search,
//! playlist manager and JSON persistence, ported from wamp (Swift)
//! `Wamp/Models/`.
//!
//! Module map:
//! - [`track`]   — `Track` model (serde-compatible with the Swift format)
//! - [`m3u`]     — M3U/M3U8/PLS parsing
//! - [`jump`]    — Jump-to-File ranked search
//! - [`manager`] — `PlaylistManager` state machine over a [`PlaybackBackend`]
//! - [`state`]   — `AppState` / `EQState` / `StateManager` persistence

pub mod jump;
pub mod m3u;
pub mod manager;
pub mod state;
pub mod track;

pub use m3u::{M3UEntry, M3UParseError, M3UParser};
pub use manager::{AddCueError, MediaSource, NoBackend, PlaybackBackend, PlaylistManager};
pub use state::{AppState, EQState, StateManager};
pub use track::Track;
