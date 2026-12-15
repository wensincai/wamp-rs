//! Playlist manager. Port of `Wamp/Models/PlaylistManager.swift`.
//!
//! The Swift version drives `AVAudioEngine` directly and receives
//! `.trackDidFinish` via NotificationCenter. Here the engine surface is the
//! [`PlaybackBackend`] trait (implemented by the symphonia engine in M4 and
//! by test stubs now), and track-finish events arrive as explicit
//! [`PlaylistManager::on_track_did_finish`] calls.
//!
//! Metadata probing is the [`MediaSource`] trait; file/cue parsing uses the
//! `wamp-cue` crate.

use crate::m3u::{M3UEntry, M3UParser};
use crate::track::{is_supported_extension, Track};
use std::path::{Path, PathBuf};
use wamp_cue::{CueResolver, CueSheetParser, DurationSource, ResolveError};

/// Playback state. Port of Swift `PlayState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

/// Repeat mode. Port of Swift `RepeatMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepeatMode {
    #[default]
    Off,
    Track,
    Playlist,
}

/// The engine operations the playlist manager needs. Implemented by
/// `wamp-audio`'s engine (M4); test stubs implement it too.
pub trait PlaybackBackend {
    fn play_state(&self) -> PlayState;
    fn is_playing(&self) -> bool;
    fn repeat_mode(&self) -> RepeatMode;
    /// Change the repeat mode. Backends that do not model it can ignore this
    /// (the default keeps the mode unchanged); real engines override it.
    fn set_repeat_mode(&mut self, _mode: RepeatMode) {}
    fn current_time(&self) -> f64;
    /// Stop playback and release the current file.
    fn stop(&mut self);
    /// Pause. Pausing a stopped engine is a no-op.
    fn pause(&mut self);
    /// Resume a paused engine.
    fn resume(&mut self);
    fn seek(&mut self, position: f64);
    /// Load a file (or a CUE segment) and start playing.
    fn load_and_play(&mut self, url: &Path, start: Option<f64>, end: Option<f64>);
    /// Queue a follow-up segment for sample-accurate gapless handoff.
    /// Returns whether the segment was accepted.
    fn chain_next_segment(&mut self, url: &Path, start: f64, end: Option<f64>) -> bool;
    /// Output volume (0..=1). Backends without gain control can ignore it.
    fn set_volume(&mut self, _volume: f32) {}
    /// Stereo balance (-1..=1).
    fn set_balance(&mut self, _balance: f32) {}
    /// Mute / unmute output.
    fn set_muted(&mut self, _muted: bool) {}
    /// Enable or bypass the equalizer.
    fn set_eq_enabled(&mut self, _enabled: bool) {}
    /// Set one EQ band (0..10) in dB.
    fn set_eq_band(&mut self, _band: usize, _gain: f32) {}
    /// Set the EQ preamp in dB.
    fn set_preamp(&mut self, _gain: f32) {}
}

/// A no-op backend: everything stopped, nothing plays. Used when the manager
/// is constructed without an engine (and by the pure-logic tests).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoBackend;

impl PlaybackBackend for NoBackend {
    fn play_state(&self) -> PlayState {
        PlayState::Stopped
    }
    fn is_playing(&self) -> bool {
        false
    }
    fn repeat_mode(&self) -> RepeatMode {
        RepeatMode::Off
    }
    fn current_time(&self) -> f64 {
        0.0
    }
    fn stop(&mut self) {}
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn seek(&mut self, _position: f64) {}
    fn load_and_play(&mut self, _url: &Path, _start: Option<f64>, _end: Option<f64>) {}
    fn chain_next_segment(&mut self, _url: &Path, _start: f64, _end: Option<f64>) -> bool {
        false
    }
}

/// Source for track metadata and durations. The symphonia engine (M4)
/// implements this; tests provide stubs. Subsumes `wamp_cue::DurationSource`
/// for CUE resolution.
pub trait MediaSource: DurationSource {
    /// Probe a local audio file into a Track (tags, duration, format).
    /// Falls back to filename-based fields when the file is unreadable.
    fn load_track(&self, url: &Path) -> Track;
}

/// What to do after an open batch appended tracks. Port of `OpenResponse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenResponse {
    Play,
    MakeCurrent,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct M3UImportSummary {
    pub imported: usize,
    pub missing: usize,
}

/// Error from `add_cue_sheet`: the cue itself is malformed, or its audio
/// file is missing/unreadable.
#[derive(Debug, thiserror::Error)]
pub enum AddCueError {
    #[error(transparent)]
    Parse(#[from] wamp_cue::CueParseError),
    #[error(transparent)]
    Resolve(#[from] ResolveError),
}

/// Playlist state machine. Port of Swift `PlaylistManager`.
pub struct PlaylistManager<B: PlaybackBackend = NoBackend> {
    pub tracks: Vec<Track>,
    pub current_index: isize,
    pub search_query: String,
    backend: B,
    /// Start playing files as they're opened (Finder/Dock, Open File, or a
    /// drop into an empty playlist). Persisted in AppState.
    pub auto_play: bool,
}

impl<B: PlaybackBackend> PlaylistManager<B> {
    pub fn new(backend: B) -> Self {
        Self {
            tracks: Vec::new(),
            current_index: -1,
            search_query: String::new(),
            backend,
            auto_play: true,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn current_track(&self) -> Option<&Track> {
        if self.current_index >= 0 {
            let idx = self.current_index as usize;
            if idx < self.tracks.len() {
                return Some(&self.tracks[idx]);
            }
        }
        None
    }

    pub fn filtered_tracks(&self) -> Vec<&Track> {
        if self.search_query.is_empty() {
            return self.tracks.iter().collect();
        }
        let query = self.search_query.to_lowercase();
        self.tracks
            .iter()
            .filter(|t| {
                t.title.to_lowercase().contains(&query) || t.artist.to_lowercase().contains(&query)
            })
            .collect()
    }

    pub fn total_duration(&self) -> f64 {
        self.tracks.iter().map(|t| t.duration).sum()
    }

    /// `H:MM:SS` (or `M:SS` under an hour).
    pub fn formatted_total_duration(&self) -> String {
        let total = self.total_duration() as i64;
        let hours = total / 3600;
        let minutes = (total % 3600) / 60;
        let seconds = total % 60;
        if hours > 0 {
            format!("{}:{:02}:{:02}", hours, minutes, seconds)
        } else {
            format!("{}:{:02}", minutes, seconds)
        }
    }

    /// `H:MM` (or `MM` if under an hour). Used in the playlist footer LCD.
    pub fn formatted_total_duration_compact(&self) -> String {
        let total = self.total_duration() as i64;
        let hours = total / 3600;
        let minutes = (total % 3600) / 60;
        if hours > 0 {
            format!("{}:{:02}", hours, minutes)
        } else {
            format!("{}", minutes)
        }
    }

    // MARK: - Track Management

    pub fn add_tracks(&mut self, new_tracks: Vec<Track>) {
        self.tracks.extend(new_tracks);
    }

    /// Add files, expanding FLACs with sibling/embedded CUE sheets into
    /// virtual tracks in place (port of `addURLs`). Synchronous in Rust —
    /// the caller runs it on the loading thread.
    pub fn add_urls(&mut self, source: &dyn MediaSource, urls: &[PathBuf]) {
        let mut new_tracks: Vec<Track> = Vec::new();
        for url in urls {
            let ext = url
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_default();
            if !is_supported_extension(&ext) {
                continue;
            }

            // FLAC and APE album rips are commonly distributed as a single
            // image plus a sibling `.cue`.
            if ext == "flac" || ext == "ape" {
                // External sibling .cue wins — it's the more explicit user
                // action. Resolve into the local batch (not straight into
                // `tracks`) so a mixed batch keeps its input order.
                let mut sibling_cue = url.clone();
                sibling_cue.set_extension("cue");
                if sibling_cue.is_file() {
                    if let Some(resolved) = resolve_cue(&sibling_cue, source) {
                        new_tracks.extend(resolved);
                        continue;
                    }
                }
                // Embedded CUESHEET (FLAC only).
                if ext == "flac" {
                    if let Ok(Some(cue_text)) = wamp_cue::extract_cue_sheet(url) {
                        if let Ok(sheet) = CueSheetParser::parse(cue_text.as_bytes()) {
                            if let Ok(resolved) = CueResolver::resolve_tracks(
                                &sheet,
                                url.parent().unwrap_or(Path::new(".")),
                                source,
                            ) {
                                new_tracks.extend(resolved.into_iter().map(Track::from));
                                continue;
                            }
                        }
                    }
                }
            }

            new_tracks.push(source.load_track(url));
        }
        self.add_tracks(new_tracks);
    }

    /// Recursively collect audio files under a folder, natural-sorted by
    /// filename (port of `addFolder` + `collectAudioURLs`; the sort is
    /// `localizedStandardCompare` ≈ natural order, digits compared
    /// numerically).
    pub fn add_folder(&mut self, source: &dyn MediaSource, folder: &Path) {
        let mut urls = collect_audio_urls(folder);
        urls.sort_by(|a, b| natural_cmp(&file_name_str(a), &file_name_str(b)));
        self.add_urls(source, &urls);
    }

    /// Parse an M3U/M3U8/PLS playlist and append tracks whose files exist.
    /// Missing files are counted but not added.
    pub fn add_m3u(
        &mut self,
        source: &dyn MediaSource,
        url: &Path,
    ) -> Result<M3UImportSummary, crate::m3u::M3UParseError> {
        let entries = M3UParser::parse_file(url)?;
        Ok(self.import_entries(source, entries, false))
    }

    /// Load an M3U/M3U8/PLS playlist, replacing the current track list.
    pub fn load_m3u(&mut self, source: &dyn MediaSource, url: &Path) -> M3UImportSummary {
        let Ok(entries) = M3UParser::parse_file(url) else {
            return M3UImportSummary {
                imported: 0,
                missing: 0,
            };
        };
        self.import_entries(source, entries, true)
    }

    fn import_entries(
        &mut self,
        source: &dyn MediaSource,
        entries: Vec<M3UEntry>,
        replace: bool,
    ) -> M3UImportSummary {
        let mut present: Vec<PathBuf> = Vec::new();
        let mut missing = 0usize;
        for entry in &entries {
            if entry.url.is_file() {
                present.push(entry.url.clone());
            } else {
                missing += 1;
            }
        }
        if replace {
            self.clear_playlist();
        }
        let before = self.tracks.len();
        self.add_urls(source, &present);
        M3UImportSummary {
            imported: self.tracks.len() - before,
            missing,
        }
    }

    /// Load a .cue sheet, resolve its virtual tracks, and append them.
    /// Errors if the cue can't be parsed or the referenced audio file is
    /// missing.
    pub fn add_cue_sheet(
        &mut self,
        source: &dyn MediaSource,
        url: &Path,
    ) -> Result<(), AddCueError> {
        let sheet = CueSheetParser::parse_file(url)?;
        let dir = url.parent().unwrap_or(Path::new("."));
        let resolved = CueResolver::resolve_tracks(&sheet, dir, source)?;
        self.add_tracks(resolved.into_iter().map(Track::from).collect());
        Ok(())
    }

    pub fn remove_track(&mut self, index: usize) {
        if index >= self.tracks.len() {
            return;
        }
        let removing_current = index as isize == self.current_index;
        let was_playing = removing_current && self.backend.is_playing();
        self.tracks.remove(index);
        if (index as isize) < self.current_index {
            self.current_index -= 1;
        } else if removing_current {
            if was_playing {
                // Don't leave the engine playing a track that's gone from the
                // list — move on to the track that slid into the slot, or stop.
                if index < self.tracks.len() {
                    self.play_track(index);
                } else if !self.tracks.is_empty()
                    && self.backend.repeat_mode() == RepeatMode::Playlist
                {
                    self.play_track(0);
                } else {
                    self.backend.stop();
                    self.current_index = (index as isize).min(self.tracks.len() as isize - 1);
                }
            } else {
                self.current_index = self.current_index.min(self.tracks.len() as isize - 1);
            }
        }
    }

    /// Move tracks (port of `moveTracks(from:to:)`); `source_indexes` must be
    /// sorted ascending.
    pub fn move_tracks(&mut self, source_indexes: &[usize], destination_index: usize) {
        if source_indexes.is_empty() {
            return;
        }
        let current_id = self.current_track().map(|t| t.id);

        let moved_tracks: Vec<Track> = source_indexes
            .iter()
            .map(|&i| self.tracks[i].clone())
            .collect();

        let count_before = source_indexes
            .iter()
            .filter(|&&i| i < destination_index)
            .count();
        let adjusted_destination = destination_index - count_before;

        for &index in source_indexes.iter().rev() {
            self.tracks.remove(index);
        }
        for (offset, track) in moved_tracks.into_iter().enumerate() {
            let insert_at = (adjusted_destination + offset).min(self.tracks.len());
            self.tracks.insert(insert_at, track);
        }

        if let Some(id) = current_id {
            self.current_index = self
                .tracks
                .iter()
                .position(|t| t.id == id)
                .map(|p| p as isize)
                .unwrap_or(-1);
        }
    }

    pub fn clear_playlist(&mut self) {
        // An orphaned playing track would otherwise finish into a dead state;
        // a paused one could be resumed by Play after the list is gone.
        if self.backend.play_state() != PlayState::Stopped {
            self.backend.stop();
        }
        self.tracks.clear();
        self.current_index = -1;
    }

    // MARK: - Opening files

    /// What to do after an open batch appended tracks at `first_new_index`.
    /// `interrupt` is true for explicit opens (Finder/Dock, Open File), which
    /// start the new files like Winamp does; drops only start playback when
    /// they land in an empty playlist.
    pub fn open_response(
        auto_play: bool,
        interrupt: bool,
        first_new_index: usize,
        has_current_track: bool,
    ) -> OpenResponse {
        if auto_play && (interrupt || first_new_index == 0) {
            return OpenResponse::Play;
        }
        if has_current_track {
            OpenResponse::None
        } else {
            OpenResponse::MakeCurrent
        }
    }

    pub fn did_open_tracks(&mut self, first_new_index: usize, interrupt: bool) {
        if first_new_index >= self.tracks.len() {
            return;
        }
        match Self::open_response(
            self.auto_play,
            interrupt,
            first_new_index,
            self.current_track().is_some(),
        ) {
            OpenResponse::Play => self.play_track(first_new_index),
            OpenResponse::MakeCurrent => self.current_index = first_new_index as isize,
            OpenResponse::None => {}
        }
    }

    // MARK: - Playback Navigation

    /// Play-button semantics shared by the transport, mini player, menu and
    /// media keys. Paused → resume. Otherwise start `preferred_index` (the
    /// selected row), falling back to the current track, then the first one —
    /// never the engine's leftover file, which may no longer be in the list.
    pub fn play(&mut self, preferred_index: Option<usize>) {
        if self.backend.play_state() == PlayState::Paused {
            self.backend.resume();
            return;
        }
        for idx in [
            preferred_index,
            Some(self.current_index.max(0) as usize),
            Some(0),
        ]
        .into_iter()
        .flatten()
        {
            if idx < self.tracks.len() {
                self.play_track(idx);
                return;
            }
        }
    }

    pub fn play_track(&mut self, index: usize) {
        if index >= self.tracks.len() {
            return;
        }
        self.current_index = index as isize;
        let track = &self.tracks[index];
        if let Some(start) = track.cue_start {
            self.backend
                .load_and_play(&track.url, Some(start), track.cue_end);
        } else {
            self.backend.load_and_play(&track.url, None, None);
        }
        self.prepare_gapless_chain_after(index);
    }

    /// If the *next* track in the playlist is on the same underlying audio
    /// file as the one just started, schedule it back-to-back on the engine
    /// so the handoff is sample-accurate.
    fn prepare_gapless_chain_after(&mut self, index: usize) {
        if index + 1 >= self.tracks.len() {
            return;
        }
        let cur = &self.tracks[index];
        let next = &self.tracks[index + 1];
        if !(cur.is_cue_virtual() && next.is_cue_virtual() && cur.url == next.url) {
            return;
        }
        let Some(start) = next.cue_start else { return };
        let url = next.url.clone();
        let end = next.cue_end;
        self.backend.chain_next_segment(&url, start, end);
    }

    pub fn play_next(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        let next_index = self.current_index + 1;
        if next_index >= self.tracks.len() as isize {
            if self.backend.repeat_mode() == RepeatMode::Playlist {
                self.play_track(0);
            } else {
                self.backend.stop();
            }
        } else {
            self.play_track(next_index as usize);
        }
    }

    pub fn play_previous(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        if self.backend.current_time() > 3.0 {
            self.backend.seek(0.0);
            return;
        }
        let prev_index = self.current_index - 1;
        if prev_index < 0 {
            self.play_track(self.tracks.len() - 1);
        } else {
            self.play_track(prev_index as usize);
        }
    }

    /// Engine reported the current track finished. `engine_chained` is true
    /// when the engine already promoted a queued gapless segment and audio
    /// is continuing seamlessly — the playlist should only advance its
    /// index, not start playback anew. (Replaces the `.trackDidFinish`
    /// NotificationCenter subscription.)
    pub fn on_track_did_finish(&mut self, engine_chained: bool) {
        self.advance_to_next(engine_chained);
    }

    /// Decides whether auto-advance may simply promote `current_index`
    /// because the engine is already playing the next track via a queued
    /// gapless segment.
    pub fn should_promote_chain(prev: Option<&Track>, next: &Track, engine_chained: bool) -> bool {
        if !engine_chained {
            return false;
        }
        match prev {
            None => false,
            Some(prev) => prev.is_cue_virtual() && next.is_cue_virtual() && prev.url == next.url,
        }
    }

    fn advance_to_next(&mut self, engine_chained: bool) {
        if self.backend.repeat_mode() == RepeatMode::Track {
            return;
        }
        if self.tracks.is_empty() {
            return;
        }
        let next_index = self.current_index + 1;
        if next_index >= self.tracks.len() as isize {
            if self.backend.repeat_mode() == RepeatMode::Playlist {
                self.play_track(0);
            } else {
                self.backend.stop();
            }
            return;
        }

        // If a gapless chain is in flight the engine has already started the
        // next segment — just promote current_index and prepare the segment
        // *after* it. Otherwise start the next track for real.
        let prev = self.current_track().cloned();
        let next = self.tracks[next_index as usize].clone();
        if Self::should_promote_chain(prev.as_ref(), &next, engine_chained) {
            self.current_index = next_index;
            self.prepare_gapless_chain_after(next_index as usize);
            return;
        }
        self.play_track(next_index as usize);
    }

    // MARK: - Sorting (MISC menu)

    /// Case-insensitive sort by track title. Preserves the playing track.
    pub fn sort_by_title(&mut self) {
        self.sort_tracks(
            Some(|a: &Track, b: &Track| a.title.to_lowercase().cmp(&b.title.to_lowercase())),
            false,
        );
    }

    /// Sort by filename (last path component), case-insensitive natural order.
    pub fn sort_by_filename(&mut self) {
        self.sort_tracks(
            Some(|a: &Track, b: &Track| {
                natural_cmp(&file_name_str(&a.url), &file_name_str(&b.url))
            }),
            false,
        );
    }

    /// Sort by full path, case-insensitive.
    pub fn sort_by_path(&mut self) {
        self.sort_tracks(
            Some(|a: &Track, b: &Track| {
                a.url
                    .to_string_lossy()
                    .to_lowercase()
                    .cmp(&b.url.to_string_lossy().to_lowercase())
            }),
            false,
        );
    }

    /// Reverse the current list order.
    pub fn reverse_list(&mut self) {
        self.sort_tracks(None, true);
    }

    fn sort_tracks(
        &mut self,
        predicate: Option<fn(&Track, &Track) -> std::cmp::Ordering>,
        reverse: bool,
    ) {
        let current_id = self.current_track().map(|t| t.id);
        if let Some(pred) = predicate {
            self.tracks.sort_by(pred);
        }
        if reverse {
            self.tracks.reverse();
        }
        if let Some(id) = current_id {
            self.current_index = self
                .tracks
                .iter()
                .position(|t| t.id == id)
                .map(|p| p as isize)
                .unwrap_or(-1);
        }
    }

    pub fn shuffle_tracks(&mut self) {
        if self.tracks.len() <= 1 {
            return;
        }
        let current_id = self.current_track().map(|t| t.id);
        shuffle(&mut self.tracks);
        // Match by id, not URL — cue virtual tracks and duplicate entries
        // share URLs, and grabbing the first same-URL entry desyncs
        // auto-advance from the actually playing instance.
        if let Some(id) = current_id {
            self.current_index = self
                .tracks
                .iter()
                .position(|t| t.id == id)
                .map(|p| p as isize)
                .unwrap_or(-1);
        }
    }

    // MARK: - Saved Playlists

    /// Write the current playlist as an M3U file (one track path per line).
    pub fn save_playlist_m3u(&self, to: &Path) -> std::io::Result<()> {
        let mut lines = vec!["#EXTM3U".to_string()];
        for track in &self.tracks {
            lines.push(format!(
                "#EXTINF:{},{}",
                track.duration.round() as i64,
                track.display_title()
            ));
            lines.push(track.url.to_string_lossy().to_string());
        }
        let text = lines.join("\n") + "\n";
        atomic_write(to, text.as_bytes())
    }
}

impl PlaylistManager<NoBackend> {
    /// Manager without an engine (pure playlist logic).
    pub fn standalone() -> Self {
        Self::new(NoBackend)
    }
}

fn resolve_cue(cue_path: &Path, source: &dyn MediaSource) -> Option<Vec<Track>> {
    let sheet = CueSheetParser::parse_file(cue_path).ok()?;
    let dir = cue_path.parent().unwrap_or(Path::new("."));
    let resolved = CueResolver::resolve_tracks(&sheet, dir, source).ok()?;
    Some(resolved.into_iter().map(Track::from).collect())
}

fn collect_audio_urls(folder: &Path) -> Vec<PathBuf> {
    let mut urls = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue; // skips hidden files
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_lowercase())
                    .unwrap_or_default();
                if is_supported_extension(&ext) {
                    urls.push(path);
                }
            }
        }
    }
    urls
}

fn file_name_str(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string()
}

/// Case-insensitive natural comparison (digits compared numerically) — the
/// port of `localizedStandardCompare` for filenames.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let mut ai = a.char_indices().peekable();
    let mut bi = b.char_indices().peekable();
    loop {
        let a_digit = ai.peek().map(|(_, c)| c.is_ascii_digit()).unwrap_or(false);
        let b_digit = bi.peek().map(|(_, c)| c.is_ascii_digit()).unwrap_or(false);
        if a_digit && b_digit {
            let a_run: String = {
                let mut s = String::new();
                while let Some((_, c)) = ai.peek() {
                    if c.is_ascii_digit() {
                        s.push(*c);
                        ai.next();
                    } else {
                        break;
                    }
                }
                s
            };
            let b_run: String = {
                let mut s = String::new();
                while let Some((_, c)) = bi.peek() {
                    if c.is_ascii_digit() {
                        s.push(*c);
                        bi.next();
                    } else {
                        break;
                    }
                }
                s
            };
            let a_num: u64 = a_run.trim_start_matches('0').parse().unwrap_or(0);
            let b_num: u64 = b_run.trim_start_matches('0').parse().unwrap_or(0);
            // equal numeric value but different zero padding → shorter run first
            match a_num.cmp(&b_num).then(a_run.len().cmp(&b_run.len())) {
                std::cmp::Ordering::Equal => continue,
                other => return other,
            }
        }
        let ac = ai.next().map(|(_, c)| c);
        let bc = bi.next().map(|(_, c)| c);
        match (ac, bc) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) => {
                let xl = x.to_lowercase();
                let yl = y.to_lowercase();
                match xl.cmp(yl) {
                    std::cmp::Ordering::Equal => continue,
                    other => return other,
                }
            }
        }
    }
}

/// Fisher–Yates with a xorshift64* RNG seeded from the clock (port of
/// `tracks.shuffle()`; std has no shuffle).
fn shuffle<T>(slice: &mut [T]) {
    let mut rng = Xorshift::from_clock();
    for i in (1..slice.len()).rev() {
        let j = rng.next_usize(i + 1);
        slice.swap(i, j);
    }
}

struct Xorshift(u64);

impl Xorshift {
    fn from_clock() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15);
        Self(nanos | 1)
    }
    fn next_u64(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

impl From<wamp_cue::ResolvedTrack> for Track {
    fn from(r: wamp_cue::ResolvedTrack) -> Self {
        Track {
            id: uuid::Uuid::new_v4(),
            url: r.url,
            title: r.title,
            artist: r.artist,
            album: r.album,
            duration: r.duration,
            genre: r.genre,
            bitrate: 0,
            sample_rate: 0,
            channels: 2,
            cue_start: Some(r.cue_start),
            cue_end: r.cue_end,
        }
    }
}
