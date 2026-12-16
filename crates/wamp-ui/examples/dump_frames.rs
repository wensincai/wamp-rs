//! Dev helper: render the three panels with the built-in skin into PNG files
//! so we can inspect pixel output without a display. Run:
//!   cargo run -p wamp-ui --example dump_frames

use std::path::PathBuf;
use wamp_skin::{Rgb8, SkinParser};
use wamp_ui::viewport::{render_eq, render_main, render_playlist, render_visualizer, UiState};

fn save(fb: &wamp_ui::Framebuffer, name: &str) {
    let mut img = image::RgbaImage::new(fb.width, fb.height);
    for y in 0..fb.height {
        for x in 0..fb.width {
            let p = fb.pixel(x, y);
            img.put_pixel(x, y, image::Rgba([p.r, p.g, p.b, 255]));
        }
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../_prototype")
        .join(name);
    img.save(&out).expect("save png");
    println!("wrote {:?} ({}x{})", out, fb.width, fb.height);
}

fn main() {
    let skin_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../wamp-skin/testdata/base-2.91.wsz");
    let skin = SkinParser::parse_file(skin_path).expect("parse skin");
    let st = UiState {
        time_secs: 65,
        seek_fraction: 0.4,
        volume: 0.75,
        playing: true,
        stereo: true,
        bitrate: 192,
        sample_rate_khz: 44,
        title: "听说？ - 刘若英".into(),
        eq_enabled: true,
        eq_bands: [6.0, 3.0, 0.0, -2.0, 0.0, 4.0, 7.0, 5.0, 2.0, -1.0],
        preamp: 2.0,
        spectrum: vec![
            0.35, 0.5, 0.7, 0.45, 0.6, 0.8, 0.3, 0.55, 0.4, 0.65, 0.5, 0.35, 0.7, 0.45, 0.6, 0.3,
            0.55, 0.4, 0.65, 0.5, 0.35, 0.7, 0.45, 0.6, 0.3, 0.55, 0.4, 0.65, 0.5, 0.35, 0.7, 0.45,
            0.6, 0.3, 0.55, 0.4, 0.65, 0.5, 0.35, 0.7, 0.45, 0.6, 0.3, 0.55, 0.4, 0.65, 0.5, 0.35,
            0.7, 0.45, 0.6, 0.3, 0.55, 0.4, 0.65, 0.5, 0.35, 0.7, 0.45, 0.6, 0.3, 0.55, 0.4, 0.65,
            0.5, 0.35, 0.7, 0.45, 0.6, 0.3, 0.55, 0.4, 0.65, 0.5, 0.35, 0.7,
        ],
        track_rows: vec![
            ("01".into(), "听说？ - 刘若英".into()),
            ("02".into(), "It Must Be - 刘若英".into()),
            ("03".into(), "知道不知道？".into()),
            ("04".into(), "最亮的星光？".into()),
        ],
        selected_row: 1,
        playlist_summary: "4 / 15".into(),
        waveform: (0..1024).map(|i| (i as f32 * 0.08).sin() * 0.8).collect(),
        ..Default::default()
    };
    let _ = Rgb8::TRANSPARENCY_KEY;
    save(&render_main(&skin, &st, 2), "dump_main.png");
    save(&render_eq(&skin, &st, 2), "dump_eq.png");
    save(
        &render_playlist(&skin, &st, 275, 232, 2),
        "dump_playlist.png",
    );
    save(
        &render_visualizer(&skin, &st, 640, 360, 2),
        "dump_visualizer.png",
    );
}
