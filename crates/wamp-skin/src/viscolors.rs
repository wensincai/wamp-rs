//! viscolor.txt palette parser. Port of `Wamp/Skinning/ViscolorsParser.swift`.

use crate::color::Rgb8;
use crate::style::DEFAULT_VISCOLORS;

/// Parses viscolor.txt into 24 colors. Missing/invalid lines fall back to
/// defaults.
///
/// Colors are assigned in the order valid color lines appear, not by raw line
/// index — real-world viscolor.txt files open with comment or blank lines,
/// which would otherwise shift the whole palette.
pub fn parse_viscolors(text: &str) -> Vec<Rgb8> {
    let mut colors: Vec<Rgb8> = DEFAULT_VISCOLORS.to_vec();
    // Normalize CRLF and bare CR before splitting, so CRLF files produce one
    // line per entry (not zero, not two).
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut color_index = 0usize;
    for line in normalized.split('\n') {
        if color_index >= 24 {
            break;
        }
        let s = line.trim_start();
        if let Some(rgb) = parse_color_line(s) {
            colors[color_index] = rgb;
            color_index += 1;
        }
    }
    colors
}

/// `^\s*(\d+)\s*,?\s*(\d+)\s*,?\s*(\d+)` — leading R,G,B integers.
fn parse_color_line(s: &str) -> Option<Rgb8> {
    let mut chars = s.char_indices();
    let first_len = digits_len(s)?;
    let r = &s[..first_len];
    let mut pos = first_len;
    // optional comma + whitespace
    let rest = &s[pos..];
    pos += rest.len()
        - rest
            .trim_start_matches(|c: char| c.is_whitespace() || c == ',')
            .len();
    let _ = chars.next();
    let g_start = pos;
    let g_len = digits_len(&s[g_start..])?;
    let g = &s[g_start..g_start + g_len];
    pos = g_start + g_len;
    let rest = &s[pos..];
    pos += rest.len()
        - rest
            .trim_start_matches(|c: char| c.is_whitespace() || c == ',')
            .len();
    let b_start = pos;
    let b_len = digits_len(&s[b_start..])?;
    let b = &s[b_start..b_start + b_len];

    let r: u8 = r.parse().ok()?;
    let g: u8 = g.parse().ok()?;
    let b: u8 = b.parse().ok()?;
    Some(Rgb8::new(r, g, b))
}

fn digits_len(s: &str) -> Option<usize> {
    let len = s.chars().take_while(|c| c.is_ascii_digit()).count();
    if len == 0 {
        None
    } else {
        Some(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_when_no_valid_lines() {
        let colors = parse_viscolors("; comment\n\nnothing here");
        assert_eq!(colors, DEFAULT_VISCOLORS.to_vec());
    }

    #[test]
    fn assigns_in_order_of_valid_lines() {
        let text = "; skin by someone\n24, 33, 41\n255,0,255\n";
        let colors = parse_viscolors(text);
        assert_eq!(colors[0], Rgb8::new(24, 33, 41));
        assert_eq!(colors[1], Rgb8::new(255, 0, 255));
        // rest are defaults
        assert_eq!(colors[2], DEFAULT_VISCOLORS[2]);
    }

    #[test]
    fn handles_crlf_and_commaless() {
        // Winamp-era editors write CRLF and some omit commas.
        let text = "1,2,3\r\n10 20 30\r\n";
        let colors = parse_viscolors(text);
        assert_eq!(colors[0], Rgb8::new(1, 2, 3));
        assert_eq!(colors[1], Rgb8::new(10, 20, 30));
    }

    #[test]
    fn caps_at_24() {
        let text: String = (0..40).map(|i| format!("{},0,0\n", i)).collect();
        let colors = parse_viscolors(&text);
        assert_eq!(colors.len(), 24);
    }
}
