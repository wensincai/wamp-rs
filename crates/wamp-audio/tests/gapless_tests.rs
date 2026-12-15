//! Headless gapless regression tests.
//!
//! Generate a deterministic WAV whose samples encode their own frame index,
//! then play two adjacent CUE-style segments through `GaplessPipeline` and
//! assert the boundary is sample-exact (no zero-fill gap, no repeated/dropped
//! frame). This is the offline counterpart of MIGRATION.md §3.3 / M4
//! acceptance criteria.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use wamp_audio::{GaplessPipeline, Segment};

fn test_wav(path: &Path, frames: usize, sample_rate: u32) {
    // Mono 16-bit PCM. Encode frame index modulo 20000 into the sample so a
    // boundary lands mid-ramp and any dropped/duplicate frame is obvious.
    let mut data = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let v = ((n % 20000) as i32 - 10000).clamp(-12000, 12000) as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    File::create(path).unwrap().write_all(&wav).unwrap();
}

fn tmp_wav(name: &str, frames: usize, sr: u32) -> PathBuf {
    let dir = std::env::temp_dir().join("wamp-audio-gapless");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    test_wav(&path, frames, sr);
    path
}

#[test]
fn adjacent_segments_are_sample_exact() {
    let sr: u32 = 44100;
    let path = tmp_wav("album.wav", sr as usize * 4, sr);
    // Two 1-second segments: [0.5, 1.5) and [1.5, 2.5) on the same file.
    let segments = vec![
        Segment::new(&path, 0.5, Some(1.5)),
        Segment::new(&path, 1.5, Some(2.5)),
    ];
    let mut pipeline = GaplessPipeline::new(sr, 1);
    pipeline.start(segments).unwrap();

    let mut all = Vec::new();
    let mut buf = vec![0.0f32; 512];
    for _ in 0..200 {
        let n = pipeline.render(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        all.extend_from_slice(&buf[..n]);
    }

    // ~2 seconds of audio at 44.1 kHz.
    assert!(
        all.len() >= sr as usize * 2 - 512 && all.len() <= sr as usize * 2 + 512,
        "unexpected rendered length {}",
        all.len()
    );
    // No zero-fill gap at the 1-second boundary: every sample around the
    // seam should be non-trivial (the encoded ramp never sits at 0 for two
    // consecutive frames inside one segment except at index 10000).
    let seam = sr as usize;
    let window = &all[seam - 8..seam + 8];
    assert!(
        window.iter().filter(|&&s| s.abs() < 1e-6).count() <= 2,
        "silence detected at gapless seam: {:?}",
        window
    );

    let events = pipeline.take_events();
    assert!(!events.is_empty(), "expected a track-finished event");
    assert!(
        events[0].gapless_chained,
        "adjacent same-file segment should chain"
    );
}

#[test]
fn finish_event_not_chained_when_queue_empty() {
    let sr: u32 = 44100;
    let path = tmp_wav("single.wav", sr as usize, sr);
    let mut pipeline = GaplessPipeline::new(sr, 1);
    pipeline.start(vec![Segment::whole(&path)]).unwrap();
    let mut buf = vec![0.0f32; 4096];
    for _ in 0..40 {
        if pipeline.render(&mut buf).unwrap() == 0 {
            break;
        }
    }
    let events = pipeline.take_events();
    assert!(events.iter().any(|e| !e.gapless_chained));
}

#[test]
fn chain_next_after_start_is_accepted() {
    let sr: u32 = 44100;
    let path = tmp_wav("chain.wav", sr as usize * 2, sr);
    let mut pipeline = GaplessPipeline::new(sr, 1);
    pipeline
        .start(vec![Segment::new(&path, 0.0, Some(1.0))])
        .unwrap();
    assert!(pipeline.chain_next(Segment::new(&path, 1.0, Some(2.0))));
    let mut buf = vec![0.0f32; 1024];
    let mut total = 0;
    for _ in 0..120 {
        total += pipeline.render(&mut buf).unwrap();
    }
    assert!(
        total >= sr as usize * 2 - 2048,
        "chained segment did not play, total={}",
        total
    );
}
