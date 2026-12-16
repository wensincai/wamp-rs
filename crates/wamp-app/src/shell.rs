//! Desktop shell: installs a tray icon, OS media controls and runs the
//! winit/softbuffer event loop from `wamp-ui`.
//!
//! Platform integrations are best-effort: failures to attach media controls
//! or create a tray icon are logged and ignored, so the player still runs.
//! Application logic lives in `AppState` (device-independent, fully tested).

use crate::actions::ShellAction;
use crate::app::AppState;
use crate::cli::StartupOptions;
use crate::dialogs;
use crate::media::{MediaNotification, MediaSession};
use std::time::{Duration, Instant};
use wamp_audio::AudioEngine;
use wamp_playlist::PlaybackBackend;
use wamp_skin::{SkinModel, SkinParser};
use wamp_ui::interaction::{hit, hit_main, Hit};
use wamp_ui::viewport::{
    render_eq, render_main, render_playlist, render_visualizer, UiState, VisMode,
};
use wamp_ui::window::{run, DrawArgs, Panel, PanelRenderer, UiEvent};

/// Default skin embedded at compile time so the app is usable without an
/// external skin file; users can swap skins later via the Open dialog.
const DEFAULT_SKIN: &[u8] = include_bytes!("../../wamp-skin/testdata/base-2.91.wsz");

/// Active pointer drag (slider controls keep tracking until button release).
#[derive(Debug, Clone, Copy)]
enum Drag {
    Seek,
    Volume,
    Balance,
    /// 0 = preamp, 1..=10 = bands.
    EqSlider(usize),
}

/// Adapter implementing M5's `PanelRenderer` on top of M6's `AppState`.
pub struct AppRenderer {
    app: AppState<AudioEngine>,
    skin: SkinModel,
    drag: Option<Drag>,
    /// Highlighted playlist rows (empty = fall back to the playing row).
    selected_rows: Vec<usize>,
    last_click: Option<(usize, Instant)>,
    sort_mode: usize,
    /// Fullscreen oscilloscope window (double-click the small vis area).
    visualizer_open: bool,
    /// What the main window's 76×16 area shows by default.
    vis_mode: VisMode,
}

impl AppRenderer {
    pub fn new(app: AppState<AudioEngine>) -> Self {
        Self::from_skin_bytes(app, DEFAULT_SKIN)
    }

    /// Build a renderer from arbitrary `.wsz` bytes, falling back to a minimal
    /// palette-only model if the skin cannot be parsed.
    pub fn from_skin_bytes(app: AppState<AudioEngine>, bytes: &[u8]) -> Self {
        let skin = SkinParser::parse(bytes).unwrap_or_else(|e| {
            log::warn!("failed to parse skin: {}", e);
            SkinModel {
                images: Default::default(),
                viscolors: vec![
                    wamp_skin::Rgb8::new(0, 192, 0),
                    wamp_skin::Rgb8::new(224, 224, 0),
                ],
                playlist_style: Default::default(),
                main_window_region: None,
                eq_graph_line_colors: Vec::new(),
                eq_preamp_line_color: wamp_skin::Rgb8::new(0, 255, 0),
            }
        });
        Self {
            app,
            skin,
            drag: None,
            selected_rows: Vec::new(),
            last_click: None,
            sort_mode: 0,
            visualizer_open: false,
            vis_mode: VisMode::Waveform,
        }
    }

    pub fn app(&self) -> &AppState<AudioEngine> {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut AppState<AudioEngine> {
        &mut self.app
    }

    fn ui_state(&self) -> UiState {
        let snap = self.app.snapshot();
        let backend = self.app.playlist.backend();
        let track = self.app.playlist.current_track();
        let rows = self
            .app
            .playlist
            .filtered_tracks()
            .into_iter()
            .enumerate()
            .map(|(i, t)| (format!("{:02}", i + 1), t.display_title()))
            .collect();
        UiState {
            time_secs: snap.current_time.max(0.0) as u32,
            seek_fraction: if track.map(|t| t.duration).unwrap_or(0.0) > 0.0 {
                (snap.current_time / track.unwrap().duration) as f32
            } else {
                0.0
            },
            volume: snap.volume,
            balance: snap.balance,
            playing: snap.status == crate::media::PlaybackStatus::Playing,
            paused: snap.status == crate::media::PlaybackStatus::Paused,
            stereo: track.map(|t| t.is_stereo()).unwrap_or(true),
            bitrate: track.map(|t| t.bitrate).unwrap_or(0),
            sample_rate_khz: track.map(|t| t.sample_rate / 1000).unwrap_or(0),
            title: snap.track_title,
            shuffle: snap.shuffle,
            repeat: snap.repeat != wamp_playlist::manager::RepeatMode::Off,
            repeat_one: snap.repeat == wamp_playlist::manager::RepeatMode::Track,
            eq_enabled: snap.equalizer_on,
            eq_auto: self.app.eq_auto(),
            eq_bands: *self.app.eq_bands(),
            preamp: self.app.preamp(),
            spectrum: backend.spectrum_data(),
            waveform: backend.waveform_data(),
            vis_mode: self.vis_mode,
            track_rows: rows,
            selected_row: self.app.playlist.current_index.max(0) as usize,
            selected_rows: self.selected_rows.clone(),
            playlist_summary: format!(
                "{} / {}",
                self.app.playlist.tracks.len(),
                self.app.playlist.formatted_total_duration_compact()
            ),
        }
    }

    fn open_media_files(&mut self) {
        let Some(paths) = dialogs::pick_media_files() else {
            return;
        };
        if paths.is_empty() {
            return;
        }
        let was_empty = self.app.playlist.tracks.is_empty();
        let summary = self.app.load_paths(&paths);
        if was_empty
            && summary.added_tracks > 0
            && self.app.snapshot().status == crate::media::PlaybackStatus::Stopped
        {
            self.app.apply(ShellAction::Play);
        }
    }

    fn remove_selected(&mut self) {
        let mut indices = self.selected_rows.clone();
        if indices.is_empty() && self.app.playlist.current_index >= 0 {
            indices.push(self.app.playlist.current_index as usize);
        }
        indices.sort_unstable();
        indices.dedup();
        for i in indices.into_iter().rev() {
            if i < self.app.playlist.tracks.len() {
                self.app.playlist.remove_track(i);
            }
        }
        self.selected_rows.clear();
    }

    fn seek_to(&mut self, fraction: f32) {
        let track = match self.app.playlist.current_track() {
            Some(t) => t,
            None => return,
        };
        let pos = fraction.clamp(0.0, 1.0) as f64 * track.duration.max(0.0);
        self.app.playlist.backend_mut().seek(pos);
    }

    fn apply_eq_gain(&mut self, index: usize, gain: f32) {
        if index == 0 {
            self.app.set_preamp(gain);
        } else {
            self.app.set_eq_band(index - 1, gain);
        }
    }

    fn pointer_down(&mut self, panel: Panel, x: i32, y: i32) {
        let (w, h) = match panel {
            Panel::Main => (275, 116),
            Panel::Eq => (275, 116),
            Panel::Playlist | Panel::Visualizer => (275, 232),
        };
        let rows = self.app.playlist.filtered_tracks().len();
        let action = hit(panel, x, y, w, h, rows);
        match action {
            Hit::Prev => {
                self.app.apply(ShellAction::Previous);
            }
            Hit::Play => {
                self.app.apply(ShellAction::Play);
            }
            Hit::Pause => {
                self.app.apply(ShellAction::TogglePlayPause);
            }
            Hit::Stop => {
                self.app.apply(ShellAction::Stop);
            }
            Hit::Next => {
                self.app.apply(ShellAction::Next);
            }
            Hit::Eject | Hit::PlAddFile => self.open_media_files(),
            Hit::VisArea => {
                // Classic Winamp behaviour: a single click cycles the small
                // visualization between oscilloscope and spectrum bars.
                self.vis_mode = match self.vis_mode {
                    VisMode::Waveform => VisMode::Spectrum,
                    VisMode::Spectrum => VisMode::Waveform,
                };
            }
            Hit::Shuffle => self.app.shuffle(),
            Hit::Repeat => self.app.cycle_repeat(),
            Hit::EqToggle => self.app.toggle_eq_window(),
            Hit::PlaylistToggle => self.app.toggle_playlist_window(),
            Hit::Seek(f) => {
                self.drag = Some(Drag::Seek);
                self.seek_to(f);
            }
            Hit::Volume(v) => {
                self.drag = Some(Drag::Volume);
                self.app.set_volume(v);
            }
            Hit::Balance(b) => {
                self.drag = Some(Drag::Balance);
                self.app.set_balance(b);
            }
            Hit::EqOn => self.app.toggle_eq_enabled(),
            Hit::EqAuto => self.app.toggle_eq_auto(),
            Hit::EqPresets => {
                let name = self.app.cycle_eq_preset();
                log::info!("eq preset: {}", name);
            }
            Hit::EqSlider { index, gain } => {
                self.drag = Some(Drag::EqSlider(index));
                self.apply_eq_gain(index, gain);
            }
            Hit::PlRemoveSelected => self.remove_selected(),
            Hit::PlSelectAll => {
                self.selected_rows = (0..rows).collect();
            }
            Hit::PlMiscOpts => {
                // Cycle the playlist order: filename → title → path.
                self.sort_mode = (self.sort_mode + 1) % 3;
                match self.sort_mode {
                    0 => self.app.playlist.sort_by_filename(),
                    1 => self.app.playlist.sort_by_title(),
                    _ => self.app.playlist.sort_by_path(),
                }
                self.selected_rows.clear();
            }
            Hit::PlListOpts => {
                if let Some(path) = dialogs::pick_skin() {
                    match std::fs::read(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|b| SkinParser::parse(&b).map_err(|e| e.to_string()))
                    {
                        Ok(skin) => {
                            self.skin = skin;
                            log::info!("loaded skin {}", path.display());
                        }
                        Err(e) => log::warn!("failed to load skin {}: {}", path.display(), e),
                    }
                }
            }
            Hit::PlMiniPrev => {
                self.app.apply(ShellAction::Previous);
            }
            Hit::PlMiniPlay => {
                self.app.apply(ShellAction::Play);
            }
            Hit::PlMiniPause => {
                self.app.apply(ShellAction::TogglePlayPause);
            }
            Hit::PlMiniStop => {
                self.app.apply(ShellAction::Stop);
            }
            Hit::PlMiniNext => {
                self.app.apply(ShellAction::Next);
            }
            Hit::PlMiniEject => self.open_media_files(),
            Hit::PlRow(row) => {
                let now = Instant::now();
                let double = matches!(
                    self.last_click,
                    Some((r, t)) if r == row && now.duration_since(t) < Duration::from_millis(400)
                );
                if double {
                    self.app.playlist.play_track(row);
                    self.selected_rows.clear();
                    self.last_click = None;
                } else {
                    self.selected_rows = vec![row];
                    self.last_click = Some((row, now));
                }
            }
            Hit::None => {}
        }
    }

    fn pointer_move(&mut self, _panel: Panel, x: i32, y: i32) {
        match self.drag {
            Some(Drag::Seek) => {
                let f = ((x as f32 - 16.0 - 14.0) / (248.0 - 29.0)).clamp(0.0, 1.0);
                self.seek_to(f);
            }
            Some(Drag::Volume) => {
                let f = ((x as f32 - 107.0 - 7.0) / (68.0 - 14.0)).clamp(0.0, 1.0);
                self.app.set_volume(f);
            }
            Some(Drag::Balance) => {
                let f = ((x as f32 - 177.0 - 7.0) / (38.0 - 14.0)).clamp(0.0, 1.0);
                self.app.set_balance(f * 2.0 - 1.0);
            }
            Some(Drag::EqSlider(index)) => {
                let gain = wamp_ui::interaction::eq_gain_at(y);
                self.apply_eq_gain(index, gain);
            }
            None => {}
        }
    }
}

impl PanelRenderer for AppRenderer {
    fn draw(&mut self, args: DrawArgs<'_>) -> wamp_ui::Framebuffer {
        let st = self.ui_state();
        match args.panel {
            Panel::Main => render_main(&self.skin, &st, args.scale.max(1)),
            Panel::Eq => render_eq(&self.skin, &st, args.scale.max(1)),
            Panel::Playlist => {
                render_playlist(&self.skin, &st, args.width, args.height, args.scale.max(1))
            }
            Panel::Visualizer => {
                render_visualizer(&self.skin, &st, args.width, args.height, args.scale.max(1))
            }
        }
    }

    fn on_event(&mut self, event: &UiEvent) {
        match event {
            UiEvent::PointerDown { panel, x, y } => {
                if *panel == Panel::Visualizer {
                    // Any click on the fullscreen scope closes it.
                    self.visualizer_open = false;
                } else {
                    self.pointer_down(*panel, *x, *y);
                }
            }
            UiEvent::DoubleClick { panel, x, y } => match panel {
                Panel::Main => {
                    if hit_main(*x, *y) == Hit::VisArea {
                        self.visualizer_open = true;
                    }
                }
                Panel::Visualizer => self.visualizer_open = false,
                _ => {}
            },
            UiEvent::PointerMove { panel, x, y } => self.pointer_move(*panel, *x, *y),
            UiEvent::PointerUp { .. } => self.drag = None,
            UiEvent::Key('\u{1b}') => self.visualizer_open = false,
            UiEvent::Key(' ') => {
                self.app.apply(ShellAction::TogglePlayPause);
            }
            UiEvent::Key('v') | UiEvent::Key('V') => {
                self.visualizer_open = !self.visualizer_open;
            }
            UiEvent::Key(_) => {}
            UiEvent::PanelClosed(panel) => match panel {
                Panel::Eq => self.app.set_eq_window_visible(false),
                Panel::Playlist => self.app.set_playlist_window_visible(false),
                Panel::Visualizer => self.visualizer_open = false,
                Panel::Main => {}
            },
            UiEvent::Quit => {}
        }
    }

    fn panel_visible(&self, panel: Panel) -> bool {
        let (main, eq, playlist) = self.app.windows_visible();
        match panel {
            Panel::Main => main,
            Panel::Eq => eq,
            Panel::Playlist => playlist,
            Panel::Visualizer => self.visualizer_open,
        }
    }
}

/// Run the full application with defaults (embedded skin, empty playlist).
pub fn run_app() -> Result<(), winit::error::EventLoopError> {
    run_app_with(StartupOptions::default())
}

/// Run the application with parsed startup options: optional external skin
/// and files/folders enqueued before the first frame.
pub fn run_app_with(opts: StartupOptions) -> Result<(), winit::error::EventLoopError> {
    // Audio engine with real output device; headless fallback is inside the crate.
    let engine = AudioEngine::connect().unwrap_or_else(|e| {
        log::warn!("audio output unavailable ({}); running in silent mode", e);
        AudioEngine::headless(44_100, 2)
    });
    let mut app = AppState::new(engine);

    if !opts.files.is_empty() {
        let summary = app.load_paths(&opts.files);
        log::info!(
            "startup: {} tracks added ({} cue, {} playlists, {} missing, {} failed)",
            summary.added_tracks,
            summary.cue_sheets,
            summary.playlists,
            summary.missing_files,
            summary.failed
        );
        if opts.autoplay && !app.playlist.tracks.is_empty() {
            app.apply(ShellAction::Play);
        }
    }

    // Resolve the skin: explicit --skin file, else the embedded default.
    let skin_bytes: Vec<u8> = match &opts.skin {
        Some(path) => match std::fs::read(path) {
            Ok(bytes) => {
                log::info!("using skin {}", path.display());
                bytes
            }
            Err(e) => {
                log::warn!(
                    "cannot read skin {}: {}; using built-in skin",
                    path.display(),
                    e
                );
                DEFAULT_SKIN.to_vec()
            }
        },
        None => DEFAULT_SKIN.to_vec(),
    };

    let _media = install_media_controls();
    let _tray = install_tray();
    let renderer = AppRenderer::from_skin_bytes(app, &skin_bytes);
    run(renderer, 1)
}

/// Try to attach OS media controls. The channel facade always works even if
/// the native backend cannot attach (no HWND / DBus / headless).
fn install_media_controls() -> MediaSession {
    let session = MediaSession::new();
    #[cfg(target_os = "windows")]
    {
        // SMTC attachment requires an HWND from a live window. We defer that
        // to the window-ready hook; here we only set up the event channel.
        log::debug!("media control channel ready (SMTC attaches on window ready)");
    }
    session
}

/// Try to install a tray icon with a minimal context menu.
fn install_tray() -> Option<tray_icon::TrayIcon> {
    use tray_icon::{Icon, TrayIconBuilder};
    // 16×16 neutral gray icon generated in code (no external asset needed).
    let rgba = vec![0x60u8; 16 * 16 * 4];
    let icon = Icon::from_rgba(rgba, 16, 16).ok()?;
    match TrayIconBuilder::new()
        .with_tooltip("WAMP-rs")
        .with_icon(icon)
        .build()
    {
        Ok(t) => Some(t),
        Err(e) => {
            log::warn!("tray icon unavailable: {}", e);
            None
        }
    }
}

/// Drain all media notifications into shell actions (helper used by the loop).
pub fn apply_media_notifications(session: &MediaSession, app: &mut AppState<AudioEngine>) {
    for n in session.drain() {
        match n {
            MediaNotification::Action(a) => {
                app.apply(a);
            }
            MediaNotification::SetPosition(pos) => {
                app.playlist.backend_mut().seek(pos.as_secs_f64());
            }
            MediaNotification::SetVolume(v) => {
                app.set_volume(v);
            }
        }
    }
}

/// Translate a `ShellAction` to a human-readable label (useful for logs/UI).
pub fn action_label(a: &ShellAction) -> &'static str {
    match a {
        ShellAction::Play => "Play",
        ShellAction::Pause => "Pause",
        ShellAction::TogglePlayPause => "Play/Pause",
        ShellAction::Stop => "Stop",
        ShellAction::Next => "Next",
        ShellAction::Previous => "Previous",
        ShellAction::SeekForward => "Seek +10s",
        ShellAction::SeekBackward => "Seek -10s",
        ShellAction::VolumeUp => "Volume +",
        ShellAction::VolumeDown => "Volume -",
        ShellAction::ToggleMute => "Mute",
        ShellAction::ShowWindow => "Show",
        ShellAction::HideWindow => "Hide",
        ShellAction::ToggleEqualizer => "EQ",
        ShellAction::TogglePlaylist => "Playlist",
        ShellAction::OpenFiles => "Open files",
        ShellAction::Quit => "Quit",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_labels_are_non_empty() {
        let all = [
            ShellAction::Play,
            ShellAction::Next,
            ShellAction::ToggleMute,
            ShellAction::Quit,
        ];
        for a in all {
            assert!(!action_label(&a).is_empty());
        }
    }
}
