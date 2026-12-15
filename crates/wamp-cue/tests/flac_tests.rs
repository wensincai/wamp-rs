//! Tests ported from `WampTests/CueSheet/FlacCueExtractorTests.swift`.
//! Builds minimal synthetic FLAC streams: "fLaC" + STREAMINFO block +
//! a VORBIS_COMMENT block with the given tag list.

use wamp_cue::flac::{extract_cue_sheet_from_bytes, FlacCueExtractorError};

fn uint32_le(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

fn uint24_be(v: u32) -> [u8; 3] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

fn make_flac(comments: &[(&str, &str)]) -> Vec<u8> {
    let mut d: Vec<u8> = Vec::new();
    d.extend_from_slice(&[0x66, 0x4C, 0x61, 0x43]); // "fLaC"

    // STREAMINFO block: type 0, NOT last, length 34, zero payload.
    d.push(0x00);
    d.extend_from_slice(&[0x00, 0x00, 0x22]); // len = 34
    d.extend(std::iter::repeat_n(0u8, 34));

    // VORBIS_COMMENT block, last metadata block.
    let vendor = b"Wamp test";
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(&uint32_le(vendor.len() as u32));
    body.extend_from_slice(vendor);
    body.extend_from_slice(&uint32_le(comments.len() as u32));
    for (k, v) in comments {
        let raw = format!("{}={}", k, v);
        body.extend_from_slice(&uint32_le(raw.len() as u32));
        body.extend_from_slice(raw.as_bytes());
    }

    d.push(0x84); // last=1, type=4
    d.extend_from_slice(&uint24_be(body.len() as u32));
    d.extend_from_slice(&body);
    d
}

#[test]
fn extracts_embedded_cuesheet_from_vorbis_comment() {
    let cue_text = "FILE \"self.flac\" FLAC\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n";
    let flac = make_flac(&[("CUESHEET", cue_text)]);
    let extracted = extract_cue_sheet_from_bytes(&flac).unwrap();
    assert_eq!(extracted.as_deref(), Some(cue_text));
}

#[test]
fn returns_nil_when_no_cuesheet_tag() {
    let flac = make_flac(&[("TITLE", "Foo"), ("ARTIST", "Bar")]);
    let extracted = extract_cue_sheet_from_bytes(&flac).unwrap();
    assert!(extracted.is_none());
}

#[test]
fn throws_for_non_flac_file() {
    let data = b"This is not a FLAC file";
    assert_eq!(
        extract_cue_sheet_from_bytes(data).unwrap_err(),
        FlacCueExtractorError::NotFlac
    );
}

#[test]
fn truncated_metadata_block_is_reported() {
    let mut flac = make_flac(&[("CUESHEET", "x")]);
    // Declare a block length that extends past EOF.
    flac[5] = 0xFF;
    flac[6] = 0xFF;
    flac[7] = 0xFF;
    assert_eq!(
        extract_cue_sheet_from_bytes(&flac).unwrap_err(),
        FlacCueExtractorError::Truncated
    );
}
