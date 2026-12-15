//! End-to-end tests for the M6 shell's device-independent core.
//! Verifies media-key → action → app-state and dialog path classification.

use std::path::PathBuf;
use wamp_app::actions::{map_media_event, map_tray_menu, ShellAction};
use wamp_app::app::AppState;
use wamp_app::dialogs::{classify_paths, is_audio};
use wamp_app::media::{translate_event, MediaNotification};
use wamp_playlist::manager::RepeatMode;

#[test]
fn media_key_flow_to_app_state() {
    let mut app = AppState::default();
    // Simulate an SMTC "Toggle" event arriving from the platform layer.
    let n = translate_event("Toggle", None, None).unwrap();
    match n {
        MediaNotification::Action(a) => {
            assert!(app.apply(a));
        }
        _ => panic!("expected action"),
    }
    // With NoBackend, Play starts from an empty playlist but must not panic.
    assert!(matches!(
        app.snapshot().repeat,
        RepeatMode::Off | RepeatMode::Track | RepeatMode::Playlist
    ));
}

#[test]
fn tray_menu_to_app_state() {
    let mut app = AppState::default();
    let action = map_tray_menu("play_pause").unwrap();
    assert_eq!(action, ShellAction::TogglePlayPause);
    app.apply(action);
    app.apply(map_tray_menu("quit").unwrap()); // handled by OS shell, no-op here
}

#[test]
fn media_volume_and_position_notifications() {
    let mut app = AppState::default();
    match translate_event("SetVolume", None, Some(0.4)).unwrap() {
        MediaNotification::SetVolume(v) => app.set_volume(v),
        _ => panic!(),
    }
    assert!((app.snapshot().volume - 0.4).abs() < 1e-6);
    match translate_event(
        "SetPosition",
        Some(std::time::Duration::from_secs(12)),
        None,
    )
    .unwrap()
    {
        MediaNotification::SetPosition(d) => assert_eq!(d.as_secs(), 12),
        _ => panic!(),
    }
}

#[test]
fn drag_drop_routing() {
    let paths = vec![
        PathBuf::from("/music/a.mp3"),
        PathBuf::from("/music/album.flac"),
        PathBuf::from("/music/disc.cue"),
        PathBuf::from("/playlists/mix.m3u8"),
        PathBuf::from("/skins/blue.wsz"),
        PathBuf::from("/docs/readme.txt"),
    ];
    let c = classify_paths(&paths);
    assert_eq!(c.audio.len(), 2);
    assert_eq!(c.cue.len(), 1);
    assert_eq!(c.playlists.len(), 1);
    assert_eq!(c.skins.len(), 1);
    assert!(is_audio(&paths[0]));
}

#[test]
fn all_media_events_have_actions_or_are_position_volume() {
    for name in ["Play", "Pause", "Toggle", "Next", "Previous", "Stop"] {
        assert!(
            map_media_event(name).is_some(),
            "missing mapping for {}",
            name
        );
    }
    for name in ["SeekForward", "SeekBackward"] {
        assert!(map_media_event(name).is_some());
    }
}
