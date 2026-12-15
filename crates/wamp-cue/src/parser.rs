//! Line-oriented CUE parser. Port of `Wamp/CueSheet/CueSheetParser.swift`,
//! keeping the exact diagnostics semantics (line numbers, `lastTrackLine` /
//! `lastFileLine` pointer logic) so the ported test assertions hold.

use crate::decoder;
use crate::model::{CueFile, CueParseError, CueSheet, CueTrack};
use std::path::Path;

pub struct CueSheetParser;

impl CueSheetParser {
    pub fn parse_file(path: impl AsRef<Path>) -> Result<CueSheet, CueParseError> {
        let data = std::fs::read(path).map_err(|_| CueParseError::Encoding)?;
        Self::parse(&data)
    }

    pub fn parse(data: &[u8]) -> Result<CueSheet, CueParseError> {
        let decoded = decoder::decode(data)?;
        Self::parse_text(&decoded.text)
    }

    pub fn parse_text(text: &str) -> Result<CueSheet, CueParseError> {
        let mut title: Option<String> = None;
        let mut performer: Option<String> = None;
        let mut genre: Option<String> = None;
        let mut date: Option<String> = None;

        struct PendingFile {
            path: String,
            format: String,
            tracks: Vec<CueTrack>,
        }
        struct PendingTrack {
            number: i64,
            title: Option<String>,
            performer: Option<String>,
            start_frames: Option<i64>, // from INDEX 01
        }

        let mut files: Vec<PendingFile> = Vec::new();
        let mut current_file: Option<PendingFile> = None;
        let mut current_track: Option<PendingTrack> = None;
        let mut last_track_line: usize = 0;
        let mut last_file_line: usize = 0;

        // flushTrack(at:) — must be inlined as a closure-free macro equivalent;
        // implemented below via a helper on local state.
        macro_rules! flush_track {
            ($line:expr) => {
                if let Some(t) = current_track.take() {
                    match t.start_frames {
                        Some(start) => {
                            if let Some(f) = current_file.as_mut() {
                                f.tracks.push(CueTrack {
                                    number: t.number,
                                    title: t.title,
                                    performer: t.performer,
                                    start_frames: start,
                                });
                            }
                        }
                        None => {
                            return Err(CueParseError::Malformed {
                                line: $line,
                                reason: format!("TRACK {} missing INDEX 01", t.number),
                            });
                        }
                    }
                }
            };
        }
        macro_rules! flush_file {
            ($line:expr) => {{
                flush_track!($line);
                if let Some(f) = current_file.take() {
                    files.push(f);
                }
            }};
        }

        for (idx, raw) in split_lines(text).into_iter().enumerate() {
            let line = raw.trim();
            if line.is_empty() {
                continue;
            }
            let line_no = idx + 1;
            let (keyword, rest) = split_keyword(line);
            match keyword.to_uppercase().as_str() {
                "TITLE" => {
                    if let Some(t) = current_track.as_mut() {
                        t.title = Some(unquote(rest));
                    } else {
                        title = Some(unquote(rest));
                    }
                }
                "PERFORMER" => {
                    if let Some(t) = current_track.as_mut() {
                        t.performer = Some(unquote(rest));
                    } else {
                        performer = Some(unquote(rest));
                    }
                }
                "REM" => {
                    let (sub_key, sub_rest) = split_keyword(rest);
                    match sub_key.to_uppercase().as_str() {
                        "GENRE" => genre = Some(unquote(sub_rest)),
                        "DATE" => date = Some(unquote(sub_rest)),
                        _ => {}
                    }
                }
                "FILE" => {
                    // A missing-INDEX error here belongs to the open TRACK,
                    // not to the previous FILE line.
                    let err_line = if last_track_line > 0 {
                        last_track_line
                    } else if last_file_line > 0 {
                        last_file_line
                    } else {
                        line_no
                    };
                    flush_file!(err_line);
                    let (path_part, format_part) = split_file_line(rest);
                    current_file = Some(PendingFile {
                        path: path_part,
                        format: format_part.to_uppercase(),
                        tracks: Vec::new(),
                    });
                    last_file_line = line_no;
                    last_track_line = 0;
                }
                "TRACK" => {
                    if current_file.is_none() {
                        return Err(CueParseError::Malformed {
                            line: line_no,
                            reason: "TRACK before FILE".to_string(),
                        });
                    }
                    let err_line = if last_track_line > 0 {
                        last_track_line
                    } else {
                        line_no
                    };
                    flush_track!(err_line);
                    let (num_str, _) = split_keyword(rest);
                    let num = match parse_int(num_str) {
                        Some(n) => n,
                        None => {
                            return Err(CueParseError::Malformed {
                                line: line_no,
                                reason: format!("invalid TRACK number '{}'", num_str),
                            });
                        }
                    };
                    current_track = Some(PendingTrack {
                        number: num,
                        title: None,
                        performer: None,
                        start_frames: None,
                    });
                    last_track_line = line_no;
                }
                "INDEX" => {
                    if current_track.is_none() {
                        return Err(CueParseError::Malformed {
                            line: line_no,
                            reason: "INDEX outside TRACK".to_string(),
                        });
                    }
                    let (idx_str, time_str) = split_keyword(rest);
                    let index_no = match parse_int(idx_str) {
                        Some(n) => n,
                        None => {
                            return Err(CueParseError::Malformed {
                                line: line_no,
                                reason: format!("invalid INDEX number '{}'", idx_str),
                            });
                        }
                    };
                    if index_no == 1 {
                        match parse_timecode(time_str) {
                            Some(frames) => {
                                if let Some(t) = current_track.as_mut() {
                                    t.start_frames = Some(frames);
                                }
                            }
                            None => {
                                return Err(CueParseError::Malformed {
                                    line: line_no,
                                    reason: format!("invalid timecode '{}'", time_str),
                                });
                            }
                        }
                    }
                    // INDEX 00 (pregap) and others are intentionally ignored.
                }
                _ => {}
            }
        }
        let final_line = if last_track_line > 0 {
            last_track_line
        } else {
            last_file_line
        };
        flush_file!(final_line);

        if files.is_empty() || !files.iter().any(|f| !f.tracks.is_empty()) {
            return Err(CueParseError::NoTracks);
        }
        let resolved_files = files
            .into_iter()
            .map(|f| CueFile {
                path: f.path,
                format: f.format,
                tracks: f.tracks,
            })
            .collect();
        Ok(CueSheet {
            title,
            performer,
            genre,
            date,
            files: resolved_files,
        })
    }
}

/// Split on CRLF, LF, or CR — CRLF counts as a single line break so
/// diagnostics carry real line numbers for Windows-authored cues.
/// Empty lines are kept (numbering), trailing empty line is dropped.
fn split_lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0usize;
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                out.push(&text[start..i]);
                i += 1;
                if i < bytes.len() && bytes[i] == b'\n' {
                    i += 1;
                }
                start = i;
            }
            b'\n' => {
                out.push(&text[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    if start < bytes.len() {
        out.push(&text[start..]);
    }
    out
}

/// `FILE "name with spaces.flac" WAVE` → `("name with spaces.flac", "WAVE")`
/// `FILE name.wav WAVE` → `("name.wav", "WAVE")`
fn split_file_line(s: &str) -> (String, String) {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('"') {
        if let Some(closing) = rest.find('"') {
            let path = &rest[..closing];
            let after = rest[closing + 1..].trim();
            return (path.to_string(), after.to_string());
        }
        return (rest.to_string(), String::new());
    }
    let (head, tail) = split_keyword(t);
    (head.to_string(), tail.to_string())
}

/// `"MM:SS:FF"` → frame count (1/75 sec). Mirrors Swift: empty components are
/// omitted before the arity check (Swift `split` drops them by default), and
/// minutes are bounded (< 1_000_000) so huge values fail instead of overflowing.
fn parse_timecode(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split(':').filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 {
        return None;
    }
    let m = parse_int(parts[0])?;
    let sec = parse_int(parts[1])?;
    let f = parse_int(parts[2])?;
    if !(0..1_000_000).contains(&m) || !(0..60).contains(&sec) || !(0..75).contains(&f) {
        return None;
    }
    Some((m * 60 + sec) * 75 + f)
}

fn parse_int(s: &str) -> Option<i64> {
    // Swift's Int(String) accepts an optional leading +/-; Rust's i64::from_str
    // does the same. Nothing else (whitespace, grouping) is accepted by either.
    s.parse::<i64>().ok()
}

/// Split off the first whitespace-delimited token. Returns `("", "")` for empty input.
fn split_keyword(s: &str) -> (&str, &str) {
    match s.find([' ', '\t']) {
        None => (s, ""),
        Some(pos) => (&s[..pos], s[pos + 1..].trim()),
    }
}

/// Strip surrounding double quotes if present.
fn unquote(s: &str) -> String {
    let t = s.trim();
    let mut chars = t.chars();
    if let (Some(first), Some(last)) = (chars.next(), t.chars().next_back()) {
        if first == '"' && last == '"' && t.chars().count() >= 2 {
            return t.chars().skip(1).take(t.chars().count() - 2).collect();
        }
    }
    t.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_lines_crlf_counts_once() {
        let lines = split_lines("a\r\nb\rc\nd");
        assert_eq!(lines, vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn split_lines_keeps_empty_for_numbering() {
        let lines = split_lines("a\n\nb");
        assert_eq!(lines, vec!["a", "", "b"]);
    }

    #[test]
    fn split_lines_drops_trailing_empty() {
        assert!(split_lines("a\n").len() == 1);
    }

    #[test]
    fn timecode_bounds() {
        assert_eq!(parse_timecode("00:00:00"), Some(0));
        assert_eq!(parse_timecode("05:32:40"), Some((5 * 60 + 32) * 75 + 40));
        assert_eq!(parse_timecode("99:99:99"), None);
        assert_eq!(parse_timecode("999999:00:00"), Some(999999 * 60 * 75));
        assert_eq!(parse_timecode("1000000:00:00"), None);
        // parses, but overflows — must fail, not panic
        assert_eq!(parse_timecode("922337203685477581:00:00"), None);
    }

    #[test]
    fn file_line_variants() {
        assert_eq!(
            split_file_line("\"name with spaces.flac\" WAVE"),
            ("name with spaces.flac".to_string(), "WAVE".to_string())
        );
        assert_eq!(
            split_file_line("mix.flac WAVE"),
            ("mix.flac".to_string(), "WAVE".to_string())
        );
        assert_eq!(
            split_file_line("\"no-close"),
            ("no-close".to_string(), String::new())
        );
    }

    #[test]
    fn unquote_variants() {
        assert_eq!(unquote(" \"x\" "), "x");
        assert_eq!(unquote("x"), "x");
        assert_eq!(unquote("\""), "\"");
        assert_eq!(unquote("\"\""), "");
    }
}
