//! Embedded CUESHEET extraction from FLAC metadata. Port of
//! `Wamp/CueSheet/FlacCueExtractor.swift`.
//!
//! Scans FLAC metadata blocks (type 4 = VORBIS_COMMENT) without any external
//! FLAC library — the format subset needed here is tiny.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlacCueExtractorError {
    #[error("file does not begin with the FLAC magic")]
    NotFlac,
    #[error("metadata block length extends past the end of the data")]
    Truncated,
}

/// Returns the value of the `CUESHEET` Vorbis comment in `path`, or `None` if
/// absent. Errors with [`FlacCueExtractorError::NotFlac`] if the file does not
/// begin with the FLAC magic; [`FlacCueExtractorError::Truncated`] if a
/// metadata block's declared length extends past the end of the data.
pub fn extract_cue_sheet(path: impl AsRef<Path>) -> Result<Option<String>, FlacCueExtractorError> {
    let data = std::fs::read(path).map_err(|_| FlacCueExtractorError::NotFlac)?;
    extract_cue_sheet_from_bytes(&data)
}

pub fn extract_cue_sheet_from_bytes(data: &[u8]) -> Result<Option<String>, FlacCueExtractorError> {
    if data.len() < 4 || data[0] != 0x66 || data[1] != 0x4C || data[2] != 0x61 || data[3] != 0x43 {
        return Err(FlacCueExtractorError::NotFlac);
    }
    let mut cursor = 4usize;
    while cursor + 4 <= data.len() {
        let header = data[cursor];
        let is_last = (header & 0x80) != 0;
        let block_type = (header & 0x7F) as usize;
        let len = (data[cursor + 1] as usize) << 16
            | (data[cursor + 2] as usize) << 8
            | data[cursor + 3] as usize;
        cursor += 4;
        if cursor + len > data.len() {
            return Err(FlacCueExtractorError::Truncated);
        }
        let block = &data[cursor..cursor + len];
        cursor += len;

        if block_type == 4 {
            // VORBIS_COMMENT
            if let Some(cue) = parse_vorbis_cue_sheet(block) {
                return Ok(Some(cue));
            }
        }
        if is_last {
            break;
        }
    }
    Ok(None)
}

fn parse_vorbis_cue_sheet(data: &[u8]) -> Option<String> {
    let mut p = 0usize;
    if p + 4 > data.len() {
        return None;
    }
    let vendor_len = read_u32_le(data, p) as usize;
    p += 4;
    if p + vendor_len > data.len() {
        return None;
    }
    p += vendor_len;
    if p + 4 > data.len() {
        return None;
    }
    let count = read_u32_le(data, p) as usize;
    p += 4;
    for _ in 0..count {
        if p + 4 > data.len() {
            return None;
        }
        let len = read_u32_le(data, p) as usize;
        p += 4;
        if p + len > data.len() {
            return None;
        }
        let raw = &data[p..p + len];
        p += len;
        let Ok(s) = core::str::from_utf8(raw) else {
            continue;
        };
        if let Some(eq) = s.find('=') {
            if s[..eq].eq_ignore_ascii_case("CUESHEET") {
                return Some(s[eq + 1..].to_string());
            }
        }
    }
    None
}

fn read_u32_le(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        data[offset],
        data[offset + 1],
        data[offset + 2],
        data[offset + 3],
    ])
}
