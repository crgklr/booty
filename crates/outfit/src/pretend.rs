//! An SD card and a ScreenScraper that are acted out, for building and testing the window. Nothing is read, written or
//! asked of anyone. What happens depends on what is dropped and who signs in:
//!
//! | Dropped name contains | Result | | Login name | Result |
//! |---|---|---|---|---|
//! | `there` | already there | | `wrong` | wrong login |
//! | `damaged` | damaged | | `closed` | closed |
//! | `big` | too big | | `offline` | no connection |
//! | `text` | not a game | | `strange` | an answer nobody understands |
//! | `7z` | packed otherwise | | `away` | turned away |
//! | `badzip`, `empty`, `unreadable` | those | | `quota` | the day is used up halfway |
//! | `unknown` | added, not known | | `misses` | the other daily limit, halfway |
//! | `pulled`, `full`, `locked`, `failing` | stops there | | `gone`, `changed`, `broken` | one file will not come |
//! | anything else | added | | `pulled`, `full` | the SD card, halfway |
//! | | | | `slow` | waits in between |

use crate::*;
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    thread::sleep,
    time::Duration,
};

const GAMES: [(i64, &str, System, u64); 8] = [
    (146, "Marvel vs. Capcom 2", System::Naomi, 88_000_000),
    (135, "Capcom vs. SNK 2", System::Naomi, 176_000_000),
    (114, "Guilty Gear X Ver. 1.5", System::Atomiswave, 131_000_000),
    (11, "Metal Slug 6", System::Atomiswave, 131_000_000),
    (179, "Crazy Taxi", System::Naomi, 117_000_000),
    (214, "Virtua Fighter 4", System::Naomi2, 176_000_000),
    (111, "Mario Kart Arcade GP", System::Triforce, 268_000_000),
    (107, "The House of the Dead III", System::Chihiro, 536_000_000),
];
const PICTURES: usize = 11;
const FILES: usize = PICTURES + 2;
const PICTURE: u64 = 230_000;
const VIDEO: u64 = 10_000_000;
const TOTAL: u64 = 31_000_000_000;

pub struct Card {
    folder: PathBuf,
    /// How long one small step takes. Zero in tests.
    pace: Duration,
    shelf: Mutex<Shelf>,
    busy: Mutex<()>,
}

impl Card {
    /// `games` of them are on it already, the first half with their art.
    pub fn new(folder: impl Into<PathBuf>, games: usize, pace: Duration) -> Self {
        let mut shelf = Shelf::default();
        for (n, game) in GAMES.iter().take(games).enumerate() {
            shelf.games.push(known(*game, if n < games.div_ceil(2) { FILES } else { 0 }));
        }
        count(&mut shelf);
        Self { folder: folder.into(), pace, shelf: Mutex::new(shelf), busy: Mutex::default() }
    }

    fn held(&self) -> MutexGuard<'_, Shelf> {
        self.shelf.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turn(&self) -> MutexGuard<'_, ()> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add_one(&self, name: &str, n: usize, of: usize, cancel: &Cancel, step: &mut dyn FnMut(AddStep)) -> One {
        step(AddStep::Reading { file: name.into(), done: n, of });
        sleep(self.pace * 4);
        let low = name.to_lowercase();
        let has = |word: &str| low.contains(word);
        let stop = [
            ("pulled", CardProblem::Gone),
            ("full", CardProblem::Full),
            ("locked", CardProblem::ReadOnly),
            ("failing", CardProblem::Failing("pretended".into())),
        ];
        let free = TOTAL - used(&self.held());
        let title = "Marvel vs. Capcom 2".to_owned();
        let refuse = [
            ("there", Refused::AlreadyThere { title: title.clone() }),
            ("damaged", Refused::Damaged { title: Some(title.clone()) }),
            ("big", Refused::TooBig { title, needs: free + 1_000_000, free }),
            ("text", Refused::NotAGame),
            ("7z", Refused::PackedOtherwise),
            ("badzip", Refused::BadZip),
            ("empty", Refused::Empty),
            ("unreadable", Refused::Unreadable),
        ];
        if let Some((_, why)) = refuse.into_iter().find(|(word, _)| has(word)) {
            return One::Refused(Dropped { from: name.into(), why });
        }
        let new = GAMES.iter().find(|g| !self.held().games.iter().any(|c| c.key == GameKey::Catalog(g.0)));
        let game = match new {
            Some(game) if !has("unknown") => known(*game, 0),
            _ => CardGame {
                key: GameKey::File(name.into()),
                title: Path::new(name).file_stem().unwrap_or_default().to_string_lossy().replace('_', " "),
                system: Some(System::Naomi),
                known: false,
                damaged: false,
                files: vec![name.into()],
                bytes: 100_000_000,
                art: GameArt::default(),
            },
        };
        let stop = stop.into_iter().find(|(word, _)| has(word)).map(|(_, problem)| problem);
        for part in 0..=20 {
            if cancel.is_cancelled() {
                return One::Stopped(Stopped::Cancelled);
            }
            if part == 10
                && let Some(problem) = stop
            {
                return One::Stopped(problem.into());
            }
            let (written, total) = (game.bytes * (n as u64 * 20 + part) / 20, game.bytes * of as u64);
            step(AddStep::Copying { title: game.title.clone(), done: n, of, written, total });
            sleep(self.pace);
        }
        step(AddStep::Checking { title: game.title.clone(), done: n, of });
        sleep(self.pace * 4);
        let added = Added {
            from: name.into(),
            key: game.key.clone(),
            title: game.title.clone(),
            system: game.system,
            known: game.known,
            file: game.files[0].clone(),
            another_version: false,
        };
        let mut shelf = self.held();
        shelf.games.push(game);
        shelf.games.sort_by(|a, b| a.title.cmp(&b.title));
        count(&mut shelf);
        One::Added(added)
    }
}

enum One {
    Added(Added),
    Refused(Dropped),
    Stopped(Stopped),
}

impl Outfit for Card {
    fn folder(&self) -> &Path {
        &self.folder
    }

    fn shelf(&self) -> Shelf {
        self.held().clone()
    }

    fn space(&self) -> Result<Space, CardProblem> {
        Ok(Space { free: TOTAL - used(&self.held()), total: TOTAL })
    }

    fn scan(&self, cancel: &Cancel, step: &mut dyn FnMut(ScanStep)) -> Result<Shelf, Stopped> {
        let _turn = self.turn();
        let of = self.held().games.len();
        for done in 0..of {
            if cancel.is_cancelled() {
                return Err(Stopped::Cancelled);
            }
            step(ScanStep::Reading { done, of });
            sleep(self.pace);
        }
        step(ScanStep::Ready);
        Ok(self.shelf())
    }

    fn add(&self, dropped: &[PathBuf], cancel: &Cancel, step: &mut dyn FnMut(AddStep)) -> AddReport {
        let _turn = self.turn();
        let mut report = AddReport::default();
        step(AddStep::Looking { found: dropped.len() });
        for (n, path) in dropped.iter().enumerate() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match self.add_one(&name, n, dropped.len(), cancel, step) {
                One::Added(added) => {
                    step(AddStep::Added(added.clone()));
                    report.added.push(added);
                }
                One::Refused(refused) => {
                    step(AddStep::Refused(refused.clone()));
                    report.refused.push(refused);
                }
                One::Stopped(why) => {
                    report.stopped = Some(why);
                    break;
                }
            }
        }
        report
    }

    fn fetch_art(&self, login: Option<&Login>, cancel: &Cancel, step: &mut dyn FnMut(ArtStep)) -> ArtReport {
        let _turn = self.turn();
        let mut report = ArtReport::default();
        let name = login.map(|l| l.name().to_owned());
        let name = name.as_deref();
        match login.map(|login| crate::Site::sign_in(&Site, login)) {
            Some(Ok(account)) => report.account = Some(account),
            Some(Err(problem)) => report.stopped.push(problem.into()),
            None => report.stopped.push(Stopped::SignIn),
        }
        let signed_in = report.stopped.is_empty();
        let wanted = self.held().wanted;
        let (of, total) = (wanted.files, wanted.bytes);
        let lacking: Vec<CardGame> = self.shelf().games.into_iter().filter(|g| g.art.have < g.art.of).collect();
        let halfway = match name {
            Some("quota") => Some(Stopped::DayUsedUp(Limit::Requests)),
            Some("misses") => Some(Stopped::DayUsedUp(Limit::Misses)),
            Some("pulled") => Some(CardProblem::Gone.into()),
            Some("full") => Some(CardProblem::Full.into()),
            _ => None,
        };
        let without = match name {
            Some("gone") => Some(ArtProblem::Gone),
            Some("changed") => Some(ArtProblem::Changed),
            Some("broken") => Some(ArtProblem::Damaged),
            _ => None,
        };
        // Without ScreenScraper only the first few pictures come, which are IGDB's.
        let last = if signed_in { FILES } else { 4 };
        let rounds = lacking.iter().flat_map(|g| (0..PICTURES).map(move |n| (g, n)));
        let rounds = rounds.chain(lacking.iter().flat_map(|g| (PICTURES..FILES).map(move |n| (g, n))));
        for (game, n) in rounds.filter(|(game, n)| *n < last && *n >= game.art.have) {
            if cancel.is_cancelled() {
                report.stopped.push(Stopped::Cancelled);
                break;
            }
            if let Some(why) = halfway.as_ref().filter(|_| report.got >= of / 2) {
                report.stopped.push(why.clone());
                break;
            }
            if name == Some("slow") && report.got % 10 == 9 {
                step(ArtStep::Waiting { seconds: 5 });
                sleep(self.pace * 20);
            }
            let (file, bytes) = match n {
                PICTURES => (ArtFile::Video, VIDEO),
                n if n > PICTURES => (ArtFile::Still, 0),
                _ => (ArtFile::Picture, PICTURE),
            };
            for part in 0..=bytes / 1_000_000 {
                let bytes = report.bytes + part * 1_000_000;
                step(ArtStep::Coming { title: game.title.clone(), done: report.got, of, bytes, total });
                sleep(self.pace);
            }
            if n == 3
                && let Some(problem) = without
            {
                report.without.push((game.title.clone(), problem));
                continue;
            }
            report.got += 1;
            report.bytes += bytes;
            let mut shelf = self.held();
            if let Some(game) = shelf.games.iter_mut().find(|g| g.key == game.key) {
                game.art.have += 1;
                game.art.video = Some(game.art.video == Some(true) || file == ArtFile::Video);
            }
            count(&mut shelf);
            drop(shelf);
            let path = self.folder.join("Art/igdb").join(format!("{}_{n}.jpg", game.title));
            step(ArtStep::Got { key: game.key.clone(), file, path });
            if n + 1 == FILES {
                step(ArtStep::GameDone { key: game.key.clone() });
            }
        }
        report.wanted = self.held().wanted;
        report
    }
}

pub struct Site;

impl crate::Site for Site {
    fn can_download(&self) -> bool {
        true
    }

    fn sign_in(&self, login: &Login) -> Result<Account, LoginProblem> {
        match login.name() {
            "wrong" | "" => Err(LoginProblem::WrongLogin),
            "closed" => Err(LoginProblem::Closed),
            "offline" => Err(LoginProblem::NoConnection),
            "strange" => Err(LoginProblem::Strange),
            "away" => Err(LoginProblem::TurnedAway),
            _ => Ok(Account { threads: 1, used_today: 120, per_day: 20_000, per_minute: Some(2048) }),
        }
    }
}

/// Like [`Site`], in a build made without Booty's own ScreenScraper login.
pub struct NoSite;

impl crate::Site for NoSite {
    fn can_download(&self) -> bool {
        false
    }

    fn sign_in(&self, _: &Login) -> Result<Account, LoginProblem> {
        Err(LoginProblem::NotInThisBuild)
    }
}

fn known((id, title, system, bytes): (i64, &str, System, u64), have: usize) -> CardGame {
    CardGame {
        key: GameKey::Catalog(id),
        title: title.into(),
        system: Some(system),
        known: true,
        damaged: false,
        files: vec![format!("{}.bin", title.to_lowercase().replace(' ', "_"))],
        bytes,
        art: GameArt { have, of: FILES, video: Some(have > PICTURES), picture: None },
    }
}

fn used(shelf: &Shelf) -> u64 {
    shelf.games.iter().map(|g| g.bytes + g.art.have as u64 * PICTURE).sum()
}

fn count(shelf: &mut Shelf) {
    shelf.wanted = ArtWanted::default();
    for art in shelf.games.iter().map(|g| &g.art).filter(|a| a.have < a.of) {
        let pictures = PICTURES.saturating_sub(art.have);
        let video = usize::from(art.video == Some(false));
        shelf.wanted.files += art.of - art.have;
        shelf.wanted.bytes += pictures as u64 * PICTURE + video as u64 * VIDEO;
        shelf.wanted.from_screenscraper += (PICTURES - 4).min(pictures) + video;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Site as _;

    fn card(games: usize) -> Card {
        Card::new("/nowhere", games, Duration::ZERO)
    }

    #[test]
    fn every_word_has_its_result() {
        let card = card(2);
        let names = ["a.bin", "unknown.bin", "there.bin", "damaged.bin", "big.bin", "text.bin", "x.7z", "badzip"];
        let names: Vec<PathBuf> =
            names.iter().chain(&["empty", "unreadable", "pulled", "b.bin"]).map(Into::into).collect();
        let report = card.add(&names, &Cancel::new(), &mut |_| {});
        assert_eq!((report.added.len(), report.refused.len()), (2, 8));
        assert_eq!(report.stopped, Some(CardProblem::Gone.into()));
        assert_eq!(card.shelf().games.len(), 4);
        assert!(report.refused.iter().all(|r| r.why.to_string().ends_with('.')));
    }

    #[test]
    fn art_comes_stops_and_carries_on() {
        let card = card(4);
        let before = card.shelf().wanted;
        let run = |name: &str| card.fetch_art(Some(&Login::new(name, "x")), &Cancel::new(), &mut |_| {});
        let half = run("quota");
        assert_eq!(half.stopped, [Stopped::DayUsedUp(Limit::Requests)]);
        assert!(half.wanted.files < before.files && half.wanted.files > 0);
        let rest = run("me");
        assert_eq!((rest.stopped.len(), rest.wanted), (0, ArtWanted::default()));
        assert_eq!(half.got + rest.got, before.files);
    }

    #[test]
    fn cancelling_stops() {
        let (card, cancel) = (card(4), Cancel::new());
        let report = card.fetch_art(Some(&Login::new("me", "x")), &cancel, &mut |_| cancel.cancel());
        assert_eq!((report.got, report.stopped), (1, vec![Stopped::Cancelled]));
        assert_eq!(card.scan(&cancel, &mut |_| {}), Err(Stopped::Cancelled));
    }

    #[test]
    fn a_login_never_prints() {
        let login = Login::new("someone", "secret");
        assert_eq!(format!("{login:?}"), "Login(hidden)");
        assert_eq!(Site.sign_in(&Login::new("wrong", "")), Err(LoginProblem::WrongLogin));
    }
}
