//! Encoding detection for CUE data. Port of `Wamp/CueSheet/CueDecoder.swift`.
//!
//! Chain:
//! 1. BOM detection (UTF-8, UTF-16LE, UTF-16BE)
//! 2. strict UTF-8
//! 3. statistical guess (`chardetng`), accepted when it lands in the classic
//!    cue charset set {Shift-JIS, windows-1251, windows-1252, ISO-8859-1}
//! 4. strict try-decode candidates in order [Shift-JIS, windows-1251, windows-1252]
//! 5. last-resort lossy windows-1252

use crate::model::CueParseError;
use encoding_rs::{Encoding, SHIFT_JIS, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1251, WINDOWS_1252};

/// The outcome of decoding raw cue bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedCue {
    pub text: String,
    pub encoding: &'static Encoding,
}

/// Decode raw bytes into text using the detection chain.
pub fn decode(data: &[u8]) -> Result<DecodedCue, CueParseError> {
    // --- BOM detection -------------------------------------------------------
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let text = utf8_strict(&data[3..])?;
        return Ok(DecodedCue {
            text,
            encoding: UTF_8,
        });
    }
    if data.starts_with(&[0xFF, 0xFE]) {
        let text = utf16_strict(&data[2..], true)?;
        return Ok(DecodedCue {
            text,
            encoding: UTF_16LE,
        });
    }
    if data.starts_with(&[0xFE, 0xFF]) {
        let text = utf16_strict(&data[2..], false)?;
        return Ok(DecodedCue {
            text,
            encoding: UTF_16BE,
        });
    }

    // --- strict UTF-8 --------------------------------------------------------
    if let Ok(text) = core::str::from_utf8(data) {
        return Ok(DecodedCue {
            text: text.to_owned(),
            encoding: UTF_8,
        });
    }

    // --- statistical guess (Firefox-quality detector, replaces NSString heuristic)
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(data, true);
    let guess = detector.guess(None, true);
    if is_cue_charset(guess) {
        if let Some(decoded) = try_strict(guess, data) {
            return Ok(DecodedCue {
                text: decoded,
                encoding: guess,
            });
        }
    }

    // --- strict candidate chain ----------------------------------------------
    for enc in [SHIFT_JIS, WINDOWS_1251, WINDOWS_1252] {
        if let Some(decoded) = try_strict(enc, data) {
            return Ok(DecodedCue {
                text: decoded,
                encoding: enc,
            });
        }
    }

    // --- last-resort lossy CP-1252 --------------------------------------------
    if let Some(text) = try_strict(WINDOWS_1252, data) {
        return Ok(DecodedCue {
            text,
            encoding: WINDOWS_1252,
        });
    }
    // windows-1252 has 5 unmapped bytes; decode with replacement instead.
    let (text, _, _) = WINDOWS_1252.decode(data);
    Ok(DecodedCue {
        text: text.into_owned(),
        encoding: WINDOWS_1252,
    })
}

fn is_cue_charset(enc: &'static Encoding) -> bool {
    // Latin-1 guesses fall through to the candidate chain, where CP-1252
    // (a superset for printable purposes) or the lossy fallback handles them.
    enc == SHIFT_JIS || enc == WINDOWS_1251 || enc == WINDOWS_1252
}

/// Decode with `enc`, accepting only a clean (no replacement) conversion.
fn try_strict(enc: &'static Encoding, data: &[u8]) -> Option<String> {
    let (cow, _, had_errors) = enc.decode(data);
    if had_errors {
        None
    } else {
        Some(cow.into_owned())
    }
}

fn utf8_strict(data: &[u8]) -> Result<String, CueParseError> {
    core::str::from_utf8(data)
        .map(|s| s.to_owned())
        .map_err(|_| CueParseError::Encoding)
}

fn utf16_strict(data: &[u8], little_endian: bool) -> Result<String, CueParseError> {
    if !data.len().is_multiple_of(2) {
        return Err(CueParseError::Encoding);
    }
    let mut units = Vec::with_capacity(data.len() / 2);
    let mut i = 0;
    while i < data.len() {
        let u = if little_endian {
            u16::from_le_bytes([data[i], data[i + 1]])
        } else {
            u16::from_be_bytes([data[i], data[i + 1]])
        };
        units.push(u);
        i += 2;
    }
    String::from_utf16(&units).map_err(|_| CueParseError::Encoding)
}
