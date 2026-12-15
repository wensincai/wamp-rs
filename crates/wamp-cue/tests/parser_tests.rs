//! Tests ported 1:1 from `WampTests/CueSheet/CueSheetParserTests.swift`,
//! keeping the original assertions (values, error reasons, line numbers).

use wamp_cue::{CueParseError, CueSheetParser, CueTrack};

fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join(format!("{}.cue", name))
}

fn expect_malformed(cue: &str) -> CueParseError {
    match CueSheetParser::parse_text(cue) {
        Ok(_) => panic!("expected parse error, got Ok"),
        Err(e @ CueParseError::Malformed { .. }) => e,
        Err(other) => panic!("expected .Malformed, got {:?}", other),
    }
}

#[test]
fn cue_track_frames_to_seconds_75frames_is_one_second() {
    let track = CueTrack {
        number: 1,
        title: None,
        performer: None,
        start_frames: 75,
    };
    assert!((wamp_cue::CueSheet::frames_to_seconds(track.start_frames) - 1.0).abs() < 1e-9);
}

#[test]
fn parses_single_file_with_two_tracks() {
    let cue = "\
PERFORMER \"DJ X\"
TITLE \"DJ Mix vol. 3\"
FILE \"mix.flac\" WAVE
  TRACK 01 AUDIO
    TITLE \"Opening\"
    PERFORMER \"DJ X\"
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    TITLE \"Second tune\"
    PERFORMER \"DJ Y\"
    INDEX 01 05:32:40";
    let sheet = CueSheetParser::parse_text(cue).unwrap();
    assert_eq!(sheet.title.as_deref(), Some("DJ Mix vol. 3"));
    assert_eq!(sheet.performer.as_deref(), Some("DJ X"));
    assert_eq!(sheet.files.len(), 1);
    let file_entry = &sheet.files[0];
    assert_eq!(file_entry.path, "mix.flac");
    assert_eq!(file_entry.format, "WAVE");
    assert_eq!(file_entry.tracks.len(), 2);
    assert_eq!(file_entry.tracks[0].number, 1);
    assert_eq!(file_entry.tracks[0].title.as_deref(), Some("Opening"));
    assert_eq!(file_entry.tracks[0].performer.as_deref(), Some("DJ X"));
    assert_eq!(file_entry.tracks[0].start_frames, 0);
    assert_eq!(file_entry.tracks[1].number, 2);
    assert_eq!(file_entry.tracks[1].title.as_deref(), Some("Second tune"));
    assert_eq!(file_entry.tracks[1].start_frames, (5 * 60 + 32) * 75 + 40);
}

#[test]
fn parses_top_level_metadata_with_no_files() {
    let cue = "\
REM GENRE \"Electronic\"
REM DATE 2003
PERFORMER \"Various Artists\"
TITLE \"DJ Mix vol. 3\"";
    assert_eq!(
        CueSheetParser::parse_text(cue).unwrap_err(),
        CueParseError::NoTracks
    );
}

#[test]
fn index00_pregap_is_ignored_when_index01_present() {
    let cue = "\
FILE \"a.wav\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00
  TRACK 02 AUDIO
    INDEX 00 05:30:00
    INDEX 01 05:32:40";
    let sheet = CueSheetParser::parse_text(cue).unwrap();
    assert_eq!(
        sheet.files[0].tracks[1].start_frames,
        (5 * 60 + 32) * 75 + 40
    );
}

#[test]
fn multi_file_cue() {
    let cue = "\
FILE \"a.wav\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00
FILE \"b.wav\" WAVE
  TRACK 02 AUDIO
    INDEX 01 00:00:00";
    let sheet = CueSheetParser::parse_text(cue).unwrap();
    assert_eq!(sheet.files.len(), 2);
    assert_eq!(sheet.files[0].path, "a.wav");
    assert_eq!(sheet.files[0].tracks[0].number, 1);
    assert_eq!(sheet.files[1].path, "b.wav");
    assert_eq!(sheet.files[1].tracks[0].number, 2);
}

#[test]
fn track_without_index01_is_malformed() {
    let cue = "\
FILE \"a.wav\" WAVE
  TRACK 01 AUDIO
    TITLE \"x\"";
    let err = expect_malformed(cue);
    let CueParseError::Malformed { line, reason } = err else {
        unreachable!()
    };
    assert!(line > 0);
    assert!(reason.contains("INDEX 01"), "reason: {}", reason);
}

#[test]
fn track_before_file_is_malformed_with_line_number() {
    let cue = "\
TRACK 01 AUDIO
  INDEX 01 00:00:00";
    let err = expect_malformed(cue);
    let CueParseError::Malformed { line, .. } = err else {
        unreachable!()
    };
    assert_eq!(line, 1);
}

#[test]
fn invalid_timecode_is_malformed() {
    let cue = "\
FILE \"a.wav\" WAVE
  TRACK 01 AUDIO
    INDEX 01 99:99:99";
    let err = expect_malformed(cue);
    let CueParseError::Malformed { reason, .. } = err else {
        unreachable!()
    };
    assert!(reason.contains("timecode"), "reason: {}", reason);
}

#[test]
fn huge_timecode_minutes_is_malformed_not_a_crash() {
    // The minutes value parses, but exceeds the sanity bound — must surface
    // as .malformed, not an arithmetic overflow.
    let cue = "\
FILE \"a.wav\" WAVE
  TRACK 01 AUDIO
    INDEX 01 922337203685477581:00:00";
    let err = expect_malformed(cue);
    let CueParseError::Malformed { reason, .. } = err else {
        unreachable!()
    };
    assert!(reason.contains("timecode"), "reason: {}", reason);
}

#[test]
fn crlf_cue_reports_correct_error_line_number() {
    // CRLF must not double-count line numbers in diagnostics.
    let cue = "FILE \"a.wav\" WAVE\r\n  TRACK 01 AUDIO\r\n    TITLE \"x\"";
    let err = expect_malformed(cue);
    let CueParseError::Malformed { line, .. } = err else {
        unreachable!()
    };
    assert_eq!(line, 2); // the TRACK line
}

#[test]
fn missing_index_error_points_at_track_line_not_next_file() {
    let cue = "\
FILE \"a.wav\" WAVE
  TRACK 01 AUDIO
    TITLE \"x\"
FILE \"b.wav\" WAVE
  TRACK 02 AUDIO
    INDEX 01 00:00:00";
    let err = expect_malformed(cue);
    let CueParseError::Malformed { line, reason } = err else {
        unreachable!()
    };
    assert!(reason.contains("TRACK 1"), "reason: {}", reason);
    assert_eq!(line, 2); // the offending TRACK's line, not FILE "b.wav"'s
}

#[test]
fn unquoted_file_path() {
    let cue = "\
FILE mix.flac WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00";
    let sheet = CueSheetParser::parse_text(cue).unwrap();
    assert_eq!(sheet.files[0].path, "mix.flac");
    assert_eq!(sheet.files[0].format, "WAVE");
}

#[test]
fn file_path_with_spaces_in_quotes() {
    let cue = "\
FILE \"a long name.flac\" WAVE
  TRACK 01 AUDIO
    INDEX 01 00:00:00";
    let sheet = CueSheetParser::parse_text(cue).unwrap();
    assert_eq!(sheet.files[0].path, "a long name.flac");
}

#[test]
fn parses_crlf_line_endings() {
    let lines = [
        "PERFORMER \"DJ X\"",
        "TITLE \"DJ Mix vol. 3\"",
        "FILE \"mix.flac\" WAVE",
        "  TRACK 01 AUDIO",
        "    TITLE \"Opening\"",
        "    INDEX 01 00:00:00",
        "  TRACK 02 AUDIO",
        "    TITLE \"Second tune\"",
        "    INDEX 01 05:32:40",
    ];
    let cue = lines.join("\r\n");
    let sheet = CueSheetParser::parse_text(&cue).unwrap();
    assert_eq!(sheet.title.as_deref(), Some("DJ Mix vol. 3"));
    assert_eq!(sheet.files[0].tracks.len(), 2);
    assert_eq!(
        sheet.files[0].tracks[1].start_frames,
        (5 * 60 + 32) * 75 + 40
    );
}

// MARK: - Fixture-backed tests

#[test]
fn basic_fixture() {
    let sheet = CueSheetParser::parse_file(fixture_path("basic")).unwrap();
    assert_eq!(sheet.title.as_deref(), Some("DJ Mix vol. 3"));
    assert_eq!(sheet.genre.as_deref(), Some("Electronic"));
    assert_eq!(sheet.date.as_deref(), Some("2003"));
    assert_eq!(sheet.files[0].tracks.len(), 2);
    assert_eq!(
        sheet.files[0].tracks[1].start_frames,
        (5 * 60 + 32) * 75 + 40
    );
}

#[test]
fn multi_file_fixture() {
    let sheet = CueSheetParser::parse_file(fixture_path("multi-file")).unwrap();
    assert_eq!(sheet.files.len(), 2);
    assert_eq!(sheet.files[1].tracks[0].number, 3);
}

#[test]
fn zero_tracks_fixture_throws_no_tracks() {
    let err = CueSheetParser::parse_file(fixture_path("zero-tracks")).unwrap_err();
    assert_eq!(err, CueParseError::NoTracks);
}

#[test]
fn cp1251_fixture_decodes_cyrillic_titles() {
    let sheet = CueSheetParser::parse_file(fixture_path("cp1251")).unwrap();
    assert_eq!(sheet.title.as_deref(), Some("Микс №3"));
    assert_eq!(sheet.files[0].tracks[0].title.as_deref(), Some("Начало"));
}

#[test]
fn shift_jis_fixture_decodes_japanese_titles() {
    let sheet = CueSheetParser::parse_file(fixture_path("shift-jis")).unwrap();
    assert_eq!(sheet.title.as_deref(), Some("日本のミックス"));
    assert_eq!(sheet.files[0].tracks[0].title.as_deref(), Some("序章"));
}

#[test]
fn cp1252_fixture_decodes_french_diacritics() {
    let sheet = CueSheetParser::parse_file(fixture_path("cp1252")).unwrap();
    assert_eq!(sheet.title.as_deref(), Some("Été"));
    assert_eq!(sheet.performer.as_deref(), Some("Café Crème"));
}

#[test]
fn malformed_fixture_is_malformed() {
    let err = CueSheetParser::parse_file(fixture_path("malformed")).unwrap_err();
    assert!(matches!(err, CueParseError::Malformed { .. }));
}
