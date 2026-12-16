//! Skin-driven viewport composition for the three Winamp windows.
//!
//! `render_main`, `render_eq` and `render_playlist` produce a `Framebuffer`
//! given a `SkinModel` and a UI state snapshot. No winit/softbuffer types
//! appear here, so rendering is fully headless-testable — M5's acceptance
//! criterion (base-2.91 pixel match) is checked in `tests/render_tests.rs`.

use crate::framebuffer::{draw_time, Framebuffer};
use crate::text::{draw_text, TextStyle};
use wamp_skin::sprites::SpriteKey;
use wamp_skin::{Rgb8, SkinModel};

pub const MAIN_W: u32 = 275;
pub const MAIN_H: u32 = 116;
pub const EQ_H: u32 = 116;
pub const PLAYLIST_W: u32 = 275;

/// What the main window's 76×16 visualization area shows by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VisMode {
    /// Oscilloscope-style time-domain trace (default).
    #[default]
    Waveform,
    /// Classic 19-bar spectrum analyzer.
    Spectrum,
}

/// Snapshot of everything the three windows draw. Kept plain/Copy-friendly
/// so tests can construct it without a live audio engine.
#[derive(Debug, Clone)]
pub struct UiState {
    pub time_secs: u32,
    pub seek_fraction: f32,
    pub volume: f32,  // 0..=1
    pub balance: f32, // -1..=1
    pub playing: bool,
    pub paused: bool,
    pub stereo: bool,
    pub bitrate: u32,
    pub sample_rate_khz: u32,
    pub title: String,
    pub shuffle: bool,
    pub repeat: bool,
    pub repeat_one: bool,
    pub eq_enabled: bool,
    pub eq_auto: bool,
    pub eq_bands: [f32; 10],
    pub preamp: f32,
    pub spectrum: Vec<f32>,
    /// Most recent decoded mono samples (oldest → newest), for the scope.
    pub waveform: Vec<f32>,
    pub vis_mode: VisMode,
    pub track_rows: Vec<(String, String)>, // (number, "title"), duration omitted in compositor
    pub selected_row: usize,
    /// Extra highlighted rows (multi-select); empty falls back to `selected_row`.
    pub selected_rows: Vec<usize>,
    /// Summary shown in the playlist LCD, e.g. `"3 / 12:34"`.
    pub playlist_summary: String,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            time_secs: 0,
            seek_fraction: 0.0,
            volume: 0.75,
            balance: 0.0,
            playing: false,
            paused: false,
            stereo: true,
            bitrate: 0,
            sample_rate_khz: 0,
            title: String::new(),
            shuffle: false,
            repeat: false,
            repeat_one: false,
            eq_enabled: true,
            eq_auto: false,
            eq_bands: [0.0; 10],
            preamp: 0.0,
            spectrum: Vec::new(),
            waveform: Vec::new(),
            vis_mode: VisMode::Waveform,
            track_rows: Vec::new(),
            selected_row: 0,
            selected_rows: Vec::new(),
            playlist_summary: String::new(),
        }
    }
}

fn mmss(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

/// Render the 275×116 main player window.
pub fn render_main(skin: &SkinModel, state: &UiState, scale: u32) -> Framebuffer {
    let mut fb = Framebuffer::new(MAIN_W * scale, MAIN_H * scale);
    let s = scale;

    // Background + title bar (active by default)
    fb.blit_sprite(&skin.images, SpriteKey::MainBackground, 0, 0, s);
    fb.blit_sprite(&skin.images, SpriteKey::TitleBarActive, 0, 0, s);

    // Seven-segment time (28px wide from x=39)
    let t = mmss(state.time_secs);
    let digits: Vec<u8> = t
        .chars()
        .filter_map(|c| c.to_digit(10).map(|d| d as u8))
        .collect();
    // Draw each digit via the numbers sprite sheet when available, else segments.
    if skin.images.contains_key("numbers") {
        let mut x = 39i32 * s as i32;
        for (i, d) in digits.iter().enumerate() {
            if i == 2 {
                // colon: two small squares (Webamp main-window.css time layout)
                fb.fill_rect(x + 3 * s as i32, 6 * s as i32, s, s, Rgb8::new(0, 176, 0));
                fb.fill_rect(x + 3 * s as i32, 9 * s as i32, s, s, Rgb8::new(0, 176, 0));
                x += 5 * s as i32;
            }
            fb.blit_sprite(&skin.images, SpriteKey::Digit(*d), x, 26 * s as i32, s);
            x += 9 * s as i32;
        }
    } else {
        draw_time(
            &mut fb,
            39 * s as i32,
            26 * s as i32,
            &t,
            Rgb8::new(0, 224, 0),
            Rgb8::new(0, 40, 0),
            s,
        );
    }

    // Visualization area (76×16 at x=24,y=43): small oscilloscope trace by
    // default, classic spectrum bars when switched. Double-clicking this
    // area opens the fullscreen visualizer (see `render_visualizer`).
    draw_visualization(&mut fb, skin, state, s);

    // Mono / stereo indicators (Webamp coords: stereo x=239, mono x=212, y=41)
    let stereo_key = if state.stereo {
        SpriteKey::Stereo { active: true }
    } else {
        SpriteKey::Stereo { active: false }
    };
    let mono_key = if state.stereo {
        SpriteKey::Mono { active: false }
    } else {
        SpriteKey::Mono { active: true }
    };
    fb.blit_sprite(&skin.images, stereo_key, 239 * s as i32, 41 * s as i32, s);
    fb.blit_sprite(&skin.images, mono_key, 212 * s as i32, 41 * s as i32, s);

    // Seek bar + thumb
    fb.blit_sprite(
        &skin.images,
        SpriteKey::SeekBackground,
        16 * s as i32,
        72 * s as i32,
        s,
    );
    let thumb_x = 16.0 + state.seek_fraction.clamp(0.0, 1.0) * (248.0 - 29.0);
    fb.blit_sprite(
        &skin.images,
        SpriteKey::SeekThumb { pressed: false },
        (thumb_x as i32) * s as i32,
        72 * s as i32,
        s,
    );

    // Volume / balance backgrounds (28 discrete sprite variants)
    let vol_pos = (state.volume.clamp(0.0, 1.0) * 27.0).round() as u8;
    let bal_pos = ((state.balance.clamp(-1.0, 1.0) + 1.0) / 2.0 * 27.0).round() as u8;
    fb.blit_sprite(
        &skin.images,
        SpriteKey::VolumeBackground { position: vol_pos },
        107 * s as i32,
        57 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::VolumeThumb { pressed: false },
        (107 + vol_pos * 2) as i32 * s as i32,
        58 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::BalanceBackground { position: bal_pos },
        177 * s as i32,
        57 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::BalanceThumb { pressed: false },
        (177 + bal_pos) as i32 * s as i32,
        58 * s as i32,
        s,
    );

    // Transport buttons
    let play_pressed = state.playing && !state.paused;
    let pause_pressed = state.paused;
    let xs = [16i32, 39, 62, 85, 108];
    let keys = [
        SpriteKey::Previous { pressed: false },
        SpriteKey::Play {
            pressed: play_pressed,
        },
        SpriteKey::Pause {
            pressed: pause_pressed,
        },
        SpriteKey::Stop { pressed: false },
        SpriteKey::Next { pressed: false },
    ];
    for (x, k) in xs.iter().zip(keys.iter()) {
        fb.blit_sprite(&skin.images, *k, *x * s as i32, 88 * s as i32, s);
    }
    fb.blit_sprite(
        &skin.images,
        SpriteKey::Eject { pressed: false },
        136 * s as i32,
        89 * s as i32,
        s,
    );

    // Shuffle / repeat / EQ / PL toggles
    fb.blit_sprite(
        &skin.images,
        SpriteKey::ShuffleButton {
            active: state.shuffle,
            pressed: false,
        },
        164 * s as i32,
        89 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::RepeatButton {
            active: state.repeat,
            pressed: false,
        },
        210 * s as i32,
        89 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::EqToggleButton {
            active: true,
            pressed: false,
        },
        219 * s as i32,
        58 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::PlToggleButton {
            active: true,
            pressed: false,
        },
        242 * s as i32,
        58 * s as i32,
        s,
    );

    // LCD track title drawn with bitmap text sheet when present.
    if skin.images.contains_key("text") {
        draw_text(
            &mut fb,
            skin,
            &state.title,
            111 * s as i32,
            25 * s as i32,
            TextStyle {
                scale: s,
                color: skin.playlist_style.normal,
                clip_right: 268 * s as i32,
            },
        );
    }

    fb
}

/// Green → yellow → red amplitude ramp for the oscilloscope trace.
///
/// `viscolor.txt` is a spectrum-bar palette whose first entries can be black
/// (they are used for the analyzer background), so it is unsuitable as an
/// amplitude ramp: quiet samples would silently vanish and text drawn in
/// `viscolors[0]` would be invisible.
fn scope_palette() -> Vec<Rgb8> {
    (0..24)
        .map(|i| {
            let t = i as f32 / 23.0;
            if t < 0.5 {
                let u = t / 0.5;
                Rgb8::new((240.0 * u) as u8, 226, 0)
            } else {
                let v = (t - 0.5) / 0.5;
                Rgb8::new(240, (226.0 * (1.0 - v)) as u8, 0)
            }
        })
        .collect()
}

fn vis_palette(skin: &SkinModel) -> Vec<Rgb8> {
    if skin.viscolors.is_empty() {
        vec![
            Rgb8::new(0, 192, 0),
            Rgb8::new(224, 224, 0),
            Rgb8::new(224, 0, 0),
        ]
    } else {
        skin.viscolors.clone()
    }
}

fn palette_at(palette: &[Rgb8], t: f32) -> Rgb8 {
    let i = (t.clamp(0.0, 1.0) * (palette.len() - 1) as f32).round() as usize;
    palette[i.min(palette.len() - 1)]
}

/// Dispatch the 76×16 main-window visualization area.
fn draw_visualization(fb: &mut Framebuffer, skin: &SkinModel, state: &UiState, scale: u32) {
    match state.vis_mode {
        VisMode::Spectrum => draw_spectrum(fb, skin, state, scale),
        VisMode::Waveform => draw_waveform(
            fb,
            &scope_palette(),
            &state.waveform,
            WaveformArea {
                x0: 24,
                y0: 43,
                w: 76,
                h: 16,
                scale,
            },
        ),
    }
}

/// Where an oscilloscope trace is drawn, in logical skin pixels.
struct WaveformArea {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    scale: u32,
}

/// Oscilloscope trace: one min/max envelope column per logical pixel.
///
/// Coordinates are logical skin pixels; `scale` is the integer HiDPI factor.
/// The center line stays faintly visible during silence so the scope never
/// looks broken, and the trace colour follows an amplitude ramp.
fn draw_waveform(fb: &mut Framebuffer, palette: &[Rgb8], samples: &[f32], area: WaveformArea) {
    let WaveformArea {
        x0,
        y0,
        w,
        h,
        scale,
    } = area;
    let s = scale.max(1) as i32;
    let center = y0 + h / 2;
    let dim = Rgb8::new(0, 64, 0);
    fb.fill_rect(
        x0 * s,
        center * s,
        (w.max(0) as u32) * s as u32,
        s as u32,
        dim,
    );
    if samples.is_empty() || w <= 0 || h <= 0 {
        return;
    }
    let half = (h / 2).max(1) as f32;
    for col in 0..w {
        let start = col as usize * samples.len() / w as usize;
        let end = ((col + 1) as usize * samples.len() / w as usize).max(start + 1);
        let end = end.min(samples.len());
        let mut lo = 0.0f32;
        let mut hi = 0.0f32;
        for &v in &samples[start..end] {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let amp = lo.abs().max(hi.abs()).clamp(0.0, 1.0);
        let top = center as f32 - hi.clamp(-1.0, 1.0) * half;
        let bottom = center as f32 - lo.clamp(-1.0, 1.0) * half;
        let yt = top.round().max(y0 as f32).min((y0 + h - 1) as f32) as i32;
        let yb = bottom.round().max(yt as f32).min((y0 + h - 1) as f32) as i32;
        let col_px = (x0 + col) * s;
        fb.fill_rect(
            col_px,
            yt * s,
            s as u32,
            ((yb - yt + 1).max(1) as u32) * s as u32,
            palette_at(palette, amp),
        );
    }
}

fn draw_spectrum(fb: &mut Framebuffer, skin: &SkinModel, state: &UiState, scale: u32) {
    let bars = state.spectrum.len().min(76);
    let colors = &skin.viscolors;
    let palette = if colors.is_empty() {
        vec![Rgb8::new(0, 192, 0), Rgb8::new(224, 224, 0)]
    } else {
        colors.clone()
    };
    let band_w = 76.0 / bars.max(1) as f32;
    for i in 0..bars {
        let v = state.spectrum[i].clamp(0.0, 1.0);
        let h = (v * 16.0).round() as u32;
        for row in 0..h {
            let ci = ((row as f32 / 16.0 * (palette.len() - 1) as f32).round() as usize)
                .min(palette.len() - 1);
            let col = palette[ci];
            let x0 = (24.0 + i as f32 * band_w) as i32 * scale as i32;
            let x1 = (24.0 + (i + 1) as f32 * band_w) as i32 * scale as i32;
            let y = (43 + 15 - row) as i32 * scale as i32;
            for x in x0..x1 {
                for oy in 0..scale {
                    fb.put_pixel(x, y + oy as i32, col);
                }
            }
        }
    }
}

/// Render the 275×116 EQ window.
pub fn render_eq(skin: &SkinModel, state: &UiState, scale: u32) -> Framebuffer {
    let mut fb = Framebuffer::new(MAIN_W * scale, EQ_H * scale);
    let s = scale;
    fb.blit_sprite(&skin.images, SpriteKey::EqBackground, 0, 0, s);
    fb.blit_sprite(
        &skin.images,
        SpriteKey::EqTitleBar { active: true },
        0,
        0,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::EqOnButton {
            active: state.eq_enabled,
            pressed: false,
        },
        14 * s as i32,
        18 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::EqAutoButton {
            active: state.eq_auto,
            pressed: false,
        },
        39 * s as i32,
        18 * s as i32,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::EqPresetsButton { pressed: false },
        217 * s as i32,
        18 * s as i32,
        s,
    );

    // 11 vertical sliders: preamp + 10 bands, at y=38, x=21 then 78+i*18.
    let mut vals = Vec::with_capacity(11);
    vals.push(state.preamp);
    vals.extend_from_slice(&state.eq_bands);
    for (i, &v) in vals.iter().enumerate() {
        let x = if i == 0 { 21 } else { 78 + (i - 1) * 18 };
        // gain -12..+12 dB -> position 0..27 (0 = +12 at top)
        let pos = ((12.0 - v.clamp(-12.0, 12.0)) / 24.0 * 27.0).round() as u8;
        fb.blit_sprite(
            &skin.images,
            SpriteKey::EqSliderBackground { position: pos },
            x as i32 * s as i32,
            38 * s as i32,
            s,
        );
        fb.blit_sprite(
            &skin.images,
            SpriteKey::EqSliderThumb { pressed: false },
            x as i32 * s as i32,
            (38 + pos * 2) as i32 * s as i32,
            s,
        );
    }

    fb
}

/// Render a playlist window sized `width × height`.
///
/// Layout follows the classic `pledit.bmp` frame: 20px title row (25px
/// corners + tiled strip + centered 100px title sprite), 12px left / 20px
/// right tiled side rails, and a 38px bottom strip made of the two baked
/// corner pieces (125px + 150px, which already contain the ADD/REM/SEL/
/// MISC buttons, LIST OPTS and the mini transport icons). The track list
/// fills the rectangle between the rails and is painted with the skin's
/// `pledit.txt` background/selection colors.
pub fn render_playlist(
    skin: &SkinModel,
    state: &UiState,
    width: u32,
    height: u32,
    scale: u32,
) -> Framebuffer {
    let mut fb = Framebuffer::new(width * scale, height * scale);
    let s = scale;
    let si = s as i32;
    let w = width as i32;
    let h = height as i32;
    const TOP_H: i32 = 20;
    const BOTTOM_H: i32 = 38;
    const LEFT_W: i32 = 12;
    const RIGHT_W: i32 = 20;
    const ROW_H: i32 = 13;

    let list_x = LEFT_W;
    let list_y = TOP_H;
    let list_w = (w - LEFT_W - RIGHT_W).max(0);
    let list_bottom = (h - BOTTOM_H).max(list_y);
    let list_h = list_bottom - list_y;

    // Track-list background (pledit.txt NormalBG; classic black by default).
    if list_w > 0 && list_h > 0 {
        fb.fill_rect(
            list_x * si,
            list_y * si,
            list_w as u32 * s,
            list_h as u32 * s,
            skin.playlist_style.normal_bg,
        );
    }

    // Top row: corners + tiled title strip, then the centered title piece on
    // top (so tile overshoot at the edges is covered cleanly).
    fb.blit_sprite(
        &skin.images,
        SpriteKey::PlaylistTopLeftCorner { active: true },
        0,
        0,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::PlaylistTopRightCorner { active: true },
        (w - 25).max(0) * si,
        0,
        s,
    );
    let mut x = 25;
    while x < w - 25 {
        fb.blit_sprite(
            &skin.images,
            SpriteKey::PlaylistTopTile { active: true },
            x * si,
            0,
            s,
        );
        x += 25;
    }
    let title_x = ((w - 100) / 2).max(0);
    fb.blit_sprite(
        &skin.images,
        SpriteKey::PlaylistTopTitleBar { active: true },
        title_x * si,
        0,
        s,
    );

    // Side rails: 29px strips tiled from below the title bar to the bottom
    // strip. The bottom strip is drawn afterwards and covers any overshoot.
    let mut y = TOP_H;
    while y < h - BOTTOM_H {
        fb.blit_sprite(&skin.images, SpriteKey::PlaylistLeftTile, 0, y * si, s);
        fb.blit_sprite(
            &skin.images,
            SpriteKey::PlaylistRightTile,
            (w - 20).max(0) * si,
            y * si,
            s,
        );
        y += 29;
    }

    // Bottom strip: two baked pieces, 125px + 150px = full width.
    let bottom_y = (h - BOTTOM_H).max(0) * si;
    fb.blit_sprite(
        &skin.images,
        SpriteKey::PlaylistBottomLeftCorner,
        0,
        bottom_y,
        s,
    );
    fb.blit_sprite(
        &skin.images,
        SpriteKey::PlaylistBottomRightCorner,
        (w - 150).max(0) * si,
        bottom_y,
        s,
    );

    // Track rows inside the list area.
    let max_rows = (list_h / ROW_H).max(0) as usize;
    let count = state.track_rows.len().min(max_rows);
    for r in 0..count {
        let ry = list_y + r as i32 * ROW_H;
        let selected = if state.selected_rows.is_empty() {
            state.selected_row == r
        } else {
            state.selected_rows.contains(&r)
        };
        if selected {
            fb.fill_rect(
                list_x * si,
                ry * si,
                list_w as u32 * s,
                ROW_H as u32 * s,
                skin.playlist_style.selected_bg,
            );
        }
        let (num, title) = &state.track_rows[r];
        let row_color = if selected {
            skin.playlist_style.current
        } else {
            skin.playlist_style.normal
        };
        let clip_right = (list_x + list_w - 1) * si;
        let style = TextStyle {
            scale: s,
            color: row_color,
            clip_right,
        };
        draw_text(&mut fb, skin, num, (list_x + 2) * si, ry * si, style);
        draw_text(&mut fb, skin, title, (list_x + 24) * si, ry * si, style);
    }

    // Running-time summary inside the bottom-right LCD (Webamp: 7px from
    // the 150px corner's left edge, 10px below its top edge).
    if !state.playlist_summary.is_empty() {
        let tx = (w - 150 + 7).max(0) * si;
        let ty = ((h - BOTTOM_H) + 8).max(0) * si;
        draw_text(
            &mut fb,
            skin,
            &state.playlist_summary,
            tx,
            ty,
            TextStyle {
                scale: s,
                color: skin.playlist_style.normal,
                clip_right: w * si,
            },
        );
    }

    fb
}

/// Render a fullscreen oscilloscope / spectrum window.
///
/// Opened by double-clicking the main window's small visualization area.
/// `width`/`height` are logical pixels supplied by the window shell (the
/// display size divided by the integer HiDPI scale); the framebuffer is
/// `width * scale` by `height * scale` physical pixels.
pub fn render_visualizer(
    skin: &SkinModel,
    state: &UiState,
    width: u32,
    height: u32,
    scale: u32,
) -> Framebuffer {
    let s = scale.max(1) as i32;
    let w = width as i32;
    let h = height as i32;
    let mut fb = Framebuffer::new(width * scale.max(1), height * scale.max(1));
    fb.clear(Rgb8::new(0, 0, 0));
    let palette = vis_palette(skin);
    let scope = scope_palette();

    // Faint dotted grid, matching the classic analyzer background.
    let grid = Rgb8::new(0, 48, 0);
    let mut gy = 0;
    while gy < h {
        let mut gx = 0;
        while gx < w {
            fb.fill_rect(gx * s, gy * s, s as u32, s as u32, grid);
            gx += 16;
        }
        gy += 16;
    }

    let pad = 24;
    let title_scale = scale.max(1) * 2;
    let text_scale = scale.max(1);
    draw_text(
        &mut fb,
        skin,
        &state.title,
        pad * s,
        12 * s,
        TextStyle {
            scale: title_scale,
            color: palette_at(&scope, 0.0),
            clip_right: (w - pad) * s,
        },
    );
    let status = if state.paused {
        "PAUSED"
    } else if state.playing {
        "PLAYING"
    } else {
        "STOPPED"
    };
    let info = format!(
        "{}   {} kbps   {} kHz   {}",
        mmss(state.time_secs),
        state.bitrate,
        state.sample_rate_khz,
        status
    );
    draw_text(
        &mut fb,
        skin,
        &info,
        pad * s,
        44 * s,
        TextStyle {
            scale: text_scale,
            color: Rgb8::new(0, 160, 0),
            clip_right: (w - pad) * s,
        },
    );

    // Main scope: as wide as the display, most of its height.
    let scope_y = 60;
    let scope_h = (h - scope_y - 110).max(40);
    draw_waveform(
        &mut fb,
        &scope,
        &state.waveform,
        WaveformArea {
            x0: pad,
            y0: scope_y,
            w: (w - 2 * pad).max(1),
            h: scope_h,
            scale: scale.max(1),
        },
    );
    // Scope frame + center marker.
    let frame = Rgb8::new(0, 96, 0);
    fb.fill_rect(
        pad * s,
        scope_y * s,
        ((w - 2 * pad).max(1) as u32) * s as u32,
        s as u32,
        frame,
    );
    fb.fill_rect(
        pad * s,
        (scope_y + scope_h) * s,
        ((w - 2 * pad).max(1) as u32) * s as u32,
        s as u32,
        frame,
    );

    // Spectrum strip below the scope: magnified version of the 19 bars.
    let spec_y = scope_y + scope_h + 18;
    let spec_h = (h - spec_y - 40).max(16);
    let bars = state.spectrum.len().min(76);
    if bars > 0 {
        let bw = (w - 2 * pad) as f32 / bars as f32;
        for i in 0..bars {
            let v = state.spectrum[i].clamp(0.0, 1.0);
            let bh = (v * spec_h as f32).round().max(0.0) as u32;
            if bh == 0 {
                continue;
            }
            let bx = (pad as f32 + i as f32 * bw).round() as i32;
            let by = spec_y + spec_h - bh as i32;
            let col = palette_at(&palette, v);
            fb.fill_rect(
                bx * s,
                by * s,
                (bw.round().max(1.0) as u32) * s as u32,
                bh * s as u32,
                col,
            );
        }
    }

    draw_text(
        &mut fb,
        skin,
        "DOUBLE-CLICK OR ESC TO EXIT   /   SPACE TO PLAY OR PAUSE",
        pad * s,
        (h - 28) * s,
        TextStyle {
            scale: text_scale,
            color: Rgb8::new(0, 128, 0),
            clip_right: (w - pad) * s,
        },
    );
    fb
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_skin() -> SkinModel {
        SkinModel {
            images: Default::default(),
            viscolors: vec![Rgb8::new(0, 192, 0), Rgb8::new(224, 224, 0)],
            playlist_style: Default::default(),
            main_window_region: None,
            eq_graph_line_colors: Vec::new(),
            eq_preamp_line_color: Rgb8::new(0, 255, 0),
        }
    }

    #[test]
    fn render_main_dimensions() {
        let fb = render_main(&empty_skin(), &UiState::default(), 1);
        assert_eq!((fb.width, fb.height), (MAIN_W, MAIN_H));
        let fb2 = render_main(&empty_skin(), &UiState::default(), 2);
        assert_eq!((fb2.width, fb2.height), (MAIN_W * 2, MAIN_H * 2));
    }

    #[test]
    fn mmss_formats() {
        assert_eq!(mmss(0), "00:00");
        assert_eq!(mmss(65), "01:05");
        assert_eq!(mmss(3599), "59:59");
    }

    #[test]
    fn render_eq_dimensions() {
        let fb = render_eq(&empty_skin(), &UiState::default(), 1);
        assert_eq!((fb.width, fb.height), (275, 116));
    }

    #[test]
    fn render_playlist_selection_row() {
        let skin = empty_skin();
        let st = UiState {
            track_rows: vec![
                ("01".into(), "Track A".into()),
                ("02".into(), "Track B".into()),
            ],
            selected_row: 1,
            ..Default::default()
        };
        let fb = render_playlist(&skin, &st, 275, 232, 1);
        assert_eq!((fb.width, fb.height), (275, 232));
        // second row starts at y=20+13=33, x=12 -> selection blue (style default)
        assert_eq!(fb.pixel(12, 38), Rgb8::new(0, 0, 255));
    }

    #[test]
    fn spectrum_draws_from_palette() {
        let skin = empty_skin();
        let st = UiState {
            spectrum: vec![1.0; 76],
            vis_mode: VisMode::Spectrum,
            ..Default::default()
        };
        let fb = render_main(&skin, &st, 1);
        // brightest bar top uses last palette color (yellow)
        assert_eq!(fb.pixel(24, 43), Rgb8::new(224, 224, 0));
    }

    #[test]
    fn glyph_cells_match_text_sheet_layout() {
        // Row 0 = a-z, lowercase canonical, uppercase input folded.
        assert_eq!(crate::text::glyph_cell('a'), Some((0, 0)));
        assert_eq!(crate::text::glyph_cell('A'), Some((0, 0)));
        assert_eq!(crate::text::glyph_cell('z'), Some((0, 25)));
        assert_eq!(crate::text::glyph_cell(' '), Some((0, 30)));
        // Row 1 = digits + punctuation.
        assert_eq!(crate::text::glyph_cell('0'), Some((1, 0)));
        assert_eq!(crate::text::glyph_cell('9'), Some((1, 9)));
        assert_eq!(crate::text::glyph_cell('-'), Some((1, 15)));
        // Row 2 = å ö ä ? *.
        assert_eq!(crate::text::glyph_cell('?'), Some((2, 3)));
        // Accented Latin letters fall back to their base letter.
        assert_eq!(crate::text::glyph_cell('é'), Some((0, 4)));
        assert_eq!(crate::text::glyph_cell('Ü'), Some((0, 20)));
        // Unknown glyphs are skipped (advance-only).
        assert_eq!(crate::text::glyph_cell('€'), None);
    }
}
