//! End-to-end wiring tests: playlist manager driving the real audio engine.
//!
//! Verifies the M3 ↔ M4 seam that the migration plan depends on:
//! `SymphoniaSource` satisfies both `MediaSource` and `DurationSource`, CUE
//! sheets resolve into virtual tracks, and `AudioEngine` implements
//! `PlaybackBackend` so `PlaylistManager` can drive transport + gapless
//! chaining without any device.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use wamp_audio::{AudioEngine, SymphoniaSource};
use wamp_cue::{CueResolver, CueSheetParser, DurationSource};
use wamp_playlist::manager::{PlayState, PlaybackBackend, RepeatMode};
use wamp_playlist::{MediaSource, PlaylistManager, Track};

fn write_wav(path: &Path, frames: usize, sr: u32) {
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
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::File::create(path).unwrap().write_all(&wav).unwrap();
}

fn setup() -> PathBuf {
    // Unique directory per call so parallel tests never fight over the same
    // album.wav / album.cue files.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "wamp-audio-integration-{}-{}",
        std::process::id(),
        n
    ));
    let wav = dir.join("album.wav");
    write_wav(&wav, 44100 * 4, 44100);
    let cue = dir.join("album.cue");
    fs::write(
        &cue,
        "PERFORMER \"Test Artist\"\nTITLE \"Test Album\"\n\
         FILE \"album.wav\" WAVE\n\
         TRACK 01 AUDIO\n  TITLE \"First\"\n  INDEX 01 00:00:00\n\
         TRACK 02 AUDIO\n  TITLE \"Second\"\n  INDEX 01 01:00:00\n\
         TRACK 03 AUDIO\n  TITLE \"Third\"\n  INDEX 01 02:00:00\n",
    )
    .unwrap();
    dir
}

#[test]
fn media_source_and_duration_source_are_the_same_impl() {
    let dir = setup();
    let wav = dir.join("album.wav");
    let src = SymphoniaSource;

    // DurationSource path (used by CUE resolver).
    let d = <SymphoniaSource as DurationSource>::duration_secs(&src, &wav).unwrap();
    assert!((d - 4.0).abs() < 0.01);

    // MediaSource path (used by playlist add_urls).
    let track: Track = <SymphoniaSource as MediaSource>::load_track(&src, &wav);
    assert_eq!(track.title, "album");
    assert!((track.duration - 4.0).abs() < 0.01);
    assert_eq!(track.sample_rate, 44100);
}

#[test]
fn cue_resolves_into_three_virtual_tracks_via_audio_source() {
    let dir = setup();
    let cue = dir.join("album.cue");
    let sheet = CueSheetParser::parse_file(&cue).unwrap();
    let src = SymphoniaSource;
    let resolved = CueResolver::resolve_tracks(&sheet, &dir, &src).unwrap();
    assert_eq!(resolved.len(), 3);
    assert_eq!(resolved[0].title, "First");
    assert_eq!(resolved[1].title, "Second");
    assert_eq!(resolved[1].cue_start, 60.0);
    assert_eq!(resolved[1].cue_end, Some(120.0));
    assert_eq!(resolved[2].cue_end, None); // last track plays to EOF
}

#[test]
fn engine_implements_playback_backend_transport() {
    let dir = setup();
    let wav = dir.join("album.wav");
    let mut engine = AudioEngine::headless(44100, 2);

    // Initial state.
    assert_eq!(engine.play_state(), PlayState::Stopped);
    assert!(!engine.is_playing());
    assert_eq!(engine.repeat_mode(), RepeatMode::Off);

    // Load & play a bounded segment.
    engine.load_and_play(&wav, Some(1.0), Some(2.0));
    assert_eq!(engine.play_state(), PlayState::Playing);
    assert!(engine.is_playing());
    assert!((engine.current_time() - 1.0).abs() < 1e-6);

    // Render a block through the DSP chain — non-silent.
    let block = engine.render_block(256);
    assert!(block.iter().any(|&s| s.abs() > 0.001));

    // Pause / resume.
    engine.pause();
    assert_eq!(engine.play_state(), PlayState::Paused);
    engine.resume();
    assert_eq!(engine.play_state(), PlayState::Playing);

    // Seek.
    engine.seek(1.5);
    assert!((engine.current_time() - 1.5).abs() < 1e-6);

    // Repeat mode round-trip.
    engine.set_repeat_mode(RepeatMode::Playlist);
    assert_eq!(engine.repeat_mode(), RepeatMode::Playlist);

    // Stop.
    engine.stop();
    assert_eq!(engine.play_state(), PlayState::Stopped);
}

#[test]
fn playlist_manager_drives_engine_through_backend_trait() {
    let dir = setup();
    let wav = dir.join("album.wav");
    let engine = AudioEngine::headless(44100, 2);
    let mut manager = PlaylistManager::new(engine);

    let src = SymphoniaSource;
    manager.add_urls(&src, std::slice::from_ref(&wav));
    assert_eq!(manager.tracks.len(), 1);
    assert_eq!(manager.current_index, -1);

    // play_track reaches the engine via the PlaybackBackend impl.
    manager.play_track(0);
    assert_eq!(manager.current_index, 0);
    assert!(manager.backend().is_playing());

    // Transport semantics through the manager.
    manager.backend_mut().pause();
    assert_eq!(manager.backend().play_state(), PlayState::Paused);
    manager.play(None); // paused → resume
    assert_eq!(manager.backend().play_state(), PlayState::Playing);

    // Media keys / repeat mode flow through to the engine.
    manager.backend_mut().set_repeat_mode(RepeatMode::Track);
    assert_eq!(manager.backend().repeat_mode(), RepeatMode::Track);
}
