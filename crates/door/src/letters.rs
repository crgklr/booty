//! The letter blocks under a list: each one a screenful.

use booty_library::{Game, letter_groups};
use std::ops::Range;

/// Rows on one screen.
pub const SCREENFUL: usize = 16;

/// The library's letter groups, with a letter that has more games than fit split at its second letters.
pub fn pages(games: &[Game]) -> Vec<(String, Range<usize>)> {
    let mut pages = Vec::new();
    for group in letter_groups(games, SCREENFUL) {
        if group.games.len() <= SCREENFUL {
            pages.push((group.label, group.games));
            continue;
        }
        let many = group.games.len().div_ceil(SCREENFUL);
        let mut start = group.games.start;
        for left in (1..=many).rev() {
            if start >= group.games.end {
                break;
            }
            let end = cut(games, start, group.games.end, left);
            let (first, last) = (opening(&games[start]), opening(&games[end - 1]));
            pages.push((if first == last { first } else { format!("{first}–{last}") }, start..end));
            start = end;
        }
    }
    pages
}

/// Where the next page ends: an even share, moved back to where the second letter changes if that still leaves room
/// for the rest.
fn cut(games: &[Game], start: usize, end: usize, pages_left: usize) -> usize {
    let share = start + (end - start).div_ceil(pages_left);
    let most = (start + SCREENFUL).min(end);
    let least = end.saturating_sub((pages_left - 1) * SCREENFUL).max(start + 1);
    let changes = (least..=most).filter(|&at| at == end || opening(&games[at - 1]) != opening(&games[at]));
    changes.min_by_key(|at| at.abs_diff(share)).unwrap_or(share.min(most))
}

/// The first two letters a title is sorted by.
fn opening(game: &Game) -> String {
    let title = game.title.strip_prefix("The ").unwrap_or(&game.title);
    let mut letters = title.chars().filter(|c| c.is_alphanumeric());
    let first = letters.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    first + &letters.next().map(|c| c.to_lowercase().to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stock::tests::game;
    use booty_library::System;

    fn games(titles: impl IntoIterator<Item = String>) -> Vec<Game> {
        let named = titles.into_iter().map(|title| {
            let letter = title.strip_prefix("The ").unwrap_or(&title).chars().next().unwrap();
            Game { title, letter, ..game(1, System::Naomi, "Other").game }
        });
        named.collect()
    }

    #[test]
    fn a_crowded_letter_is_split_where_its_second_letter_changes() {
        let many = |start: &str, count: usize| (0..count).map(|n| format!("{start} {n}")).collect::<Vec<_>>();
        let games = games([many("Alpha", 3), many("Samba", 9), many("Sega", 5), many("Shock", 8)].concat());
        let pages = pages(&games);
        let labels: Vec<_> = pages.iter().map(|(label, games)| (label.as_str(), games.clone())).collect();
        assert_eq!(labels, [("A", 0..3), ("Sa", 3..12), ("Se–Sh", 12..25)]);
    }

    #[test]
    fn every_game_is_on_one_page_and_every_page_fits() {
        for count in [1, 16, 17, 40, 173] {
            let games = games((0..count).map(|n| format!("The Same {n}")));
            let pages = pages(&games);
            assert!(pages.iter().all(|(_, games)| (1..=SCREENFUL).contains(&games.len())));
            assert_eq!(
                pages.iter().flat_map(|(_, games)| games.clone()).collect::<Vec<_>>(),
                (0..count).collect::<Vec<_>>()
            );
        }
        assert!(pages(&[]).is_empty());
    }
}
