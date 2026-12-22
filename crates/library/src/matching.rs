//! Which game a file is (spec section 7): the title inside, corrections, a fingerprint only when needed, then the filename.

use crate::{names, reader::Inside};
use std::collections::HashMap;

/// Surest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchedBy {
    Fingerprint,
    InsideTitle,
    Filename,
    /// Not in the catalog. It is shown under its filename.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evidence {
    /// This title was read from a real file of the game.
    File,
    /// This is only one of the game's names.
    Name,
}

/// What the catalog knows about files, held in memory.
#[derive(Debug, Default)]
pub(crate) struct Matcher {
    /// Plain inside title to games, best first.
    pub inside: HashMap<String, Vec<(i64, Evidence)>>,
    /// Plain inside titles that mislead. `None`: it says nothing.
    pub corrections: HashMap<String, Option<i64>>,
    pub fingerprints: HashMap<String, i64>,
    /// File sizes that have a fingerprint, and the games they belong to.
    pub sizes: HashMap<u64, Vec<i64>>,
    /// Small-letter filenames.
    pub filenames: HashMap<String, i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Match {
    pub game: Option<i64>,
    pub by: MatchedBy,
    /// A fingerprint could settle this and has not been taken. Until then this is the best guess.
    pub needs_fingerprint: bool,
}

impl Matcher {
    pub fn find(&self, inside: &Inside, filename: &str, size: u64, sha1: Option<&str>) -> Match {
        if let Some(&game) = sha1.and_then(|sha1| self.fingerprints.get(sha1)) {
            return Match { game: Some(game), by: MatchedBy::Fingerprint, needs_fingerprint: false };
        }
        let named = self.filenames.get(&filename.to_lowercase()).copied();
        let sized = self.sizes.get(&size).filter(|_| sha1.is_none());
        for title in &inside.titles {
            let title = names::plain(title);
            let mut candidates = match self.corrections.get(&title) {
                Some(None) => continue,
                Some(&Some(game)) => vec![(game, Evidence::File)],
                None => match self.inside.get(&title) {
                    Some(games) => games.clone(),
                    None => continue,
                },
            };
            // A title that is only a name, not one read from a real file, does not outrank a filename we know.
            if let ([(game, Evidence::Name)], Some(named)) = (&candidates[..], named)
                && *game != named
            {
                candidates.insert(0, (named, Evidence::Name));
            }
            let known = named.filter(|named| candidates.iter().any(|(game, _)| game == named));
            let shared = candidates.len() > 1;
            return Match {
                game: known.or(candidates.first().map(|(game, _)| *game)),
                by: if shared && known.is_some() { MatchedBy::Filename } else { MatchedBy::InsideTitle },
                needs_fingerprint: shared
                    && sized.is_some_and(|games| candidates.iter().any(|(game, _)| games.contains(game))),
            };
        }
        let game =
            named.or_else(|| self.inside.get(&names::plain(names::stem(filename)))?.first().map(|(game, _)| *game));
        Match {
            game,
            by: if game.is_some() { MatchedBy::Filename } else { MatchedBy::Nothing },
            needs_fingerprint: named.is_none() && sized.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher() -> Matcher {
        Matcher {
            inside: HashMap::from([
                ("deadoralive2".into(), vec![(136, Evidence::Name), (137, Evidence::File)]),
                ("guiltygearxx".into(), vec![(141, Evidence::Name)]),
                ("samuraispirits6".into(), vec![(17, Evidence::File)]),
                ("dolphinblue".into(), vec![(9, Evidence::Name)]),
            ]),
            corrections: HashMap::from([("awnaomi".into(), None), ("wrongtitle".into(), Some(5))]),
            fingerprints: HashMap::from([("abc".into(), 137)]),
            sizes: HashMap::from([(100, vec![137])]),
            filenames: HashMap::from([("deadoralive2.bin".into(), 136), ("reload.bin".into(), 142)]),
        }
    }

    fn find(titles: &[&str], filename: &str, size: u64, sha1: Option<&str>) -> (Option<i64>, MatchedBy, bool) {
        let inside = Inside { titles: titles.iter().map(|t| t.to_string()).collect(), system: None };
        let found = matcher().find(&inside, filename, size, sha1);
        (found.game, found.by, found.needs_fingerprint)
    }

    #[test]
    fn the_inside_title_beats_the_filename() {
        assert_eq!(
            find(&["AWNAOMI", "SAMURAI SPIRITS 6"], "reload.bin", 1, None),
            (Some(17), MatchedBy::InsideTitle, false)
        );
        assert_eq!(find(&["WRONG TITLE"], "x.bin", 1, None), (Some(5), MatchedBy::InsideTitle, false));
    }

    #[test]
    fn a_shared_title_wants_a_fingerprint_only_when_one_could_help() {
        assert_eq!(find(&["DEAD OR ALIVE 2"], "x.bin", 100, None), (Some(136), MatchedBy::InsideTitle, true));
        assert_eq!(find(&["DEAD OR ALIVE 2"], "x.bin", 100, Some("abc")), (Some(137), MatchedBy::Fingerprint, false));
        assert_eq!(find(&["DEAD OR ALIVE 2"], "x.bin", 100, Some("other")), (Some(136), MatchedBy::InsideTitle, false));
        assert_eq!(find(&["DEAD OR ALIVE 2"], "DeadOrAlive2.BIN", 7, None), (Some(136), MatchedBy::Filename, false));
    }

    #[test]
    fn a_mere_name_does_not_beat_a_known_filename() {
        assert_eq!(find(&["GUILTY GEAR XX"], "x.bin", 1, None), (Some(141), MatchedBy::InsideTitle, false));
        assert_eq!(find(&["GUILTY GEAR XX"], "Reload.bin", 1, None), (Some(142), MatchedBy::Filename, false));
    }

    #[test]
    fn without_a_title_the_filename_is_the_last_clue() {
        assert_eq!(find(&["AWNAOMI"], "Dolphin Blue.bin", 1, None), (Some(9), MatchedBy::Filename, false));
        assert_eq!(find(&[], "homebrew.bin", 1, None), (None, MatchedBy::Nothing, false));
        assert_eq!(find(&["NEVER SEEN"], "homebrew.bin", 100, None), (None, MatchedBy::Nothing, true));
    }
}
