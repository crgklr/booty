//! Which game a file is (spec section 7): the title inside, corrections, a fingerprint only when needed, then the filename.
//! The serial tells versions with one title apart, and names a file whose title nobody has listed.

use crate::{names, reader::Inside};
use std::collections::{HashMap, HashSet};

/// Surest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchedBy {
    Fingerprint,
    InsideTitle,
    Serial,
    Filename,
    /// Not in the catalog. It is shown under its filename.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evidence {
    /// Read from a real file, or two sources agree.
    Sure,
    /// One source, a guess from another version, or only one of the game's names. A known filename wins over it.
    Likely,
}

type Candidates = Vec<(i64, Evidence)>;

/// What the catalog knows about files, held in memory.
#[derive(Debug, Default)]
pub(crate) struct Matcher {
    /// Plain inside title to games, best first.
    pub inside: HashMap<String, Candidates>,
    /// Plain inside titles that mislead. `None`: it says nothing.
    pub corrections: HashMap<String, Option<i64>>,
    /// Never a placeholder such as `ABC0`.
    pub serials: HashMap<String, Candidates>,
    pub fingerprints: HashMap<String, i64>,
    /// File sizes that have a fingerprint, and the games they belong to.
    pub sizes: HashMap<u64, Vec<i64>>,
    /// Games with a fingerprint whose file size nobody published.
    pub unsized_games: HashSet<i64>,
    /// Small-letter filenames.
    pub filenames: HashMap<String, i64>,
    /// NetDIMM memory a game needs, in MB. No file is larger.
    pub memory: HashMap<i64, u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Match {
    pub game: Option<i64>,
    pub by: MatchedBy,
    /// A fingerprint could settle this and has not been taken. Until then this is the best guess.
    pub needs_fingerprint: bool,
    /// Other versions it could just as well be. Empty when something settled it.
    pub others: Vec<i64>,
}

impl Matcher {
    pub fn find(&self, inside: &Inside, filename: &str, size: u64, sha1: Option<&str>) -> Match {
        if let Some(&game) = sha1.and_then(|sha1| self.fingerprints.get(sha1)) {
            return Match {
                game: Some(game),
                by: MatchedBy::Fingerprint,
                needs_fingerprint: false,
                others: Vec::new(),
            };
        }
        let named = self.filenames.get(&filename.to_lowercase()).copied();
        let serial = inside.serial.as_deref().and_then(|serial| self.serials.get(serial.trim()));
        if let Some(candidates) = self.titled(inside) {
            let candidates = match serial {
                Some(serial) => keep(candidates, |game| serial.iter().any(|(g, _)| *g == game)),
                None => candidates,
            };
            return self.settle(candidates, MatchedBy::InsideTitle, named, size, sha1);
        }
        if let Some(candidates) = serial {
            return self.settle(candidates.clone(), MatchedBy::Serial, named, size, sha1);
        }
        let game =
            named.or_else(|| self.inside.get(&names::plain(names::stem(filename)))?.first().map(|(game, _)| *game));
        Match {
            game,
            by: if game.is_some() { MatchedBy::Filename } else { MatchedBy::Nothing },
            needs_fingerprint: sha1.is_none()
                && named.is_none()
                && (self.sizes.contains_key(&size) || (game.is_none() && !self.unsized_games.is_empty())),
            others: Vec::new(),
        }
    }

    /// The games the titles in the file lead to. One region's title may be better known than another's, so all are looked at.
    fn titled(&self, inside: &Inside) -> Option<Candidates> {
        let mut likely = None;
        for title in &inside.titles {
            let title = names::plain(title);
            let candidates = match self.corrections.get(&title) {
                Some(None) => continue,
                Some(&Some(game)) => return Some(vec![(game, Evidence::Sure)]),
                None => match self.inside.get(&title) {
                    Some(games) => games,
                    None => continue,
                },
            };
            if candidates.iter().any(|(_, evidence)| *evidence == Evidence::Sure) {
                return Some(candidates.clone());
            }
            likely = likely.or(Some(candidates));
        }
        likely.cloned()
    }

    fn settle(
        &self,
        mut candidates: Candidates,
        by: MatchedBy,
        named: Option<i64>,
        size: u64,
        sha1: Option<&str>,
    ) -> Match {
        if let ([(game, Evidence::Likely)], Some(named)) = (&candidates[..], named)
            && *game != named
        {
            candidates.insert(0, (named, Evidence::Likely));
        }
        let shared = candidates.len() > 1;
        let known = named.filter(|named| candidates.iter().any(|(game, _)| game == named));
        let has = |games: &dyn Fn(i64) -> bool| candidates.iter().any(|(game, _)| games(*game));
        let sized = self.sizes.get(&size).is_some_and(|games| has(&|game| games.contains(&game)));
        let needs_fingerprint =
            shared && sha1.is_none() && (sized || known.is_none() && has(&|game| self.unsized_games.contains(&game)));
        if let (true, Some(game)) = (shared, known) {
            return Match { game: Some(game), by: MatchedBy::Filename, needs_fingerprint, others: Vec::new() };
        }
        // Versions made for different memory: the smallest that holds the file.
        let megabytes = size.div_ceil(1 << 20);
        let fits = |game: &i64| self.memory.get(game).copied().filter(|&mb| u64::from(mb) >= megabytes);
        if let Some(least) = candidates.iter().filter_map(|(game, _)| fits(game)).min() {
            candidates = keep(candidates, |game| self.memory.get(&game).is_none_or(|&mb| mb == least));
        }
        let mut games = candidates.into_iter().map(|(game, _)| game);
        Match { game: games.next(), by, needs_fingerprint, others: games.collect() }
    }
}

/// Only the candidates that pass, or all of them if none does.
fn keep(candidates: Candidates, pass: impl Fn(i64) -> bool) -> Candidates {
    let kept: Candidates = candidates.iter().copied().filter(|(game, _)| pass(*game)).collect();
    if kept.is_empty() { candidates } else { kept }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher() -> Matcher {
        Matcher {
            inside: HashMap::from([
                ("deadoralive2".into(), vec![(136, Evidence::Likely), (137, Evidence::Sure)]),
                ("guiltygearxx".into(), vec![(141, Evidence::Likely)]),
                ("samuraispirits6".into(), vec![(17, Evidence::Sure)]),
                ("dolphinblue".into(), vec![(9, Evidence::Likely)]),
                ("initiald".into(), vec![(219, Evidence::Sure), (218, Evidence::Sure)]),
                ("virtuacop3".into(), vec![(229, Evidence::Likely), (228, Evidence::Likely)]),
            ]),
            corrections: HashMap::from([("awnaomi".into(), None), ("wrongtitle".into(), Some(5))]),
            fingerprints: HashMap::from([("abc".into(), 137)]),
            sizes: HashMap::from([(100, vec![137])]),
            filenames: HashMap::from([("deadoralive2.bin".into(), 136), ("reload.bin".into(), 142)]),
            serials: HashMap::from([
                ("BFFA".into(), vec![(218, Evidence::Sure)]),
                ("BEMA".into(), vec![(219, Evidence::Sure)]),
                ("SBFY".into(), vec![(105, Evidence::Likely)]),
            ]),
            memory: HashMap::from([(228, 512), (229, 1024)]),
            unsized_games: HashSet::new(),
        }
    }

    fn find(titles: &[&str], filename: &str, size: u64, sha1: Option<&str>) -> (Option<i64>, MatchedBy, bool) {
        let inside = Inside { titles: titles.iter().map(|t| t.to_string()).collect(), ..Inside::default() };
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

    fn with_serial(titles: &[&str], serial: &str, filename: &str) -> (Option<i64>, MatchedBy) {
        let titles = titles.iter().map(|t| t.to_string()).collect();
        let found =
            matcher().find(&Inside { titles, serial: Some(serial.into()), ..Inside::default() }, filename, 1, None);
        (found.game, found.by)
    }

    #[test]
    fn the_serial_tells_versions_apart_and_names_files_without_a_title() {
        assert_eq!(with_serial(&["INITIAL D"], "BFFA", "x.bin"), (Some(218), MatchedBy::InsideTitle));
        assert_eq!(with_serial(&["INITIAL D"], "BEMA", "x.bin"), (Some(219), MatchedBy::InsideTitle));
        assert_eq!(with_serial(&["INITIAL D"], "ABC0", "x.bin"), (Some(219), MatchedBy::InsideTitle));
        assert_eq!(with_serial(&[], "SBFY", "x.bin"), (Some(105), MatchedBy::Serial));
        assert_eq!(with_serial(&["NEVER SEEN"], "ABC0", "x.bin"), (None, MatchedBy::Nothing));
        // only one source gives this serial, so a filename we know wins
        assert_eq!(with_serial(&[], "SBFY", "reload.bin"), (Some(142), MatchedBy::Filename));
    }

    #[test]
    fn every_region_s_title_is_looked_at() {
        assert_eq!(find(&["NEVER SEEN", "GUILTY GEAR XX", "SAMURAI SPIRITS 6"], "x.bin", 1, None).0, Some(17));
    }

    #[test]
    fn the_file_size_tells_memory_versions_apart() {
        let half = 512 << 20;
        assert_eq!(find(&["VIRTUA COP 3"], "x.bin", half, None).0, Some(228));
        assert_eq!(find(&["VIRTUA COP 3"], "x.bin", half + 1, None).0, Some(229));
    }

    #[test]
    fn a_fingerprint_without_a_known_size_is_tried_only_for_a_guess() {
        let mut matcher = matcher();
        matcher.unsized_games.insert(136);
        let inside = Inside { titles: vec!["DEAD OR ALIVE 2".into()], ..Inside::default() };
        let guess = matcher.find(&inside, "x.bin", 7, None);
        assert_eq!((guess.game, guess.needs_fingerprint, guess.others), (Some(136), true, vec![137]));
        assert!(!matcher.find(&inside, "deadoralive2.bin", 7, None).needs_fingerprint);
        assert!(matcher.find(&Inside::default(), "homebrew.bin", 7, None).needs_fingerprint);
    }
}
