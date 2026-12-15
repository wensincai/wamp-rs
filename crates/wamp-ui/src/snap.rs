//! Magnetic window snapping geometry (Winamp classic "snap windows together").
//!
//! Pure rectangle math, independent of winit, so it can be unit-tested
//! headlessly. During a title-bar drag the window shell passes the unsnapped
//! window rectangle plus the other visible windows; this module returns the
//! offset that closes the nearest edge gap or aligns edges, and (when the
//! windows actually touch) which window the dragged one docked against.

/// Maximum edge gap, in logical pixels, that still snaps.
pub const SNAP_LOGICAL_PX: i32 = 10;
/// Minimum perpendicular overlap, in logical pixels, for single-axis
/// adjacency (prevents snapping to an unrelated window far across the screen).
pub const MIN_OVERLAP_LOGICAL_PX: i32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn shifted(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w,
            h: self.h,
        }
    }
    /// Strict positive-area intersection (touching edges do not overlap).
    pub fn overlaps(self, other: Rect) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Obstacle {
    pub id: usize,
    pub rect: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapKind {
    Align,
    Adjacent,
}

#[derive(Debug, Clone, Copy)]
struct AxisCandidate {
    offset: i32,
    kind: SnapKind,
}

impl AxisCandidate {
    fn better_than(self, other: Option<Self>) -> bool {
        match other {
            None => true,
            Some(o) => {
                let a = self.offset.abs();
                let b = o.offset.abs();
                a < b || (a == b && self.kind == SnapKind::Adjacent && o.kind == SnapKind::Align)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SnapResult {
    /// Offset to add to the dragged rectangle's position.
    pub offset_x: i32,
    pub offset_y: i32,
    /// Obstacle the dragged window docked against (only when edges touch).
    pub dock_with: Option<usize>,
}

fn x_candidates(d: Rect, o: Rect, threshold: i32) -> Vec<AxisCandidate> {
    let mut out = Vec::new();
    let mut push = |offset: i32, kind: SnapKind| {
        if offset.abs() <= threshold {
            out.push(AxisCandidate { offset, kind });
        }
    };
    // Edge alignment.
    push(o.x - d.x, SnapKind::Align);
    push(o.right() - d.right(), SnapKind::Align);
    // Side-by-side adjacency.
    push(o.right() - d.x, SnapKind::Adjacent);
    push(o.x - d.right(), SnapKind::Adjacent);
    out
}

fn y_candidates(d: Rect, o: Rect, threshold: i32) -> Vec<AxisCandidate> {
    let mut out = Vec::new();
    let mut push = |offset: i32, kind: SnapKind| {
        if offset.abs() <= threshold {
            out.push(AxisCandidate { offset, kind });
        }
    };
    push(o.y - d.y, SnapKind::Align);
    push(o.bottom() - d.bottom(), SnapKind::Align);
    push(o.bottom() - d.y, SnapKind::Adjacent);
    push(o.y - d.bottom(), SnapKind::Adjacent);
    out
}

fn vertical_overlap(a: Rect, b: Rect) -> i32 {
    (a.bottom().min(b.bottom()) - a.y.max(b.y)).max(0)
}

fn horizontal_overlap(a: Rect, b: Rect) -> i32 {
    (a.right().min(b.right()) - a.x.max(b.x)).max(0)
}

/// Compute the magnetic snap for `dragged` against `others`.
///
/// Strategy:
/// 1. Prefer a two-axis snap against one window (e.g. left-aligned + flush
///    above/below, or top-aligned + side-by-side), as long as the snapped
///    rectangle would not overlap that window.
/// 2. Otherwise snap the closest eligible edge per axis independently. An
///    adjacency candidate is only eligible when the windows already overlap
///    on the perpendicular axis; alignment candidates use the same rule so
///    distant windows never pull each other.
pub fn snap_rect(
    dragged: Rect,
    others: &[Obstacle],
    threshold: i32,
    min_overlap: i32,
) -> SnapResult {
    if threshold < 0 || others.is_empty() {
        return SnapResult::default();
    }

    // 1) Two-axis pair against one obstacle.
    let mut best_pair: Option<(i32, i32, i32, usize, bool)> = None; // score, dx, dy, id, dock
    for ob in others {
        let xs = x_candidates(dragged, ob.rect, threshold);
        let ys = y_candidates(dragged, ob.rect, threshold);
        for xc in &xs {
            for yc in &ys {
                let moved = dragged.shifted(xc.offset, yc.offset);
                if moved.overlaps(ob.rect) {
                    continue;
                }
                let score = xc.offset.abs() + yc.offset.abs();
                let dock = xc.kind == SnapKind::Adjacent || yc.kind == SnapKind::Adjacent;
                let better = match best_pair {
                    None => true,
                    Some((s, ..)) => score < s,
                };
                if better {
                    best_pair = Some((score, xc.offset, yc.offset, ob.id, dock));
                }
            }
        }
    }
    if let Some((_, dx, dy, id, dock)) = best_pair {
        return SnapResult {
            offset_x: dx,
            offset_y: dy,
            dock_with: dock.then_some(id),
        };
    }

    // 2) Independent per-axis best candidates.
    let mut best_x: Option<(AxisCandidate, usize)> = None;
    let mut best_y: Option<(AxisCandidate, usize)> = None;
    for ob in others {
        let v_overlap = vertical_overlap(dragged, ob.rect);
        let h_overlap = horizontal_overlap(dragged, ob.rect);
        for c in x_candidates(dragged, ob.rect, threshold) {
            // X relation only relevant when the windows share vertical space.
            if v_overlap < min_overlap {
                continue;
            }
            if best_x.map(|(b, _)| c.better_than(Some(b))).unwrap_or(true) {
                best_x = Some((c, ob.id));
            }
        }
        for c in y_candidates(dragged, ob.rect, threshold) {
            if h_overlap < min_overlap {
                continue;
            }
            if best_y.map(|(b, _)| c.better_than(Some(b))).unwrap_or(true) {
                best_y = Some((c, ob.id));
            }
        }
    }

    let offset_x = best_x.map(|(c, _)| c.offset).unwrap_or(0);
    let offset_y = best_y.map(|(c, _)| c.offset).unwrap_or(0);
    // Docking only happens when an adjacent edge actually closes.
    let dock_x = best_x.and_then(|(c, id)| (c.kind == SnapKind::Adjacent).then_some((c, id)));
    let dock_y = best_y.and_then(|(c, id)| (c.kind == SnapKind::Adjacent).then_some((c, id)));
    let dock_with = match (dock_x, dock_y) {
        (Some((cx, idx)), Some((cy, idy))) => {
            if cx.offset.abs() <= cy.offset.abs() {
                Some(idx)
            } else {
                Some(idy)
            }
        }
        (Some((_, id)), None) | (None, Some((_, id))) => Some(id),
        (None, None) => None,
    };
    SnapResult {
        offset_x,
        offset_y,
        dock_with,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Rect = Rect {
        x: 100,
        y: 100,
        w: 550,
        h: 232,
    };

    #[test]
    fn eq_below_main_snaps_bottom_and_left() {
        // EQ dragged to 8px below main and 6px right of main's left edge.
        let eq = Rect::new(106, 100 + 232 + 8, 550, 232);
        let res = snap_rect(eq, &[Obstacle { id: 0, rect: MAIN }], 20, 12);
        assert_eq!(res.offset_x, -6);
        assert_eq!(res.offset_y, -8);
        assert_eq!(res.dock_with, Some(0));
    }

    #[test]
    fn playlist_snaps_to_main_right_side_and_top() {
        let pl = Rect::new(100 + 550 + 7, 104, 550, 464);
        let res = snap_rect(pl, &[Obstacle { id: 0, rect: MAIN }], 20, 12);
        assert_eq!(res.offset_x, -7);
        assert_eq!(res.offset_y, -4);
        assert_eq!(res.dock_with, Some(0));
    }

    #[test]
    fn far_away_windows_do_not_snap() {
        let far = Rect::new(1000, 900, 550, 232);
        let res = snap_rect(far, &[Obstacle { id: 0, rect: MAIN }], 20, 12);
        assert_eq!(res, SnapResult::default());
    }

    #[test]
    fn distant_alignment_does_not_pull() {
        // Same x, but far below with no overlap: must not snap.
        let far_below = Rect::new(100, 800, 550, 232);
        let res = snap_rect(far_below, &[Obstacle { id: 0, rect: MAIN }], 20, 12);
        assert_eq!(res, SnapResult::default());
    }

    #[test]
    fn vertical_gap_snaps_without_docking_when_no_alignment() {
        // Directly under main (large overlap) but 9px gap: snap y, do not
        // align x because the left edges are far apart.
        let below = Rect::new(400, 100 + 232 + 9, 550, 232);
        let res = snap_rect(below, &[Obstacle { id: 0, rect: MAIN }], 20, 12);
        assert_eq!(res.offset_x, 0);
        assert_eq!(res.offset_y, -9);
        assert_eq!(res.dock_with, Some(0));
    }

    #[test]
    fn windows_already_touching_stay_docked() {
        let touching = Rect::new(100, 100 + 232, 550, 232);
        let res = snap_rect(touching, &[Obstacle { id: 0, rect: MAIN }], 20, 12);
        assert_eq!(res.offset_x, 0);
        assert_eq!(res.offset_y, 0);
        assert_eq!(res.dock_with, Some(0));
    }
}
