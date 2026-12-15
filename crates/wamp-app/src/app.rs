//! Device-independent application state machine.
//!
//! `AppState` owns a `PlaylistManager<B>` (M3) and translates `ShellAction`s
//! into playlist/engine operations. It is generic over the backend so tests
//! use a no-op backend while the real shell uses `AudioEngine` (M4).

use crate::actions::ShellAction;
use crate::media::{NowPlaying, PlaybackStatus};
use wamp_playlist::manager::{NoBackend, PlaybackBackend, PlaylistManager, RepeatMode};

/// Summary of what [`AppState::load_paths`] enqueued.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LoadSummary {
    /// Net number of tracks added to the playlist.
    pub added_tracks: usize,
    /// CUE sheets parsed successfully.
    pub cue_sheets: usize,
    /// M3U/M3U8 playlists imported.
    pub playlists: usize,
    /// Entries skipped because the referenced file did not exist.
    pub missing_files: usize,
    /// Skin files found (the shell applies these; the state machine ignores them).
    pub skins: Vec<std::path::PathBuf>,
    /// Paths that could not be loaded (unsupported or failed to parse).
    pub failed: usize,
}

/// Snapshot of state needed to drive the UI (M5) and OS surfaces (M6).
#[derive(Debug, Clone, PartialEq)]
pub struct AppStateSnapshot {
    pub status: PlaybackStatus,
    pub repeat: RepeatMode,
    pub shuffle: bool,
    pub volume: f32,
    pub balance: f32,
    pub muted: bool,
    pub equalizer_on: bool,
    pub track_title: String,
    pub current_time: f64,
}

/// The application core, independent of winit / tray / cpal handles.
pub struct AppState<B: PlaybackBackend> {
    pub playlist: PlaylistManager<B>,
    volume: f32,
    balance: f32,
    muted: bool,
    equalizer_on: bool,
    eq_auto: bool,
    eq_bands: [f32; 10],
    preamp: f32,
    eq_preset: usize,
    shuffle: bool,
    repeat: RepeatMode,
    windows_visible: (bool, bool, bool), // main, eq, playlist
}

/// Built-in EQ presets cycled by the EQ window's presets button.
const EQ_PRESETS: [(&str, [f32; 10]); 4] = [
    ("Flat", [0.0; 10]),
    ("Rock", [5.0, 4.0, 2.0, -1.0, -2.0, 1.0, 3.0, 4.0, 4.0, 3.0]),
    (
        "Pop",
        [-1.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -1.0, -1.0, -1.0],
    ),
    (
        "Classical",
        [4.0, 3.0, 2.0, 1.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0],
    ),
];

impl<B: PlaybackBackend> AppState<B> {
    pub fn new(backend: B) -> Self {
        Self {
            playlist: PlaylistManager::new(backend),
            volume: 0.75,
            balance: 0.0,
            muted: false,
            equalizer_on: true,
            eq_auto: false,
            eq_bands: [0.0; 10],
            preamp: 0.0,
            eq_preset: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
            windows_visible: (true, true, true),
        }
    }

    pub fn snapshot(&self) -> AppStateSnapshot {
        let status = match self.playlist.backend().play_state() {
            wamp_playlist::manager::PlayState::Stopped => PlaybackStatus::Stopped,
            wamp_playlist::manager::PlayState::Playing => PlaybackStatus::Playing,
            wamp_playlist::manager::PlayState::Paused => PlaybackStatus::Paused,
        };
        AppStateSnapshot {
            status,
            repeat: self.repeat,
            shuffle: self.shuffle,
            volume: self.volume,
            balance: self.balance,
            muted: self.muted,
            equalizer_on: self.equalizer_on,
            track_title: self
                .playlist
                .current_track()
                .map(|t| t.display_title())
                .unwrap_or_default(),
            current_time: self.playlist.backend().current_time(),
        }
    }

    pub fn now_playing(&self) -> NowPlaying {
        let track = self.playlist.current_track();
        NowPlaying {
            title: track.map(|t| t.display_title()).unwrap_or_default(),
            artist: track.map(|t| t.artist.clone()).unwrap_or_default(),
            album: track.map(|t| t.album.clone()).unwrap_or_default(),
            duration: track.map(|t| std::time::Duration::from_secs(t.duration.max(0.0) as u64)),
        }
    }

    /// Apply a shell action. Returns `true` if the action was handled.
    pub fn apply(&mut self, action: ShellAction) -> bool {
        match action {
            ShellAction::Play => {
                self.playlist.play(None);
                true
            }
            ShellAction::Pause => {
                self.playlist.backend_mut().pause();
                true
            }
            ShellAction::TogglePlayPause => {
                if self.playlist.backend().is_playing() {
                    self.playlist.backend_mut().pause();
                } else {
                    self.playlist.play(None);
                }
                true
            }
            ShellAction::Stop => {
                self.playlist.backend_mut().stop();
                true
            }
            ShellAction::Next => {
                self.playlist.play_next();
                true
            }
            ShellAction::Previous => {
                self.playlist.play_previous();
                true
            }
            ShellAction::SeekForward => {
                let t = self.playlist.backend().current_time() + 10.0;
                self.playlist.backend_mut().seek(t);
                true
            }
            ShellAction::SeekBackward => {
                let t = (self.playlist.backend().current_time() - 10.0).max(0.0);
                self.playlist.backend_mut().seek(t);
                true
            }
            ShellAction::VolumeUp => {
                self.set_volume(self.volume + 0.05);
                true
            }
            ShellAction::VolumeDown => {
                self.set_volume(self.volume - 0.05);
                true
            }
            ShellAction::ToggleMute => {
                self.muted = !self.muted;
                let muted = self.muted;
                self.playlist.backend_mut().set_muted(muted);
                true
            }
            ShellAction::ToggleEqualizer => {
                self.eq_preset = 0;
                self.set_eq_enabled(!self.equalizer_on);
                self.toggle_eq_window();
                true
            }
            ShellAction::TogglePlaylist => {
                self.toggle_playlist_window();
                true
            }
            ShellAction::ShowWindow => {
                self.windows_visible = (true, true, true);
                true
            }
            ShellAction::HideWindow => {
                self.windows_visible = (false, false, false);
                true
            }
            ShellAction::OpenFiles | ShellAction::Quit => false, // handled by the OS shell
        }
    }

    /// Enqueue files, CUE sheets, playlists and folders (startup args, open
    /// dialog, drag & drop) using the real decoder for metadata and durations.
    pub fn load_paths(&mut self, paths: &[std::path::PathBuf]) -> LoadSummary {
        use crate::dialogs::classify_paths;
        let c = classify_paths(paths);
        let src = wamp_audio::SymphoniaSource;
        let mut summary = LoadSummary {
            skins: c.skins.clone(),
            ..Default::default()
        };
        let before = self.playlist.tracks.len();

        for cue in &c.cue {
            match self.playlist.add_cue_sheet(&src, cue) {
                Ok(()) => summary.cue_sheets += 1,
                Err(e) => {
                    log::warn!("failed to load cue {}: {}", cue.display(), e);
                    summary.failed += 1;
                }
            }
        }

        for list in &c.playlists {
            let import = if self.playlist.tracks.is_empty() {
                self.playlist.load_m3u(&src, list)
            } else {
                match self.playlist.add_m3u(&src, list) {
                    Ok(s) => s,
                    Err(e) => {
                        log::warn!("failed to load playlist {}: {}", list.display(), e);
                        summary.failed += 1;
                        continue;
                    }
                }
            };
            summary.playlists += 1;
            summary.missing_files += import.missing;
        }

        for dir in &c.folders {
            self.playlist.add_folder(&src, dir);
        }

        if !c.audio.is_empty() {
            self.playlist.add_urls(&src, &c.audio);
        }

        summary.added_tracks = self.playlist.tracks.len().saturating_sub(before);
        let matched =
            c.audio.len() + c.cue.len() + c.playlists.len() + c.skins.len() + c.folders.len();
        summary.failed += paths.len().saturating_sub(matched);
        summary
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
        let volume = self.volume;
        self.playlist.backend_mut().set_volume(volume);
    }

    pub fn set_balance(&mut self, b: f32) {
        self.balance = b.clamp(-1.0, 1.0);
        let balance = self.balance;
        self.playlist.backend_mut().set_balance(balance);
    }

    pub fn set_eq_band(&mut self, band: usize, gain: f32) {
        if band < 10 {
            let g = gain.clamp(-12.0, 12.0);
            self.eq_bands[band] = g;
            self.playlist.backend_mut().set_eq_band(band, g);
        }
    }

    pub fn eq_bands(&self) -> &[f32; 10] {
        &self.eq_bands
    }

    pub fn preamp(&self) -> f32 {
        self.preamp
    }

    pub fn set_preamp(&mut self, gain: f32) {
        let g = gain.clamp(-12.0, 12.0);
        self.preamp = g;
        self.playlist.backend_mut().set_preamp(g);
    }

    pub fn eq_auto(&self) -> bool {
        self.eq_auto
    }

    pub fn toggle_eq_auto(&mut self) {
        self.eq_auto = !self.eq_auto;
    }

    pub fn set_eq_enabled(&mut self, enabled: bool) {
        self.equalizer_on = enabled;
        self.playlist.backend_mut().set_eq_enabled(enabled);
    }

    pub fn toggle_eq_enabled(&mut self) {
        self.set_eq_enabled(!self.equalizer_on);
    }

    /// Cycle Built-in presets: Flat → Rock → Pop → Classical → Flat.
    pub fn cycle_eq_preset(&mut self) -> &'static str {
        self.eq_preset = (self.eq_preset + 1) % EQ_PRESETS.len();
        let (name, gains) = EQ_PRESETS[self.eq_preset];
        self.eq_bands = gains;
        self.playlist
            .backend_mut()
            .set_eq_enabled(self.equalizer_on);
        for (i, g) in gains.iter().enumerate() {
            self.playlist.backend_mut().set_eq_band(i, *g);
        }
        name
    }

    /// Show/hide the EQ window (main window's EQ toggle button).
    pub fn toggle_eq_window(&mut self) {
        self.windows_visible.1 = !self.windows_visible.1;
    }

    /// Show/hide the playlist window.
    pub fn toggle_playlist_window(&mut self) {
        self.windows_visible.2 = !self.windows_visible.2;
    }

    pub fn set_eq_window_visible(&mut self, visible: bool) {
        self.windows_visible.1 = visible;
    }

    pub fn set_playlist_window_visible(&mut self, visible: bool) {
        self.windows_visible.2 = visible;
    }

    pub fn windows_visible(&self) -> (bool, bool, bool) {
        self.windows_visible
    }

    /// Cycle repeat mode Off → Track → Playlist → Off (Swift repeat button).
    pub fn cycle_repeat(&mut self) {
        let next = match self.repeat {
            RepeatMode::Off => RepeatMode::Track,
            RepeatMode::Track => RepeatMode::Playlist,
            RepeatMode::Playlist => RepeatMode::Off,
        };
        self.repeat = next;
        self.playlist.backend_mut().set_repeat_mode(next);
    }

    pub fn shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        self.playlist.shuffle_tracks();
    }
}

impl Default for AppState<NoBackend> {
    fn default() -> Self {
        Self::new(NoBackend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_snapshot_is_stopped() {
        let app = AppState::default();
        let s = app.snapshot();
        assert_eq!(s.status, PlaybackStatus::Stopped);
        assert_eq!(s.volume, 0.75);
        assert!(s.equalizer_on);
    }

    #[test]
    fn volume_actions_clamp() {
        let mut app = AppState::default();
        assert!(app.apply(ShellAction::VolumeUp));
        assert!((app.snapshot().volume - 0.80).abs() < 1e-6);
        for _ in 0..50 {
            app.apply(ShellAction::VolumeUp);
        }
        assert_eq!(app.snapshot().volume, 1.0);
        for _ in 0..50 {
            app.apply(ShellAction::VolumeDown);
        }
        assert_eq!(app.snapshot().volume, 0.0);
    }

    #[test]
    fn toggle_mute() {
        let mut app = AppState::default();
        app.apply(ShellAction::ToggleMute);
        assert!(app.snapshot().muted);
        app.apply(ShellAction::ToggleMute);
        assert!(!app.snapshot().muted);
    }

    fn write_wav(path: &std::path::Path, frames: usize, sr: u32) {
        let mut data = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let v = ((n % 8000) as i32 - 4000) as i16;
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sr.to_le_bytes());
        wav.extend_from_slice(&(sr * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &wav).unwrap();
    }

    #[test]
    fn load_paths_enqueues_cue_tracks_and_reports_unknown() {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("wamp-app-load-{}-{}", std::process::id(), n));
        let wav = dir.join("album.wav");
        write_wav(&wav, 44100 * 2, 44100);
        let cue = dir.join("album.cue");
        std::fs::write(
            &cue,
            "TITLE \"Load Test\"\nFILE \"album.wav\" WAVE\n\
             TRACK 01 AUDIO\n  TITLE \"One\"\n  INDEX 01 00:00:00\n\
             TRACK 02 AUDIO\n  TITLE \"Two\"\n  INDEX 01 00:01:00\n",
        )
        .unwrap();
        let junk = dir.join("readme.txt");
        std::fs::write(&junk, "not media").unwrap();

        let mut app = AppState::default();
        let summary = app.load_paths(&[cue, junk]);
        assert_eq!(summary.cue_sheets, 1);
        assert_eq!(summary.added_tracks, 2);
        assert_eq!(summary.failed, 1);
        assert_eq!(app.playlist.tracks.len(), 2);
        assert_eq!(app.playlist.tracks[0].title, "One");
        assert_eq!(app.playlist.tracks[1].title, "Two");
        assert_eq!(app.snapshot().track_title, "");
    }

    #[test]
    fn window_toggles() {
        let mut app = AppState::default();
        assert!(app.apply(ShellAction::ToggleEqualizer));
        assert_eq!(app.windows_visible(), (true, false, true));
        assert!(app.apply(ShellAction::TogglePlaylist));
        assert_eq!(app.windows_visible(), (true, false, false));
        app.apply(ShellAction::ShowWindow);
        assert_eq!(app.windows_visible(), (true, true, true));
    }

    #[test]
    fn cycle_repeat_wraps() {
        let mut app = AppState::default();
        assert_eq!(app.snapshot().repeat, RepeatMode::Off);
        app.cycle_repeat();
        assert_eq!(app.snapshot().repeat, RepeatMode::Track);
        app.cycle_repeat();
        assert_eq!(app.snapshot().repeat, RepeatMode::Playlist);
        app.cycle_repeat();
        assert_eq!(app.snapshot().repeat, RepeatMode::Off);
    }

    #[test]
    fn eq_band_clamps() {
        let mut app = AppState::default();
        app.set_eq_band(3, 99.0);
        assert_eq!(app.eq_bands()[3], 12.0);
        app.set_eq_band(3, -99.0);
        assert_eq!(app.eq_bands()[3], -12.0);
        app.set_eq_band(99, 5.0); // out of range ignored
    }

    #[test]
    fn open_and_quit_delegate_to_shell() {
        let mut app = AppState::default();
        assert!(!app.apply(ShellAction::OpenFiles));
        assert!(!app.apply(ShellAction::Quit));
    }
}
