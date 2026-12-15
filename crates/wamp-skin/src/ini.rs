//! Generic INI parser used by playlist style and region. Port of
//! `Wamp/Skinning/IniParser.swift` (NSRegularExpression → hand-rolled scans).
//!
//! Parses INI text into `[section: [key: value]]`. All keys lowercased.
//! Handles BOM, CRLF, `;` comments, and quoted values.

use std::collections::HashMap;

pub fn parse(text: &str) -> HashMap<String, HashMap<String, String>> {
    let mut result: HashMap<String, HashMap<String, String>> = HashMap::new();
    let mut section: Option<String> = None;

    let cleaned = text.replace("\r\n", "\n").replace('\u{FEFF}', "");

    for line in cleaned.split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            continue;
        }

        if let Some(name) = parse_section_header(trimmed) {
            let key = name.to_lowercase();
            result.entry(key.clone()).or_default();
            section = Some(key);
        } else if let Some(s) = &section {
            if let Some((key, value)) = parse_property(trimmed) {
                result.entry(s.clone()).or_default().insert(key, value);
            }
        }
    }
    result
}

/// `^\s*\[(.+?)\]\s*$` — section header, non-greedy name.
fn parse_section_header(line: &str) -> Option<String> {
    let inner = line.strip_prefix('[')?;
    let end = inner.rfind(']')?;
    let name = &inner[..end];
    let tail = &inner[end + 1..];
    if !tail.trim().is_empty() || name.trim() != name || name.is_empty() {
        return None;
    }
    Some(name.to_string())
}

/// `^\s*([^;][^=]*?)\s*=\s*(.*?)\s*$` — key must not start with `;`.
fn parse_property(line: &str) -> Option<(String, String)> {
    let eq = line.find('=')?;
    let key_raw = line[..eq].trim_end();
    let value_raw = line[eq + 1..].trim();
    if key_raw.is_empty() || key_raw.starts_with(';') {
        return None;
    }
    let key = key_raw.to_lowercase();
    let mut value = value_raw.to_string();
    // Strip matching surrounding quotes.
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let (first, last) = (bytes[0], bytes[bytes.len() - 1]);
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            value = value[1..value.len() - 1].to_string();
        }
    }
    Some((key, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sections_and_properties() {
        let ini = "[Text]\nNormal=#00FF00\nNormalBG=0,0,0\n;comment\nCurrent = \"#FFFFFF\"\n";
        let map = parse(ini);
        let text = &map["text"];
        assert_eq!(text["normal"], "#00FF00");
        assert_eq!(text["normalbg"], "0,0,0");
        assert_eq!(text["current"], "#FFFFFF");
    }

    #[test]
    fn handles_crlf_bom_and_quotes() {
        let ini = "\u{FEFF}[S]\r\nk = 'v'\r\n";
        let map = parse(ini);
        assert_eq!(map["s"]["k"], "v");
    }

    #[test]
    fn property_before_section_is_ignored() {
        let map = parse("k=v\n[S]\nx=y");
        assert!(!map.get("s").is_none_or(|s| s.contains_key("k")));
    }
}
