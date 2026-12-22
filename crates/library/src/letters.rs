//! Letter groups for a large library.

use crate::model::Game;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LetterGroup {
    /// `C` or `C–D`. Games starting with a digit are under `1`.
    pub label: String,
    /// Which of the games given to [`letter_groups`] are in this group.
    pub games: Range<usize>,
}

/// Groups games, already in shelf order, so each group fits a screen of `most`: the fewest groups that work, evenly filled.
/// A single letter with more than `most` games is a group of its own.
pub fn letter_groups(games: &[Game], most: usize) -> Vec<LetterGroup> {
    let mut letters: Vec<(char, Range<usize>)> = Vec::new();
    for (n, game) in games.iter().enumerate() {
        match letters.last_mut() {
            Some((letter, range)) if *letter == game.letter => range.end = n + 1,
            _ => letters.push((game.letter, n..n + 1)),
        }
    }
    // best[e]: how to group the first e letters, as (groups, unevenness, where the last group starts)
    let mut best = vec![(0, 0, 0)];
    for end in 1..=letters.len() {
        let mut found = (usize::MAX, usize::MAX, end - 1);
        for start in 0..end {
            let count = letters[end - 1].1.end - letters[start].1.start;
            if count > most && end - start > 1 {
                continue;
            }
            let try_ = (best[start].0 + 1, best[start].1 + most.abs_diff(count).pow(2), start);
            if (try_.0, try_.1) < (found.0, found.1) {
                found = try_;
            }
        }
        best.push(found);
    }
    let mut groups = Vec::new();
    let mut end = letters.len();
    while end > 0 {
        let start = best[end].2;
        let (first, last) = (&letters[start], &letters[end - 1]);
        let label = if end - start == 1 { first.0.to_string() } else { format!("{}–{}", first.0, last.0) };
        groups.push(LetterGroup { label, games: first.1.start..last.1.end });
        end = start;
    }
    groups.reverse();
    groups
}
