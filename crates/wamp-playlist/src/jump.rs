//! Jump-to-File ranked search. Port of `Wamp/Models/JumpFilter.swift`.

/// A search candidate.
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub index: usize,
    /// e.g. "Pink Floyd - Money"
    pub display_title: &'a str,
    /// e.g. "track01.mp3"
    pub filename: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    pub tier: u8,
}

/// Three tiers (lower number = better match):
///   1. Prefix:        query matches at the very start of the haystack
///   2. Word boundary: query matches right after a space, dash, or tab
///   3. Substring:     query matches anywhere else
///
/// Within a tier, original `index` order is preserved.
pub fn filter(query: &str, candidates: &[Candidate<'_>]) -> Vec<Match> {
    let trimmed = query.trim().to_lowercase();
    if trimmed.is_empty() {
        return candidates
            .iter()
            .map(|c| Match {
                index: c.index,
                tier: 0,
            })
            .collect();
    }

    let mut matches: Vec<Match> = Vec::with_capacity(candidates.len());
    for c in candidates {
        let display = c.display_title.to_lowercase();
        let t = tier_for(&trimmed, &display);
        if t > 0 {
            matches.push(Match {
                index: c.index,
                tier: t,
            });
            continue;
        }
        let filename = c.filename.to_lowercase();
        let ft = tier_for(&trimmed, &filename);
        if ft > 0 {
            matches.push(Match {
                index: c.index,
                tier: ft,
            });
        }
    }

    // Stable sort: ties within a tier preserve insertion order.
    matches.sort_by(|a, b| a.tier.cmp(&b.tier).then(a.index.cmp(&b.index)));
    matches
}

/// Returns 1 (prefix), 2 (word boundary), 3 (substring), or 0 (no match).
/// `query` and `haystack` must already be lowercased.
fn tier_for(query: &str, haystack: &str) -> u8 {
    if query.is_empty() || haystack.is_empty() {
        return 0;
    }
    if haystack.starts_with(query) {
        return 1;
    }
    match haystack.find(query) {
        None => 0,
        Some(pos) => {
            if pos == 0 {
                return 1; // covered by starts_with, but keep explicit
            }
            let prev = haystack[..pos].chars().next_back().unwrap_or('\0');
            if prev == ' ' || prev == '-' || prev == '\t' {
                2
            } else {
                3
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs<'a>(items: &'a [(&'a str, &'a str)]) -> Vec<Candidate<'a>> {
        items
            .iter()
            .enumerate()
            .map(|(idx, (title, filename))| Candidate {
                index: idx,
                display_title: title,
                filename,
            })
            .collect()
    }

    fn indices(result: &[Match]) -> Vec<usize> {
        result.iter().map(|m| m.index).collect()
    }

    #[test]
    fn empty_query_returns_all_in_original_order() {
        let c = cs(&[
            ("Pink Floyd - Money", "money.mp3"),
            ("Queen - Bohemian Rhapsody", "queen.mp3"),
        ]);
        assert_eq!(indices(&filter("", &c)), vec![0, 1]);
    }

    #[test]
    fn whitespace_only_query_returns_all() {
        let c = cs(&[("a", "a.mp3"), ("b", "b.mp3")]);
        assert_eq!(indices(&filter("   ", &c)), vec![0, 1]);
    }

    #[test]
    fn substring_case_insensitive_matches_artist_or_title() {
        let c = cs(&[
            ("Pink Floyd - Money", "01.mp3"),
            ("Queen - Bohemian Rhapsody", "02.mp3"),
            ("Daft Punk - Around the World", "03.mp3"),
        ]);
        assert_eq!(indices(&filter("pink", &c)), vec![0]);
    }

    #[test]
    fn substring_falls_back_to_filename_when_display_title_does_not_match() {
        let c = cs(&[("Untitled - Untitled", "rare-keyword.mp3")]);
        assert_eq!(indices(&filter("rare", &c)), vec![0]);
    }

    #[test]
    fn ranking_prefix_beats_word_boundary_beats_substring() {
        let c = cs(&[
            ("xyzabcxyz", "0.mp3"),
            ("foo abcdef", "1.mp3"),
            ("abcdef ghi", "2.mp3"),
        ]);
        assert_eq!(indices(&filter("abc", &c)), vec![2, 1, 0]);
    }

    #[test]
    fn ranking_within_same_tier_preserves_original_order() {
        let c = cs(&[
            ("xxabcxx", "0.mp3"),
            ("yyabcyy", "1.mp3"),
            ("zzabczz", "2.mp3"),
        ]);
        assert_eq!(indices(&filter("abc", &c)), vec![0, 1, 2]);
    }

    #[test]
    fn word_boundary_matches_after_dash_or_space() {
        let c = cs(&[("alpha - rider", "0.mp3"), ("alpharider", "1.mp3")]);
        assert_eq!(indices(&filter("rider", &c)), vec![0, 1]);
    }

    #[test]
    fn no_matches_returns_empty() {
        let c = cs(&[("a", "a.mp3"), ("b", "b.mp3")]);
        assert!(filter("zzzz", &c).is_empty());
    }

    #[test]
    fn performance_under_16ms_for_10k_tracks() {
        if std::env::var("CI").is_ok() {
            return; // wall-clock budget is not meaningful on shared CI runners
        }
        let titles: Vec<String> = (0..10_000)
            .map(|i| {
                if i % 2 == 0 {
                    format!("Artist{} - Track abc {}", i, i)
                } else {
                    format!("Other{} - Random {}", i, i)
                }
            })
            .collect();
        let candidates: Vec<Candidate<'_>> = titles
            .iter()
            .enumerate()
            .map(|(i, t)| Candidate {
                index: i,
                display_title: t,
                filename: "",
            })
            .collect();
        let start = std::time::Instant::now();
        let _ = filter("abc", &candidates);
        let elapsed = start.elapsed().as_millis();
        assert!(
            elapsed < 16,
            "JumpFilter took {}ms on 10k tracks (target <16ms)",
            elapsed
        );
    }
}
