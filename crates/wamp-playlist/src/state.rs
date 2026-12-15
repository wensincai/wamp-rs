//! JSON persistence. Port of `Wamp/Models/StateManager.swift` + `AppState`.
//!
//! Field names use camelCase to match the Swift `Codable` keys, so state
//! files written by the original wamp keep working.

use crate::track::Track;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppState {
    pub volume: f32,
    pub balance: f32,
    /// `RepeatMode` raw value (0=off, 1=track, 2=playlist).
    pub repeat_mode: i32,
    pub eq_enabled: bool,
    pub show_equalizer: bool,
    pub show_playlist: bool,
    pub window_x: f64,
    pub window_y: f64,
    pub always_on_top: bool,
    /// Start playback when files are opened from Finder/Dock or Open File.
    pub auto_play: bool,
    pub last_track_index: isize,
    pub last_playback_position: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_path: Option<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            volume: 0.75,
            balance: 0.0,
            repeat_mode: 0,
            eq_enabled: true,
            show_equalizer: true,
            show_playlist: true,
            window_x: 100.0,
            window_y: 100.0,
            always_on_top: false,
            auto_play: true,
            last_track_index: -1,
            last_playback_position: 0.0,
            skin_path: None,
        }
    }
}

/// Missing keys fall back to defaults instead of failing the whole decode,
/// so a state.json written before a field existed keeps everything else
/// (`#[serde(default)]` on the struct + `Default` impl above).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EQState {
    pub bands: Vec<f32>,
    pub preamp_gain: f32,
    pub preset_name: String,
    pub auto_mode: bool,
}

impl Default for EQState {
    fn default() -> Self {
        Self {
            bands: vec![0.0; 10],
            preamp_gain: 0.0,
            preset_name: "Flat".to_string(),
            auto_mode: false,
        }
    }
}

/// Snapshot of the engine/playlist state written by a debounced
/// `save_state` call (port of `saveState(audioEngine:playlistManager:)`).
#[derive(Debug, Clone, Copy)]
pub struct PlaybackSnapshot {
    pub volume: f32,
    pub balance: f32,
    pub repeat_mode: i32,
    pub eq_enabled: bool,
    pub last_track_index: isize,
    pub last_playback_position: f64,
}

pub struct StateManager {
    app_support_dir: PathBuf,
}

impl StateManager {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        let dir = directory.into();
        let _ = std::fs::create_dir_all(&dir);
        Self {
            app_support_dir: dir,
        }
    }

    pub fn default_directory() -> PathBuf {
        // Cross-platform equivalent of ~/Library/Application Support/Wamp:
        // use the OS config dir. Falls back to ./.wamp when HOME is unset.
        if let Some(dir) = dirs_config_dir() {
            return dir.join("Wamp");
        }
        PathBuf::from(".wamp")
    }

    pub fn playlists_directory(&self) -> PathBuf {
        let dir = self.app_support_dir.join("playlists");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    // MARK: - Save

    /// Debounced-save semantics: start from the persisted state so fields
    /// managed elsewhere (skinPath, window position, panel visibility)
    /// survive.
    pub fn save_state(&self, snapshot: PlaybackSnapshot) {
        let mut state = self.load_app_state();
        state.volume = snapshot.volume;
        state.balance = snapshot.balance;
        state.repeat_mode = snapshot.repeat_mode;
        state.eq_enabled = snapshot.eq_enabled;
        state.last_track_index = snapshot.last_track_index;
        state.last_playback_position = snapshot.last_playback_position;
        self.write_json("state.json", &state);
    }

    pub fn save_app_state(&self, state: &AppState) {
        self.write_json("state.json", state);
    }

    pub fn save_eq_state(&self, state: &EQState) {
        self.write_json("equalizer.json", state);
    }

    pub fn save_playlist(&self, tracks: &[Track]) {
        self.write_json("playlist.json", &tracks);
    }

    // MARK: - Load

    pub fn load_app_state(&self) -> AppState {
        self.read_json("state.json").unwrap_or_default()
    }

    pub fn load_eq_state(&self) -> EQState {
        self.read_json("equalizer.json").unwrap_or_default()
    }

    pub fn load_saved_playlist(&self) -> Vec<Track> {
        self.read_json("playlist.json").unwrap_or_default()
    }

    // MARK: - Private I/O

    fn write_json<T: Serialize>(&self, filename: &str, value: &T) {
        let url = self.app_support_dir.join(filename);
        if let Ok(data) = serde_json::to_vec_pretty(value) {
            let tmp = url.with_extension("json.tmp");
            if std::fs::write(&tmp, &data).is_ok() {
                let _ = std::fs::rename(&tmp, url);
            }
        }
    }

    fn read_json<T: for<'de> Deserialize<'de>>(&self, filename: &str) -> Option<T> {
        let url = self.app_support_dir.join(filename);
        let data = std::fs::read(url).ok()?;
        serde_json::from_slice(&data).ok()
    }
}

fn dirs_config_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| Path::new(&h).join("Library/Application Support"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".config")))
    }
}
