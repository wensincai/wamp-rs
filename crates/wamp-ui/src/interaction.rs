//! Hit-testing for the three skinned windows.
//!
//! Geometry mirrors the sprite layout in [`crate::viewport`] so a pointer
//! press can be mapped to a semantic [`Hit`] without any windowing or audio
//! types. Coordinates are window-local *logical* skin pixels (0,0 = top-left)
//! with Y pointing down, matching the framebuffer convention.

use crate::window::Panel;

pub const MAIN_W: i32 = 275;
pub const MAIN_H: i32 = 116;
pub const EQ_H: i32 = 116;
pub const PLAYLIST_W: i32 = 275;
pub const PLAYLIST_H: i32 = 232;

pub const PLAYLIST_TOP_H: i32 = 20;
pub const PLAYLIST_BOTTOM_H: i32 = 38;

/// A semantic control under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    None,
    // ---- main window ----
    Prev,
    Play,
    Pause,
    Stop,
    Next,
    Eject,
    Shuffle,
    Repeat,
    EqToggle,
    PlaylistToggle,
    /// The 76×16 visualization area (double-click opens the fullscreen scope).
    VisArea,
    Seek(f32),
    Volume(f32),
    Balance(f32),
    // ---- equalizer ----
    EqOn,
    EqAuto,
    EqPresets,
    /// `index` 0 = preamp, 1..=10 = bands; `gain` in dB (-12..=12).
    EqSlider {
        index: usize,
        gain: f32,
    },
    // ---- playlist ----
    PlAddFile,
    PlRemoveSelected,
    PlSelectAll,
    PlMiscOpts,
    PlListOpts,
    PlMiniPrev,
    PlMiniPlay,
    PlMiniPause,
    PlMiniStop,
    PlMiniNext,
    PlMiniEject,
    PlRow(usize),
}

fn in_rect(x: i32, y: i32, rx: i32, ry: i32, rw: i32, rh: i32) -> bool {
    x >= rx && x < rx + rw && y >= ry && y < ry + rh
}

pub fn hit_main(x: i32, y: i32) -> Hit {
    // Transport row: 22px-wide buttons packed with 1px gaps at x=16+i*23.
    if (88..106).contains(&y) {
        let xs = [16, 39, 62, 85, 108];
        let actions = [Hit::Prev, Hit::Play, Hit::Pause, Hit::Stop, Hit::Next];
        for (x0, hit) in xs.iter().zip(actions.iter()) {
            if in_rect(x, y, *x0, 88, 22, 18) {
                return *hit;
            }
        }
    }
    // Eject: 22×16 at (136, 89).
    if in_rect(x, y, 136, 89, 22, 16) {
        return Hit::Eject;
    }
    // Shuffle (164..210) / repeat (210..238), 15px tall.
    if (89..104).contains(&y) {
        if (164..210).contains(&x) {
            return Hit::Shuffle;
        }
        if (210..238).contains(&x) {
            return Hit::Repeat;
        }
    }
    // Visualization area: 76×16 at (24,43). Kept before the other hit zones
    // so the scope's double-click is not swallowed by a control.
    if in_rect(x, y, 24, 43, 76, 16) {
        return Hit::VisArea;
    }
    // EQ / PL window toggles: 23×12 at (219, 58) / (242, 58).
    if (58..70).contains(&y) {
        if (219..242).contains(&x) {
            return Hit::EqToggle;
        }
        if (242..265).contains(&x) {
            return Hit::PlaylistToggle;
        }
    }
    // Seek bar: 248×10 at (16, 72), thumb 29px wide.
    if in_rect(x, y, 16, 72, 248, 10) {
        let f = ((x - 16) as f32 - 14.0) / (248.0 - 29.0);
        return Hit::Seek(f.clamp(0.0, 1.0));
    }
    // Volume (68×13 at 107,57) and balance (38×13 at 177,57), thumb 14px.
    if (57..70).contains(&y) {
        if (107..175).contains(&x) {
            let f = ((x - 107) as f32 - 7.0) / (68.0 - 14.0);
            return Hit::Volume(f.clamp(0.0, 1.0));
        }
        if (177..215).contains(&x) {
            let f = ((x - 177) as f32 - 7.0) / (38.0 - 14.0);
            return Hit::Balance((f.clamp(0.0, 1.0) * 2.0 - 1.0).clamp(-1.0, 1.0));
        }
    }
    Hit::None
}

/// Vertical EQ slider gain for a pointer Y inside the 63px track at y=38.
pub fn eq_gain_at(y: i32) -> f32 {
    let f = ((y - 38) as f32 - 5.0) / 54.0;
    (12.0 - f.clamp(0.0, 1.0) * 24.0).clamp(-12.0, 12.0)
}

pub fn hit_eq(x: i32, y: i32) -> Hit {
    // ON (14..39) / AUTO (39..71) / PRESETS (217..261) at y=18..30.
    // The 1px source overlap between ON and AUTO is split so both are clickable.
    if (18..30).contains(&y) {
        if (14..39).contains(&x) {
            return Hit::EqOn;
        }
        if (39..71).contains(&x) {
            return Hit::EqAuto;
        }
        if (217..261).contains(&x) {
            return Hit::EqPresets;
        }
    }
    // Sliders: track 14px wide, 63px tall at y=38. Preamp at x=21, bands at
    // x=78+i*18.
    if (38..101).contains(&y) {
        let gain = eq_gain_at(y);
        if (21..35).contains(&x) {
            return Hit::EqSlider { index: 0, gain };
        }
        for i in 0..10i32 {
            let x0 = 78 + i * 18;
            if x >= x0 && x < x0 + 14 {
                return Hit::EqSlider {
                    index: (i + 1) as usize,
                    gain,
                };
            }
        }
    }
    Hit::None
}

pub fn hit_playlist(x: i32, y: i32, width: i32, height: i32, row_count: usize) -> Hit {
    let bottom_top = height - PLAYLIST_BOTTOM_H;
    if y >= bottom_top && y < height {
        let ly = y - bottom_top;
        // Baked bottom-left buttons: 22×18 at local (11,10), (40,10), (69,10), (98,10).
        if (10..28).contains(&ly) {
            if (11..33).contains(&x) {
                return Hit::PlAddFile;
            }
            if (40..62).contains(&x) {
                return Hit::PlRemoveSelected;
            }
            if (69..91).contains(&x) {
                return Hit::PlSelectAll;
            }
            if (98..120).contains(&x) {
                return Hit::PlMiscOpts;
            }
        }
        // LIST OPTS in the bottom-right corner (150px piece at x=width-150):
        // 22×18 at (width-44, local 8).
        if (8..26).contains(&ly) && (width - 44..width - 22).contains(&x) {
            return Hit::PlListOpts;
        }
        // Mini transport icons baked into the BR corner: six 10×10 cells at
        // local x = 3, 13, 23, 33, 43, 53 from x=width-150 and local y=22..32.
        if (22..32).contains(&ly) {
            let x0 = width - 150;
            let cells = [
                Hit::PlMiniPrev,
                Hit::PlMiniPlay,
                Hit::PlMiniPause,
                Hit::PlMiniStop,
                Hit::PlMiniNext,
                Hit::PlMiniEject,
            ];
            for (i, hit) in cells.iter().enumerate() {
                let cx = x0 + 3 + i as i32 * 10;
                if x >= cx && x < cx + 10 {
                    return *hit;
                }
            }
        }
        return Hit::None;
    }

    // Track rows between the side rails, 13px each starting at y=20.
    let list_bottom = height - PLAYLIST_BOTTOM_H;
    if y >= PLAYLIST_TOP_H && y < list_bottom && x >= 12 && x < width - 20 {
        let row = ((y - PLAYLIST_TOP_H) / 13) as usize;
        if row < row_count {
            return Hit::PlRow(row);
        }
    }
    Hit::None
}

/// Dispatch hit-testing for a panel.
pub fn hit(panel: Panel, x: i32, y: i32, width: i32, height: i32, row_count: usize) -> Hit {
    match panel {
        Panel::Main => hit_main(x, y),
        Panel::Eq => hit_eq(x, y),
        Panel::Playlist => hit_playlist(x, y, width, height, row_count),
        // The fullscreen visualizer has no skinned controls; the app handles
        // pointer presses on it directly.
        Panel::Visualizer => Hit::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_transport_buttons_do_not_overlap() {
        assert_eq!(hit_main(20, 92), Hit::Prev);
        assert_eq!(hit_main(42, 92), Hit::Play);
        assert_eq!(hit_main(65, 92), Hit::Pause);
        assert_eq!(hit_main(88, 92), Hit::Stop);
        assert_eq!(hit_main(111, 92), Hit::Next);
        assert_eq!(hit_main(140, 95), Hit::Eject);
        // Gaps between buttons resolve to nothing.
        assert_eq!(hit_main(38, 92), Hit::None);
        assert_eq!(hit_main(61, 92), Hit::None);
    }

    #[test]
    fn main_toggles_and_sliders() {
        assert_eq!(hit_main(170, 95), Hit::Shuffle);
        assert_eq!(hit_main(220, 95), Hit::Repeat);
        assert_eq!(hit_main(225, 62), Hit::EqToggle);
        assert_eq!(hit_main(250, 62), Hit::PlaylistToggle);
        match hit_main(140, 76) {
            Hit::Seek(f) => assert!((f - 0.5).abs() < 0.05, "f={f}"),
            other => panic!("expected seek, got {other:?}"),
        }
        match hit_main(141, 62) {
            Hit::Volume(v) => assert!((v - 0.5).abs() < 0.06, "v={v}"),
            other => panic!("expected volume, got {other:?}"),
        }
        match hit_main(196, 62) {
            Hit::Balance(b) => assert!(b.abs() < 0.1, "b={b}"),
            other => panic!("expected balance, got {other:?}"),
        }
    }

    #[test]
    fn main_visualization_area_is_hittable() {
        assert_eq!(hit_main(24, 43), Hit::VisArea);
        assert_eq!(hit_main(60, 50), Hit::VisArea);
        assert_eq!(hit_main(99, 58), Hit::VisArea);
        // Just outside the 76×16 area falls through to nothing / other hits.
        assert_eq!(hit_main(23, 43), Hit::None);
        assert_eq!(hit_main(100, 58), Hit::None);
    }

    #[test]
    fn eq_buttons_and_sliders() {
        assert_eq!(hit_eq(16, 22), Hit::EqOn);
        assert_eq!(hit_eq(45, 22), Hit::EqAuto);
        assert_eq!(hit_eq(230, 22), Hit::EqPresets);
        match hit_eq(25, 38) {
            Hit::EqSlider { index, gain } => {
                assert_eq!(index, 0);
                assert!(gain > 10.0);
            }
            other => panic!("expected preamp, got {other:?}"),
        }
        match hit_eq(80, 95) {
            Hit::EqSlider { index, gain } => {
                assert_eq!(index, 1);
                assert!(gain < -6.0);
            }
            other => panic!("expected band 1, got {other:?}"),
        }
        // Between sliders.
        assert_eq!(hit_eq(70, 60), Hit::None);
    }

    #[test]
    fn playlist_buttons_rows_and_mini_transport() {
        // Bottom strip y starts at 232-38=194; button row local y=10..28.
        assert_eq!(hit_playlist(15, 210, 275, 232, 5), Hit::PlAddFile);
        assert_eq!(hit_playlist(45, 210, 275, 232, 5), Hit::PlRemoveSelected);
        assert_eq!(hit_playlist(75, 210, 275, 232, 5), Hit::PlSelectAll);
        assert_eq!(hit_playlist(105, 210, 275, 232, 5), Hit::PlMiscOpts);
        assert_eq!(hit_playlist(240, 208, 275, 232, 5), Hit::PlListOpts);
        assert_eq!(hit_playlist(132, 218, 275, 232, 5), Hit::PlMiniPrev);
        assert_eq!(hit_playlist(142, 218, 275, 232, 5), Hit::PlMiniPlay);
        assert_eq!(hit_playlist(182, 218, 275, 232, 5), Hit::PlMiniEject);
        // Rows.
        assert_eq!(hit_playlist(50, 22, 275, 232, 5), Hit::PlRow(0));
        assert_eq!(hit_playlist(50, 36, 275, 232, 5), Hit::PlRow(1));
        assert_eq!(hit_playlist(50, 80, 275, 232, 5), Hit::PlRow(4));
        assert_eq!(hit_playlist(50, 36, 275, 232, 1), Hit::None);
        // Side rails are not rows.
        assert_eq!(hit_playlist(4, 50, 275, 232, 5), Hit::None);
        assert_eq!(hit_playlist(265, 50, 275, 232, 5), Hit::None);
    }
}
