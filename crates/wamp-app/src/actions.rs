//! Device-independent shell command/event model.
//!
//! Media keys, tray menus, hotkeys and dialogs all produce `ShellAction`s,
//! which the app applies to the playlist/engine. Keeping this layer free of
//! OS types means the binding table can be verified in headless tests.

/// A user intention arriving from any platform surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellAction {
    Play,
    Pause,
    TogglePlayPause,
    Stop,
    Next,
    Previous,
    SeekForward,
    SeekBackward,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    ShowWindow,
    HideWindow,
    ToggleEqualizer,
    TogglePlaylist,
    OpenFiles,
    Quit,
}

/// Map a textual hotkey identifier to an action. Used by both the platform
/// hotkey registrar (which reports keys as strings) and the tests.
pub fn map_hotkey(keys: &str) -> Option<ShellAction> {
    // Normalize away separators so "Media Play/Pause", "media_play_pause"
    // and "media play pause" all resolve to the same key.
    let k: String = keys
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '+')
        .collect();
    match k.as_str() {
        "mediaplaypause" | "playpause" | "space" => Some(ShellAction::TogglePlayPause),
        "medianext" | "next" => Some(ShellAction::Next),
        "mediaprev" | "mediaplayerprevious" | "mediaprevious" | "previous" => {
            Some(ShellAction::Previous)
        }
        "mediastop" | "stop" => Some(ShellAction::Stop),
        "ctrl+alt+right" | "seekfwd" => Some(ShellAction::SeekForward),
        "ctrl+alt+left" | "seekback" => Some(ShellAction::SeekBackward),
        "ctrl+alt+up" | "volup" => Some(ShellAction::VolumeUp),
        "ctrl+alt+down" | "voldown" => Some(ShellAction::VolumeDown),
        "ctrl+alt+m" | "mute" => Some(ShellAction::ToggleMute),
        "ctrl+alt+e" | "eq" => Some(ShellAction::ToggleEqualizer),
        "ctrl+alt+l" | "playlist" => Some(ShellAction::TogglePlaylist),
        "ctrl+o" | "open" => Some(ShellAction::OpenFiles),
        "ctrl+q" | "quit" => Some(ShellAction::Quit),
        _ => None,
    }
}

/// Map a tray menu item id to an action.
pub fn map_tray_menu(id: &str) -> Option<ShellAction> {
    match id {
        "play_pause" => Some(ShellAction::TogglePlayPause),
        "next" => Some(ShellAction::Next),
        "prev" => Some(ShellAction::Previous),
        "stop" => Some(ShellAction::Stop),
        "show" => Some(ShellAction::ShowWindow),
        "hide" => Some(ShellAction::HideWindow),
        "open" => Some(ShellAction::OpenFiles),
        "quit" => Some(ShellAction::Quit),
        _ => None,
    }
}

/// Map a souvlaki `MediaControlEvent` variant name to an action. We take the
/// variant name as `&str` so this function stays independent of the crate and
/// can be unit-tested on any target.
pub fn map_media_event(variant: &str) -> Option<ShellAction> {
    match variant {
        "Play" => Some(ShellAction::Play),
        "Pause" => Some(ShellAction::Pause),
        "Toggle" => Some(ShellAction::TogglePlayPause),
        "Next" => Some(ShellAction::Next),
        "Previous" => Some(ShellAction::Previous),
        "Stop" => Some(ShellAction::Stop),
        "SeekForward" => Some(ShellAction::SeekForward),
        "SeekBackward" => Some(ShellAction::SeekBackward),
        "SetPosition" => Some(ShellAction::SeekBackward), // coarse mapping for SMTC position
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_hotkeys() {
        assert_eq!(
            map_hotkey("Media Play/Pause"),
            Some(ShellAction::TogglePlayPause)
        );
        assert_eq!(map_hotkey("media_next"), Some(ShellAction::Next));
        assert_eq!(map_hotkey("SPACE"), Some(ShellAction::TogglePlayPause));
    }

    #[test]
    fn custom_hotkeys() {
        assert_eq!(map_hotkey("Ctrl+Alt+E"), Some(ShellAction::ToggleEqualizer));
        assert_eq!(map_hotkey("ctrl+o"), Some(ShellAction::OpenFiles));
        assert_eq!(map_hotkey("ctrl+q"), Some(ShellAction::Quit));
    }

    #[test]
    fn tray_menu_mapping() {
        assert_eq!(
            map_tray_menu("play_pause"),
            Some(ShellAction::TogglePlayPause)
        );
        assert_eq!(map_tray_menu("show"), Some(ShellAction::ShowWindow));
        assert_eq!(map_tray_menu("unknown"), None);
    }

    #[test]
    fn media_event_mapping() {
        assert_eq!(
            map_media_event("Toggle"),
            Some(ShellAction::TogglePlayPause)
        );
        assert_eq!(map_media_event("Next"), Some(ShellAction::Next));
        assert_eq!(map_media_event("Nonsense"), None);
    }

    #[test]
    fn unknown_keys_are_ignored() {
        assert_eq!(map_hotkey("F13"), None);
    }
}
