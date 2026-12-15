//! File / folder dialogs via `rfd`, with a device-independent filter model.
//!
//! The filter table and mapping helpers are plain data so tests can verify
//! the supported formats without opening a native dialog.

/// A file-type filter presented in the Open dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

pub const AUDIO_FILTER: FileFilter = FileFilter {
    name: "Audio files",
    extensions: &[
        "mp3", "flac", "aac", "m4a", "wav", "aiff", "aif", "ogg", "ape",
    ],
};
pub const CUE_FILTER: FileFilter = FileFilter {
    name: "CUE sheets",
    extensions: &["cue"],
};
pub const M3U_FILTER: FileFilter = FileFilter {
    name: "Playlists",
    extensions: &["m3u", "m3u8"],
};
pub const SKIN_FILTER: FileFilter = FileFilter {
    name: "Winamp skins",
    extensions: &["wsz"],
};

pub const ALL_FILTERS: &[FileFilter] = &[AUDIO_FILTER, CUE_FILTER, M3U_FILTER, SKIN_FILTER];

/// Whether a path's extension is an audio file we can decode.
pub fn is_audio(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    AUDIO_FILTER.extensions.contains(&ext.as_str())
}

/// Route paths to the right loader, matching the Swift app's drag/drop logic:
/// `.cue` → cue sheet, `.m3u*` → playlist, folders → recursive scan,
/// audio → direct tracks. Unknown extensions are ignored.
pub fn classify_paths(paths: &[std::path::PathBuf]) -> PathClassification {
    let mut c = PathClassification::default();
    for p in paths {
        if p.is_dir() {
            c.folders.push(p.clone());
            continue;
        }
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "cue" {
            c.cue.push(p.clone());
        } else if ext == "m3u" || ext == "m3u8" {
            c.playlists.push(p.clone());
        } else if ext == "wsz" {
            c.skins.push(p.clone());
        } else if AUDIO_FILTER.extensions.contains(&ext.as_str()) {
            c.audio.push(p.clone());
        }
    }
    c
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PathClassification {
    pub audio: Vec<std::path::PathBuf>,
    pub cue: Vec<std::path::PathBuf>,
    pub playlists: Vec<std::path::PathBuf>,
    pub skins: Vec<std::path::PathBuf>,
    pub folders: Vec<std::path::PathBuf>,
}

/// Open a native "add files" dialog (blocking). Returns selected paths.
/// On headless targets this returns `None` so callers degrade gracefully.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub fn pick_media_files() -> Option<Vec<std::path::PathBuf>> {
    let mut builder = rfd::FileDialog::new().set_title("Open media files");
    for f in ALL_FILTERS {
        builder = builder.add_filter(f.name, f.extensions);
    }
    builder.pick_files()
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn pick_media_files() -> Option<Vec<std::path::PathBuf>> {
    None
}

/// Open a native "choose skin" dialog (blocking).
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub fn pick_skin() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title("Choose a Winamp skin")
        .add_filter(SKIN_FILTER.name, SKIN_FILTER.extensions)
        .pick_file()
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn pick_skin() -> Option<std::path::PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn audio_extension_detection() {
        assert!(is_audio(std::path::Path::new("song.MP3")));
        assert!(is_audio(std::path::Path::new("track.flac")));
        assert!(!is_audio(std::path::Path::new("notes.txt")));
    }

    #[test]
    fn classify_mixed_paths() {
        let paths = vec![
            PathBuf::from("a.mp3"),
            PathBuf::from("album.cue"),
            PathBuf::from("list.m3u8"),
            PathBuf::from("skin.wsz"),
            PathBuf::from("readme.txt"),
        ];
        let c = classify_paths(&paths);
        assert_eq!(c.audio.len(), 1);
        assert_eq!(c.cue.len(), 1);
        assert_eq!(c.playlists.len(), 1);
        assert_eq!(c.skins.len(), 1);
    }

    #[test]
    fn filters_are_well_formed() {
        for f in ALL_FILTERS {
            assert!(!f.name.is_empty());
            assert!(!f.extensions.is_empty());
        }
    }
}
