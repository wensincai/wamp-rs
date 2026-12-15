//! Tests ported from `WampTests/CueSheet/CueResolverTests.swift` (core cases),
//! plus decoder BOM/UTF-16 cases from `CueDecoderTests.swift`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use wamp_cue::{CueResolver, CueSheetParser, DurationSource, ResolveError};

struct StubDurations(HashMap<PathBuf, f64>);

impl DurationSource for StubDurations {
    fn duration_secs(&self, path: &Path) -> Result<f64, ResolveError> {
        self.0
            .get(path)
            .copied()
            .ok_or_else(|| ResolveError::AudioFileUnreadable(path.to_path_buf()))
    }
}

#[test]
fn resolves_two_virtual_tracks_from_one_file() {
    let cue = CueSheetParser::parse_text(
        "\
FILE \"mix.flac\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    INDEX 01 05:00:00",
    )
    .unwrap();

    let tmp = std::env::temp_dir().join(format!("wamp-rs-two-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let audio = tmp.join("mix.flac");
    std::fs::write(&audio, b"stub").unwrap();

    let stub = StubDurations(HashMap::from([(audio.clone(), 600.0)]));

    let tracks = CueResolver::resolve_tracks(&cue, &tmp, &stub).unwrap();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].url, audio);
    assert_eq!(tracks[0].cue_start, 0.0);
    assert_eq!(tracks[0].cue_end, Some(300.0));
    assert_eq!(tracks[0].duration, 300.0);
    assert_eq!(tracks[1].cue_start, 300.0);
    // Last track plays to EOF
    assert_eq!(tracks[1].cue_end, None);
    assert_eq!(tracks[1].duration, 300.0);

    std::fs::remove_file(&audio).ok();
    std::fs::remove_dir(&tmp).ok();
}

#[test]
fn falls_back_to_basename_when_absolute_windows_path_missing() {
    // Cues ripped on Windows reference audio by absolute path; the audio sits
    // next to the cue. Basename retry must find it (foobar2000 behavior).
    let cue = CueSheetParser::parse_text(
        "FILE \"C:\\\\Users\\\\someone\\\\Music\\\\mix.flac\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00",
    )
    .unwrap();

    // Use a real temp dir so is_file() checks succeed.
    let tmp = std::env::temp_dir().join(format!("wamp-rs-test-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let audio = tmp.join("mix.flac");
    std::fs::write(&audio, b"stub").unwrap();

    let stub = StubDurations(HashMap::from([(audio.clone(), 100.0)]));
    let tracks = CueResolver::resolve_tracks(&cue, &tmp, &stub).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].url, audio);

    std::fs::remove_file(&audio).ok();
    std::fs::remove_dir(&tmp).ok();
}

#[test]
fn missing_audio_file_is_reported() {
    let cue = CueSheetParser::parse_text(
        "\
FILE \"nope.flac\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00",
    )
    .unwrap();
    let stub = StubDurations(HashMap::new());
    let err = CueResolver::resolve_tracks(&cue, Path::new("/nonexistent"), &stub).unwrap_err();
    assert!(matches!(err, ResolveError::AudioFileMissing(_)));
}

#[test]
fn defaults_title_and_artist_when_unspecified() {
    let cue = CueSheetParser::parse_text(
        "PERFORMER \"Album Artist\"
TITLE \"Album\"
FILE \"mix.flac\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00",
    )
    .unwrap();
    let tmp = std::env::temp_dir().join(format!("wamp-rs-def-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let audio = tmp.join("mix.flac");
    std::fs::write(&audio, b"stub").unwrap();
    let stub = StubDurations(HashMap::from([(audio.clone(), 100.0)]));

    let tracks = CueResolver::resolve_tracks(&cue, &tmp, &stub).unwrap();
    assert_eq!(tracks[0].title, "Track 1");
    assert_eq!(tracks[0].artist, "Album Artist");
    assert_eq!(tracks[0].album, "Album");

    std::fs::remove_file(&audio).ok();
    std::fs::remove_dir(&tmp).ok();
}

// MARK: - Decoder

#[test]
fn decoder_utf8_bom() {
    let mut data = vec![0xEF, 0xBB, 0xBF];
    data.extend_from_slice("FILE \"a.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00".as_bytes());
    let sheet = CueSheetParser::parse(&data).unwrap();
    assert_eq!(sheet.files[0].path, "a.wav");
}

#[test]
fn decoder_utf16_le_bom() {
    let text: &str = "FILE \"a.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut data = vec![0xFF, 0xFE];
    for u in units {
        data.extend_from_slice(&u.to_le_bytes());
    }
    let sheet = CueSheetParser::parse(&data).unwrap();
    assert_eq!(sheet.files[0].path, "a.wav");
}

#[test]
fn decoder_utf16_be_bom() {
    let text: &str = "FILE \"a.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00\n";
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut data = vec![0xFE, 0xFF];
    for u in units {
        data.extend_from_slice(&u.to_be_bytes());
    }
    let sheet = CueSheetParser::parse(&data).unwrap();
    assert_eq!(sheet.files[0].path, "a.wav");
}

#[test]
fn decoder_plain_utf8_without_bom() {
    let sheet =
        CueSheetParser::parse("FILE \"a.wav\" WAVE\nTRACK 01 AUDIO\nINDEX 01 00:00:00".as_bytes())
            .unwrap();
    assert_eq!(sheet.files[0].path, "a.wav");
}

#[test]
fn decoder_odd_length_utf16_is_encoding_error() {
    let data = [0xFF, 0xFE, 0x41];
    assert!(matches!(
        CueSheetParser::parse(&data).unwrap_err(),
        wamp_cue::CueParseError::Encoding
    ));
}
