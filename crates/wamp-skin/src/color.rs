//! Color type shared by skin style data. Replaces NSColor with a plain sRGB
//! 8-bit triple — the skin format only ever carries 24-bit colors.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb8 {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Winamp's transparency key color.
    pub const TRANSPARENCY_KEY: Rgb8 = Rgb8::new(255, 0, 255);

    pub fn is_transparency_key(self) -> bool {
        self == Self::TRANSPARENCY_KEY
    }

    /// Normalize `"00FF00"`, `"#00FF00"`, or `"#00FF00FF"` → RGB.
    /// Port of `PlaylistStyleParser.parseColor`.
    pub fn parse_hex(value: &str) -> Option<Rgb8> {
        let hex = value.trim();
        if hex.is_empty() {
            return None;
        }
        let with_hash = if hex.starts_with('#') {
            hex
        } else {
            &format!("#{}", hex)
        };
        let mut s: &str = with_hash;
        if s.len() > 7 {
            s = &s[..7];
        }
        let digits = s.strip_prefix('#')?;
        if digits.len() != 6 {
            return None;
        }
        let rgb = u32::from_str_radix(digits, 16).ok()?;
        Some(Rgb8::new(
            ((rgb >> 16) & 0xFF) as u8,
            ((rgb >> 8) & 0xFF) as u8,
            (rgb & 0xFF) as u8,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex_variants() {
        assert_eq!(Rgb8::parse_hex("00FF00"), Some(Rgb8::new(0, 255, 0)));
        assert_eq!(Rgb8::parse_hex("#00FF00"), Some(Rgb8::new(0, 255, 0)));
        assert_eq!(Rgb8::parse_hex("#00FF00FF"), Some(Rgb8::new(0, 255, 0)));
        assert_eq!(Rgb8::parse_hex(""), None);
        assert_eq!(Rgb8::parse_hex("#GGGGGG"), None);
        assert_eq!(Rgb8::parse_hex("#12345"), None);
    }
}
