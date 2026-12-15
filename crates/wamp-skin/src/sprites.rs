//! Sprite coordinate catalog. Ported from `Wamp/Skinning/SpriteCatalog.swift`
//! (originally ported from webamp `skinSprites.ts`). Only the subset used by
//! wamp's UI.
//!
//! All rects are Winamp coordinates: Y-down, as sliced from the sheet image.

/// Rectangle in a sprite sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl SpriteRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Sheet + rect pair identifying one sprite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpriteInfo {
    /// Sheet basename, e.g. `"main"`, `"cbuttons"`.
    pub sheet: &'static str,
    pub rect: SpriteRect,
}

/// Every sprite the UI draws. Mirrors the Swift `SpriteKey` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpriteKey {
    // main
    MainBackground,

    // cbuttons
    Previous { pressed: bool },
    Play { pressed: bool },
    Pause { pressed: bool },
    Stop { pressed: bool },
    Next { pressed: bool },
    Eject { pressed: bool },

    // numbers
    Digit(u8), // 0–9

    // monoster
    Mono { active: bool },
    Stereo { active: bool },

    // titlebar (main window title)
    TitleBarActive,
    TitleBarInactive,
    TitleBarCloseButton { pressed: bool },
    TitleBarShadeButton { pressed: bool },

    // EQ title bar (lives inside eqmain.bmp, not titlebar.bmp)
    EqTitleBar { active: bool },

    // posbar
    SeekBackground,
    SeekThumb { pressed: bool },

    // volume
    VolumeBackground { position: u8 }, // 0–27
    VolumeThumb { pressed: bool },

    // balance
    BalanceBackground { position: u8 }, // 0–27
    BalanceThumb { pressed: bool },

    // shufrep
    ShuffleButton { active: bool, pressed: bool },
    RepeatButton { active: bool, pressed: bool },
    EqToggleButton { active: bool, pressed: bool },
    PlToggleButton { active: bool, pressed: bool },

    // eqmain
    EqBackground,
    EqSliderBackground { position: u8 }, // 14 pre-rendered variants (green→red)
    EqSliderThumb { pressed: bool },
    EqOnButton { active: bool, pressed: bool },
    EqAutoButton { active: bool, pressed: bool },
    EqPresetsButton { pressed: bool },
    EqGraphBackground,

    // pledit
    PlaylistTopLeftCorner { active: bool },
    PlaylistTopTitleBar { active: bool },
    PlaylistTopRightCorner { active: bool },
    PlaylistTopTile { active: bool },
    PlaylistLeftTile,
    PlaylistRightTile,
    PlaylistBottomLeftCorner,
    PlaylistBottomTile,
    PlaylistBottomRightCorner,
    PlaylistScrollHandle { pressed: bool },
    PlaylistAddFile { pressed: bool },
    PlaylistRemoveSelected { pressed: bool },
    PlaylistRemoveAll { pressed: bool },
    PlaylistSelectAll { pressed: bool },
    PlaylistMiscOpts { pressed: bool },
}

/// Resolve a sprite key to its sheet and rect. Port of `SpriteCoordinates.resolve`.
pub fn resolve(key: SpriteKey) -> SpriteInfo {
    let sheet_rect = |sheet: &'static str, x: u32, y: u32, w: u32, h: u32| SpriteInfo {
        sheet,
        rect: SpriteRect::new(x, y, w, h),
    };

    match key {
        // MARK: main
        SpriteKey::MainBackground => sheet_rect("main", 0, 0, 275, 116),

        // MARK: cbuttons
        SpriteKey::Previous { pressed } => {
            sheet_rect("cbuttons", 0, u32::from(pressed) * 18, 22, 18)
        }
        SpriteKey::Play { pressed } => sheet_rect("cbuttons", 23, u32::from(pressed) * 18, 22, 18),
        SpriteKey::Pause { pressed } => sheet_rect("cbuttons", 46, u32::from(pressed) * 18, 22, 18),
        SpriteKey::Stop { pressed } => sheet_rect("cbuttons", 69, u32::from(pressed) * 18, 22, 18),
        SpriteKey::Next { pressed } => sheet_rect("cbuttons", 92, u32::from(pressed) * 18, 22, 18),
        SpriteKey::Eject { pressed } => {
            sheet_rect("cbuttons", 114, u32::from(pressed) * 16, 22, 16)
        }

        // MARK: numbers — 9×13 each, 0–9 at x = n*9, y = 0
        SpriteKey::Digit(n) => {
            let d = n.min(9);
            sheet_rect("numbers", u32::from(d) * 9, 0, 9, 13)
        }

        // MARK: monoster — stereo 29×12 at x=0, mono 27×12 at x=29; active row y=0, inactive y=12
        SpriteKey::Mono { active } => sheet_rect("monoster", 29, u32::from(!active) * 12, 27, 12),
        SpriteKey::Stereo { active } => sheet_rect("monoster", 0, u32::from(!active) * 12, 29, 12),

        // MARK: titlebar
        SpriteKey::TitleBarActive => sheet_rect("titlebar", 27, 0, 275, 14),
        SpriteKey::TitleBarInactive => sheet_rect("titlebar", 27, 15, 275, 14),
        SpriteKey::TitleBarCloseButton { pressed } => {
            sheet_rect("titlebar", 18, u32::from(pressed) * 9, 9, 9)
        }
        SpriteKey::TitleBarShadeButton { pressed } => {
            sheet_rect("titlebar", 0, 18 + u32::from(pressed) * 9, 9, 9)
        }

        // MARK: eq titlebar
        SpriteKey::EqTitleBar { active } => {
            sheet_rect("eqmain", 0, u32::from(!active) * 15 + 134, 275, 14)
        }

        // MARK: posbar
        SpriteKey::SeekBackground => sheet_rect("posbar", 0, 0, 248, 10),
        SpriteKey::SeekThumb { pressed } => {
            sheet_rect("posbar", 248 + u32::from(pressed) * 30, 0, 29, 10)
        }

        // MARK: volume — 28 background variants stacked vertically (each 68×13 at y = p*15)
        SpriteKey::VolumeBackground { position: p } => {
            let pos = u32::from(p.min(27));
            sheet_rect("volume", 0, pos * 15, 68, 13)
        }
        SpriteKey::VolumeThumb { pressed } => {
            sheet_rect("volume", 15 * u32::from(pressed), 422, 14, 11)
        }

        // MARK: balance — 28 background variants (each 38×13 at y = p*15, x=9)
        SpriteKey::BalanceBackground { position: p } => {
            let pos = u32::from(p.min(27));
            sheet_rect("balance", 9, pos * 15, 38, 13)
        }
        SpriteKey::BalanceThumb { pressed } => {
            sheet_rect("balance", 15 * u32::from(pressed), 422, 14, 11)
        }

        // MARK: shufrep
        SpriteKey::RepeatButton { active, pressed } => {
            let y = u32::from(active) * 30 + u32::from(pressed) * 15;
            sheet_rect("shufrep", 0, y, 28, 15)
        }
        SpriteKey::ShuffleButton { active, pressed } => {
            let y = u32::from(active) * 30 + u32::from(pressed) * 15;
            sheet_rect("shufrep", 28, y, 47, 15)
        }
        SpriteKey::EqToggleButton { active, pressed } => {
            let x = u32::from(pressed) * 46;
            let y = if active { 73 } else { 61 };
            sheet_rect("shufrep", x, y, 23, 12)
        }
        SpriteKey::PlToggleButton { active, pressed } => {
            let x = u32::from(pressed) * 46 + 23;
            let y = if active { 73 } else { 61 };
            sheet_rect("shufrep", x, y, 23, 12)
        }

        // MARK: eqmain
        SpriteKey::EqBackground => sheet_rect("eqmain", 0, 0, 275, 116),
        SpriteKey::EqSliderBackground { position } => {
            // 28 pre-rendered slider tracks in two rows of 14 (row 0 at y=164,
            // row 1 at y=229), starting at x=13, packed every 15px.
            let p = u32::from(position.min(27));
            sheet_rect("eqmain", 13 + (p % 14) * 15, 164 + (p / 14) * 65, 14, 63)
        }
        SpriteKey::EqSliderThumb { pressed } => {
            sheet_rect("eqmain", 0, 164 + u32::from(pressed) * 12, 11, 11)
        }
        SpriteKey::EqOnButton { active, pressed } => {
            let x = match (active, pressed) {
                (true, true) => 187,
                (true, false) => 69,
                (false, true) => 128,
                (false, false) => 10,
            };
            sheet_rect("eqmain", x, 119, 26, 12)
        }
        SpriteKey::EqAutoButton { active, pressed } => {
            let x = match (active, pressed) {
                (true, true) => 213,
                (true, false) => 95,
                (false, true) => 154,
                (false, false) => 36,
            };
            sheet_rect("eqmain", x, 119, 32, 12)
        }
        SpriteKey::EqPresetsButton { pressed } => {
            sheet_rect("eqmain", 224, 164 + u32::from(pressed) * 12, 44, 12)
        }
        SpriteKey::EqGraphBackground => sheet_rect("eqmain", 0, 294, 113, 19),

        // MARK: pledit
        SpriteKey::PlaylistTopLeftCorner { active } => {
            sheet_rect("pledit", 0, u32::from(!active) * 21, 25, 20)
        }
        SpriteKey::PlaylistTopTitleBar { active } => {
            sheet_rect("pledit", 26, u32::from(!active) * 21, 100, 20)
        }
        SpriteKey::PlaylistTopRightCorner { active } => {
            sheet_rect("pledit", 153, u32::from(!active) * 21, 25, 20)
        }
        SpriteKey::PlaylistTopTile { active } => {
            sheet_rect("pledit", 127, u32::from(!active) * 21, 25, 20)
        }
        SpriteKey::PlaylistLeftTile => sheet_rect("pledit", 0, 42, 12, 29),
        SpriteKey::PlaylistRightTile => sheet_rect("pledit", 31, 42, 20, 29),
        SpriteKey::PlaylistBottomLeftCorner => sheet_rect("pledit", 0, 72, 125, 38),
        SpriteKey::PlaylistBottomTile => sheet_rect("pledit", 179, 0, 25, 38),
        SpriteKey::PlaylistBottomRightCorner => sheet_rect("pledit", 126, 72, 150, 38),
        SpriteKey::PlaylistScrollHandle { pressed } => {
            sheet_rect("pledit", 52 + u32::from(pressed) * 9, 53, 8, 18)
        }
        SpriteKey::PlaylistAddFile { pressed } => {
            sheet_rect("pledit", u32::from(pressed) * 23, 149, 22, 18)
        }
        SpriteKey::PlaylistRemoveSelected { pressed } => {
            sheet_rect("pledit", 54 + u32::from(pressed) * 23, 149, 22, 18)
        }
        SpriteKey::PlaylistRemoveAll { pressed } => {
            sheet_rect("pledit", 54 + u32::from(pressed) * 23, 111, 22, 18)
        }
        SpriteKey::PlaylistSelectAll { pressed } => {
            sheet_rect("pledit", u32::from(pressed) * 23, 111, 22, 18)
        }
        SpriteKey::PlaylistMiscOpts { pressed } => {
            sheet_rect("pledit", u32::from(pressed) * 23, 130, 22, 18)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_match_swift_reference() {
        // Spot-checks against SpriteCatalog.swift's values.
        let info = resolve(SpriteKey::MainBackground);
        assert_eq!(
            (info.sheet, info.rect),
            ("main", SpriteRect::new(0, 0, 275, 116))
        );

        let info = resolve(SpriteKey::Play { pressed: true });
        assert_eq!(
            (info.sheet, info.rect),
            ("cbuttons", SpriteRect::new(23, 18, 22, 18))
        );

        let info = resolve(SpriteKey::Eject { pressed: false });
        assert_eq!(
            (info.sheet, info.rect),
            ("cbuttons", SpriteRect::new(114, 0, 22, 16))
        );

        let info = resolve(SpriteKey::Digit(7));
        assert_eq!(
            (info.sheet, info.rect),
            ("numbers", SpriteRect::new(63, 0, 9, 13))
        );

        let info = resolve(SpriteKey::Mono { active: true });
        assert_eq!(
            (info.sheet, info.rect),
            ("monoster", SpriteRect::new(29, 0, 27, 12))
        );
        let info = resolve(SpriteKey::Stereo { active: false });
        assert_eq!(
            (info.sheet, info.rect),
            ("monoster", SpriteRect::new(0, 12, 29, 12))
        );

        let info = resolve(SpriteKey::TitleBarShadeButton { pressed: true });
        assert_eq!(
            (info.sheet, info.rect),
            ("titlebar", SpriteRect::new(0, 27, 9, 9))
        );

        let info = resolve(SpriteKey::SeekThumb { pressed: true });
        assert_eq!(
            (info.sheet, info.rect),
            ("posbar", SpriteRect::new(278, 0, 29, 10))
        );

        let info = resolve(SpriteKey::VolumeBackground { position: 27 });
        assert_eq!(
            (info.sheet, info.rect),
            ("volume", SpriteRect::new(0, 405, 68, 13))
        );

        let info = resolve(SpriteKey::BalanceBackground { position: 14 });
        assert_eq!(
            (info.sheet, info.rect),
            ("balance", SpriteRect::new(9, 210, 38, 13))
        );

        let info = resolve(SpriteKey::EqSliderBackground { position: 15 });
        assert_eq!(
            (info.sheet, info.rect),
            ("eqmain", SpriteRect::new(28, 229, 14, 63))
        );

        let info = resolve(SpriteKey::EqOnButton {
            active: true,
            pressed: true,
        });
        assert_eq!(
            (info.sheet, info.rect),
            ("eqmain", SpriteRect::new(187, 119, 26, 12))
        );

        let info = resolve(SpriteKey::PlaylistBottomRightCorner);
        assert_eq!(
            (info.sheet, info.rect),
            ("pledit", SpriteRect::new(126, 72, 150, 38))
        );
    }

    #[test]
    fn bounds_are_clamped() {
        let info = resolve(SpriteKey::Digit(200));
        assert_eq!(info.rect, SpriteRect::new(81, 0, 9, 13)); // clamps to digit 9
        let info = resolve(SpriteKey::VolumeBackground { position: 200 });
        assert_eq!(info.rect, SpriteRect::new(0, 405, 68, 13)); // clamps to 27
    }
}
