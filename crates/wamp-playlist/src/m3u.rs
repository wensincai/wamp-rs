//! M3U/M3U8/PLS parsing. Port of `Wamp/Models/M3UParser.swift`.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct M3UEntry {
    pub url: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum M3UParseError {
    #[error("could not decode playlist bytes")]
    Encoding,
}

pub struct M3UParser;

impl M3UParser {
    pub fn parse_file(path: impl AsRef<Path>) -> Result<Vec<M3UEntry>, M3UParseError> {
        let path = path.as_ref();
        let data = std::fs::read(path).map_err(|_| M3UParseError::Encoding)?;
        let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();
        Self::parse(&data, &base, &ext)
    }

    pub fn parse(
        data: &[u8],
        base_url: &Path,
        file_extension: &str,
    ) -> Result<Vec<M3UEntry>, M3UParseError> {
        let text = decode(data)?;
        if file_extension.eq_ignore_ascii_case("pls") {
            Ok(parse_pls(&text, base_url))
        } else {
            Ok(parse_text(&text, base_url))
        }
    }
}

// MARK: - Decoding

fn decode(data: &[u8]) -> Result<String, M3UParseError> {
    let body = if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &data[3..]
    } else {
        data
    };
    // Strict UTF-8 first regardless of extension: it rejects ill-formed
    // sequences, so legacy 8-bit files fall through, while modern tools'
    // UTF-8 .m3u files decode correctly. CP-1252 next (superset of
    // Latin-1's printable range), then Latin-1 as the never-failing last
    // resort.
    if let Ok(s) = core::str::from_utf8(body) {
        return Ok(s.to_string());
    }
    let (cow, _, had_errors) = encoding_rs::WINDOWS_1252.decode(body);
    if !had_errors {
        return Ok(cow.into_owned());
    }
    // `encoding_rs` has no bare ISO-8859-1 (WHATWG maps the label to
    // windows-1252). A byte-wise Latin-1 expansion is the never-failing floor.
    Ok(body.iter().map(|&b| b as char).collect())
}

// MARK: - Text parsing

fn parse_text(text: &str, base_url: &Path) -> Vec<M3UEntry> {
    let mut entries: Vec<M3UEntry> = Vec::new();
    let mut pending_duration: Option<f64> = None;
    let mut pending_title: Option<String> = None;

    for raw_line in split_lines(text) {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix('#') {
            if let Some(extinf) = rest.strip_prefix("EXTINF:") {
                let (d, t) = parse_ext_inf(extinf);
                pending_duration = d;
                pending_title = t;
            }
            // All other directives (including #EXTM3U, unknown ones, bare comments) ignored.
            continue;
        }

        // Non-# line → path.
        if let Some(resolved) = resolve_url(line, base_url) {
            entries.push(M3UEntry {
                url: resolved,
                duration: pending_duration,
                title: pending_title.clone(),
            });
        }
        pending_duration = None;
        pending_title = None;
    }
    entries
}

/// PLS is INI-style: `FileN=`, `TitleN=`, `LengthN=` keyed by entry number
/// (any order, case-insensitive). Entries come out sorted by N; `Length` of
/// -1 (unknown / stream) maps to `None`.
fn parse_pls(text: &str, base_url: &Path) -> Vec<M3UEntry> {
    let mut files: Vec<(usize, String)> = Vec::new();
    let mut titles: Vec<(usize, String)> = Vec::new();
    let mut lengths: Vec<(usize, f64)> = Vec::new();

    for raw_line in split_lines(text) {
        let line = raw_line.trim();
        let Some(eq) = line.find('=') else { continue };
        let key = line[..eq].trim().to_lowercase();
        let value = line[eq + 1..].trim();
        if value.is_empty() {
            continue;
        }
        let entry_number = |prefix: &str| -> Option<usize> {
            key.strip_prefix(prefix)
                .and_then(|rest| rest.parse::<usize>().ok())
        };
        if let Some(n) = entry_number("file") {
            files.push((n, value.to_string()));
        } else if let Some(n) = entry_number("title") {
            titles.push((n, value.to_string()));
        } else if let Some(n) = entry_number("length") {
            if let Ok(d) = value.parse::<f64>() {
                if d >= 0.0 {
                    lengths.push((n, d));
                }
            }
        }
    }

    files.sort_by_key(|(n, _)| *n);
    files
        .into_iter()
        .filter_map(|(n, path)| {
            let url = resolve_url(&path, base_url)?;
            let duration = lengths.iter().find(|(m, _)| *m == n).map(|(_, d)| *d);
            let title = titles.iter().find(|(m, _)| *m == n).map(|(_, t)| t.clone());
            Some(M3UEntry {
                url,
                duration,
                title,
            })
        })
        .collect()
}

/// `#EXTINF:<duration>[,<title>]` → (duration?, title?). The part after
/// `EXTINF:` is passed in.
fn parse_ext_inf(after_prefix: &str) -> (Option<f64>, Option<String>) {
    let (duration_str, title_part) = match after_prefix.find(',') {
        Some(pos) => (&after_prefix[..pos], Some(&after_prefix[pos + 1..])),
        None => (after_prefix, None),
    };
    let duration = duration_str
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|d| *d >= 0.0);
    let title = title_part
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    (duration, title)
}

/// Returns `None` for entries that aren't local files (http/https streams
/// etc.). Port of `resolveURL`.
fn resolve_url(path: &str, base_url: &Path) -> Option<PathBuf> {
    if let Some(raw) = path.strip_prefix("file://") {
        // Legacy tools write unencoded file:// URLs (spaces etc.) — strip the
        // scheme and percent-decode the remainder as a plain path.
        let decoded = percent_decode(raw);
        return Some(PathBuf::from(decoded));
    }
    // Any other scheme:// line (http, https, …) is a stream — not supported.
    if has_url_scheme(path) {
        return None;
    }
    if path.starts_with('/') || path.starts_with('\\') {
        return Some(PathBuf::from(path));
    }
    // Windows absolute paths (C:\...).
    if has_windows_drive_prefix(path) {
        return Some(PathBuf::from(path));
    }
    Some(lexical_normalize(&base_url.join(path)))
}

/// `^[A-Za-z][A-Za-z0-9+.-]*://`
fn has_url_scheme(path: &str) -> bool {
    let mut chars = path.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    let mut seen = String::new();
    seen.push(first);
    for c in chars {
        if c == ':' {
            return path[seen.len() + 1..].starts_with("//");
        }
        if !(c.is_ascii_alphanumeric() || c == '+' || c == '.' || c == '-') {
            return false;
        }
        seen.push(c);
    }
    false
}

fn has_windows_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// Lexically resolve `.` and `..` components (port of
/// `.standardizedFileURL`).
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Minimal percent-decoding (%XX) for legacy file:// URLs.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() + 1 && i + 2 < bytes.len() {
            let hex = &s[i + 1..i + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Split on any of CRLF, LF, CR — handling mixed line endings in a single pass.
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
