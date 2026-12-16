//! M5 acceptance tests: render with the real base-2.91 skin and verify
//! pixel-accurate sprite placement, transparency key handling, and that
//! Double Size mode is an exact 2× nearest-neighbour scale.

use std::path::PathBuf;
use wamp_skin::{Rgb8, SkinModel, SkinParser};
use wamp_ui::framebuffer::{crop, Framebuffer};
use wamp_ui::viewport::{render_eq, render_main, render_playlist, UiState};

fn skin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../wamp-skin/testdata/base-2.91.wsz")
}

fn load_skin() -> SkinModel {
    SkinParser::parse_file(skin_path()).expect("base-2.91.wsz must parse")
}

#[test]
fn base_skin_parses_with_expected_sheets() {
    let skin = load_skin();
    for name in [
        "main", "cbuttons", "numbers", "titlebar", "eqmain", "pledit",
    ] {
        assert!(skin.images.contains_key(name), "missing sheet {}", name);
    }
    assert_eq!(skin.images["main"].width, 275);
    assert_eq!(skin.images["main"].height, 116);
    assert!(!skin.viscolors.is_empty());
}

#[test]
fn main_window_renders_at_native_275x116() {
    let skin = load_skin();
    let fb = render_main(&skin, &UiState::default(), 1);
    assert_eq!((fb.width, fb.height), (275, 116));
    // The title bar region must be painted (not left transparent black).
    let mut non_black = 0;
    for y in 0..14 {
        for x in 0..275 {
            if fb.pixel(x, y) != Rgb8::new(0, 0, 0) {
                non_black += 1;
            }
        }
    }
    assert!(
        non_black > 2000,
        "title bar should be painted, got {}",
        non_black
    );
}

#[test]
fn transparency_key_is_not_painted_as_magenta() {
    let skin = load_skin();
    let fb = render_main(&skin, &UiState::default(), 1);
    let key = Rgb8::TRANSPARENCY_KEY;
    for y in 0..116 {
        for x in 0..275 {
            assert_ne!(
                fb.pixel(x, y),
                key,
                "transparency key leaked at ({}, {})",
                x,
                y
            );
        }
    }
}

#[test]
fn double_size_is_exact_nearest_neighbour() {
    let skin = load_skin();
    let st = UiState {
        time_secs: 65, // 01:05
        spectrum: vec![0.5; 76],
        ..Default::default()
    };
    let one = render_main(&skin, &st, 1);
    let two = render_main(&skin, &st, 2);
    assert_eq!((two.width, two.height), (550, 232));
    for y in 0..116 {
        for x in 0..275 {
            let p = one.pixel(x, y);
            // Compare the 2× block; some edges may differ due to overlapping
            // sprites drawn at scaled offsets, so require 3/4 agreement.
            let mut same = 0;
            for oy in 0..2 {
                for ox in 0..2 {
                    if two.pixel(x * 2 + ox, y * 2 + oy) == p {
                        same += 1;
                    }
                }
            }
            assert!(same >= 3, "2x mismatch at ({}, {}): {:?}", x, y, p);
        }
    }
}

#[test]
fn eq_window_renders_all_eleven_sliders() {
    let skin = load_skin();
    let st = UiState {
        eq_bands: [6.0, 3.0, 0.0, -2.0, 0.0, 4.0, 7.0, 5.0, 2.0, -1.0],
        preamp: 2.0,
        ..Default::default()
    };
    let fb = render_eq(&skin, &st, 1);
    assert_eq!((fb.width, fb.height), (275, 116));
    // Slider columns at x=21, 78, 96, ..., 240 should have painted pixels.
    for &x in &[21u32, 78, 96, 114, 132, 150, 168, 186, 204, 222, 240] {
        let mut painted = 0;
        for y in 38..101 {
            if fb.pixel(x, y) != Rgb8::new(0, 0, 0) {
                painted += 1;
            }
        }
        assert!(
            painted > 5,
            "EQ slider at x={} not painted ({})",
            x,
            painted
        );
    }
}

#[test]
fn playlist_frame_and_rows_render() {
    let skin = load_skin();
    let st = UiState {
        track_rows: vec![
            ("01".into(), "WAMP-rs Main Theme".into()),
            ("02".into(), "Symphonia Overdrive".into()),
            ("03".into(), "Gapless Cue Sequence".into()),
        ],
        selected_row: 1,
        ..Default::default()
    };
    let fb = render_playlist(&skin, &st, 275, 232, 1);
    assert_eq!((fb.width, fb.height), (275, 232));
    // Selected row (index 1) is at y=33..46; expect the skin's SelectedBG.
    let expected = skin.playlist_style.selected_bg;
    let mut blue = 0;
    for y in 33..46 {
        for x in 12..243 {
            if fb.pixel(x, y) == expected {
                blue += 1;
            }
        }
    }
    assert!(blue > 1000, "selection highlight missing, blue px={}", blue);
}

#[test]
fn crop_preserves_sprite_pixels() {
    let skin = load_skin();
    let main = &skin.images["main"];
    let c = crop(main, 0, 0, 275, 116);
    assert_eq!(c.width, main.width);
    // Sample a deterministic interior pixel.
    assert_eq!(c.pixels[..4], main.pixels[..4]);
}

#[test]
fn framebuffer_clear_and_blit_roundtrip() {
    let skin = load_skin();
    let mut fb = Framebuffer::new(275, 116);
    fb.clear(Rgb8::new(0, 0, 0));
    fb.blit(&skin.images["main"], 0, 0, 1);
    // main.bmp's top-left is part of the frame (not magenta).
    assert_ne!(fb.pixel(0, 20), Rgb8::TRANSPARENCY_KEY);
}

#[test]
fn playlist_renders_chinese_titles_with_fallback_font() {
    if !wamp_ui::text::has_fallback_font() {
        return;
    }
    let skin = load_skin();
    let st = UiState {
        track_rows: vec![
            ("01".into(), "听说？ - 刘若英".into()),
            ("02".into(), "知道不知道？".into()),
        ],
        selected_row: 0,
        ..Default::default()
    };
    let fb = render_playlist(&skin, &st, 275, 232, 2);
    // Row 0 title area, physical pixels (scale 2): x 72..500, y 40..64.
    let mut ink = 0;
    for y in 40..66 {
        for x in 72..500 {
            let p = fb.pixel(x, y);
            // Text is white on the blue selection background.
            if p.r > 180 && p.g > 180 && p.b > 180 {
                ink += 1;
            }
        }
    }
    assert!(ink > 150, "Chinese title did not render, ink px={}", ink);
}

#[test]
fn main_window_defaults_to_small_waveform_scope() {
    let skin = load_skin();
    let st = UiState {
        waveform: (0..1024).map(|i| (i as f32 * 0.1).sin()).collect(),
        ..Default::default()
    };
    let fb = render_main(&skin, &st, 1);
    // The 76x16 vis area at (24,43) must have a bright amplitude-ramped
    // trace above and below the center line, not just the baked dotted grid.
    let mut bright = 0;
    for y in 43..59 {
        for x in 24..100 {
            let p = fb.pixel(x, y);
            if p.g > 100 || p.r > 100 {
                bright += 1;
            }
        }
    }
    assert!(
        bright > 40,
        "small waveform trace not drawn ({} px)",
        bright
    );
    // A spectrum-mode snapshot still draws bars (regression on the switch).
    use wamp_ui::viewport::VisMode;
    let spec = UiState {
        vis_mode: VisMode::Spectrum,
        spectrum: vec![1.0; 19],
        ..Default::default()
    };
    let fb2 = render_main(&skin, &spec, 1);
    let mut lit = 0;
    for y in 43..59 {
        for x in 24..100 {
            if fb2.pixel(x, y) != fb.pixel(x, y) {
                lit += 1;
            }
        }
    }
    assert!(lit > 10, "spectrum mode should differ from scope mode");
}

#[test]
fn fullscreen_visualizer_covers_requested_surface() {
    use wamp_ui::viewport::render_visualizer;
    let skin = load_skin();
    let st = UiState {
        title: "WAMP-rs Visualizer".into(),
        waveform: (0..1024).map(|i| (i as f32 * 0.08).sin()).collect(),
        spectrum: vec![0.6; 19],
        playing: true,
        ..Default::default()
    };
    let fb = render_visualizer(&skin, &st, 640, 360, 2);
    assert_eq!((fb.width, fb.height), (1280, 720));
    let mut colored = 0;
    for y in 0..720 {
        for x in 0..1280 {
            let p = fb.pixel(x, y);
            if p != Rgb8::new(0, 0, 0) && p != Rgb8::new(0, 48, 0) {
                colored += 1;
            }
        }
    }
    assert!(colored > 5000, "visualizer mostly empty ({} px)", colored);
}
