//! region.txt main-window mask polygons. Port of
//! `Wamp/Skinning/RegionParser.swift`.
//!
//! One difference from Swift: coordinates stay in Winamp's top-down frame
//! (no Y-flip) — wamp-ui renders top-down, so the flip the Swift code did
//! for AppKit is not needed here.

use crate::ini;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Parses region.txt `[Normal]` into one or more polygons — the union of
/// which forms the main window mask. `numpoints` is a comma-separated list of
/// vertex counts, one per polygon, and `pointlist` concatenates the polygons'
/// points in order. All other sections (WindowShade, Equalizer, …) are ignored.
/// Returns `None` when `[Normal]` is absent or contains no valid polygon.
pub fn parse_main_window_region(text: &str) -> Option<Vec<Vec<Point>>> {
    let ini = ini::parse(text);
    let section = ini.get("normal")?;
    let numpoints_str = section.get("numpoints")?;
    let pointlist_str = section.get("pointlist")?;

    let counts: Vec<usize> = numpoints_str
        .split(',')
        .filter_map(|t| t.trim().parse::<usize>().ok())
        .collect();
    if counts.is_empty() {
        return None;
    }

    let coords: Vec<Point> = pointlist_str
        .split_whitespace()
        .filter_map(|token| {
            let mut parts = token.split(',');
            let x = parts.next()?.parse::<f64>().ok()?;
            let y = parts.next()?.parse::<f64>().ok()?;
            if parts.next().is_some() {
                return None;
            }
            Some(Point { x, y })
        })
        .collect();

    let mut polygons: Vec<Vec<Point>> = Vec::new();
    let mut cursor = 0usize;
    for count in counts {
        // `count` comes from untrusted skin data — compare via subtraction
        // (a hostile NumPoints must not overflow).
        if count < 3 || count > coords.len() - cursor {
            break;
        }
        polygons.push(coords[cursor..cursor + count].to_vec());
        cursor += count;
    }
    if polygons.is_empty() {
        None
    } else {
        Some(polygons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_polygons() {
        let text = "[Normal]\nNumPoints=3,3\nPointList=0,0 100,0 50,50 0,0 0,100 50,50\n";
        let polys = parse_main_window_region(text).unwrap();
        assert_eq!(polys.len(), 2);
        assert_eq!(polys[0].len(), 3);
        assert_eq!(polys[0][1], Point { x: 100.0, y: 0.0 });
    }

    #[test]
    fn absent_section_is_none() {
        assert!(parse_main_window_region("[WindowShade]\nNumPoints=3\n").is_none());
        assert!(parse_main_window_region("").is_none());
    }

    #[test]
    fn hostile_numpoints_fails_soft() {
        let text = "[Normal]\nNumPoints=99999999999999999999999\nPointList=0,0\n";
        assert!(parse_main_window_region(text).is_none());
    }

    #[test]
    fn fewer_than_three_points_is_rejected() {
        let text = "[Normal]\nNumPoints=2\nPointList=0,0 1,1\n";
        assert!(parse_main_window_region(text).is_none());
    }
}
