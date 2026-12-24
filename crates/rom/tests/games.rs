//! Craig's own games, read only. Needs `BOOTY_TEST_ROMS`; without it these
//! tests say they were skipped.
#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use booty_rom::header::Region;
use booty_rom::settings::naomi::SettingsManager;
use booty_rom::{Choice, EepromPlan, Extras, Half, Outcome, Request, identify, plan, prepare, takes};

fn games() -> Option<Vec<PathBuf>> {
    let Some(folder) = std::env::var_os("BOOTY_TEST_ROMS") else {
        eprintln!("skipped: BOOTY_TEST_ROMS is not set");
        return None;
    };
    let games: Vec<PathBuf> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    assert!(!games.is_empty());
    Some(games)
}

#[test]
fn every_game_says_what_it_is() {
    for path in games().into_iter().flatten() {
        let identity = identify(&mut File::open(&path).unwrap()).unwrap();
        let naomi = identity.naomi.unwrap_or_else(|| panic!("no label in {}", path.display()));
        let old = identity.atomiswave.and_then(|label| label.title);
        assert!(old.is_some() || !naomi.titles[0].is_empty(), "no title in {}", path.display());
    }
}

#[test]
fn marvel_vs_capcom_2_is_unlocked_and_free() {
    let mut found = false;
    for path in games().into_iter().flatten() {
        let mut file = File::open(&path).unwrap();
        if identify(&mut file).unwrap().naomi.unwrap().serial != *b"BBG0" {
            continue;
        }
        found = true;
        let unlock = Choice::new(Half::Game, "Character Unlock Level", "Full Unlock");
        let choices = vec![Choice::free_play(), unlock];
        let eeprom = Some(EepromPlan::Choices { region: Region::Usa, choices });
        let mut image = prepare(file, &Request { eeprom, ..Request::default() }).unwrap();

        // The settings travel in the piece of code attached to the end.
        let size = fs::metadata(&path).unwrap().len();
        image.seek(SeekFrom::Start(size)).unwrap();
        let mut attached = Vec::new();
        (&mut image).take(1 << 20).read_to_end(&mut attached).unwrap();
        assert_eq!(size + attached.len() as u64, image.len());
        let manager = SettingsManager::built_in();
        let settings = attached
            .windows(128)
            .filter(|bytes| booty_rom::eeprom::validate(bytes, Some(*b"BBG0")))
            .map(|bytes| manager.from_eeprom(bytes).unwrap())
            .next()
            .unwrap();
        let value = |half: &booty_rom::settings::model::Settings, name: &str| {
            half.settings.iter().find(|setting| setting.name == name).unwrap().current.unwrap().value
        };
        assert_eq!(value(&settings.system, "Coin Assignments"), 0x1A);
        assert_eq!(value(&settings.game, "Character Unlock Level"), 4);
    }
    assert!(found || std::env::var_os("BOOTY_TEST_ROMS").is_none());
}

#[test]
fn the_real_files_take_their_region_and_unlock() {
    for path in games().into_iter().flatten() {
        let mut file = File::open(&path).unwrap();
        let identity = identify(&mut file).unwrap();
        let expected = match &identity.naomi.as_ref().unwrap().serial {
            b"BBG0" => "runs as USA",
            b"BDV0" => "runs as Japan",
            _ => continue,
        };
        let can = takes(&mut file).unwrap();
        assert!(can.unlock && can.free_play && can.mute, "{}", path.display());
        let plan = plan(&identity, &Extras { unlock: true, ..Extras::default() }).unwrap();
        let image = prepare(file, &plan.request).unwrap();
        let patches = image.patches();
        assert!(patches.contains(&(expected.to_owned(), Outcome::Applied)), "{patches:?}");
        eprintln!("{}: {patches:?}", path.display());
    }
}

/// What goes to the cabinet when nobody has changed an option, compared with the file byte by byte.
#[test]
fn what_is_sent_differs_from_the_file() {
    for path in games().into_iter().flatten() {
        let mut file = File::open(&path).unwrap();
        let identity = identify(&mut file).unwrap();
        let can = takes(&mut file).unwrap();
        let wanted = Extras { unlock: can.unlock, free_play: can.free_play, ..Extras::default() };
        let plan = plan(&identity, &wanted).unwrap();
        let mut image = prepare(File::open(&path).unwrap(), &plan.request).unwrap();
        let mut original = File::open(&path).unwrap();
        original.rewind().unwrap();
        image.rewind().unwrap();
        let (mut a, mut b, mut at, mut changed) = (vec![0; 1 << 20], vec![0; 1 << 20], 0, Vec::new());
        loop {
            let got = original.read(&mut a).unwrap();
            if got == 0 {
                break;
            }
            image.read_exact(&mut b[..got]).unwrap();
            if a[..got] != b[..got] {
                changed.extend((0..got).filter(|&n| a[n] != b[n]).map(|n| (at + n, a[n], b[n])));
            }
            at += got;
        }
        let mut more = Vec::new();
        image.read_to_end(&mut more).unwrap();
        let generic = Request { force_free_play: true, ..Request::default() };
        let generic = prepare(File::open(&path).unwrap(), &generic).is_ok();
        eprintln!(
            "{}: unlock {} free play {}; {:?}; {} bytes changed, {} added; code can be told free play: {generic}",
            path.file_name().unwrap().display(),
            can.unlock,
            can.free_play,
            image.patches(),
            changed.len(),
            more.len()
        );
        let shown: Vec<String> = changed.iter().take(40).map(|(n, a, b)| format!("{n:X}:{a:02X}>{b:02X}")).collect();
        eprintln!("    {}", shown.join(" "));
        // Free play is in the code itself, so nothing the board has saved can undo it.
        let is_told = changed.windows(2).any(|w| w[0].0 + 1 == w[1].0 && (w[0].2, w[1].2) == (0x1A, 0xE0));
        assert_eq!(can.free_play, is_told, "{}", path.display());
        // The same for the unlocks that are a saved setting: where the code reads it, and the value it gets instead.
        let read: Option<(usize, &[u8])> =
            match (&identity.naomi.as_ref().unwrap().serial, path.metadata().unwrap().len()) {
                (b"BBG0", _) => Some((0xAA30, &[0xFF, 0xFF, 0xFF, 0xF8, 0xFF, 0xFF, 0xFF, 0x07])),
                (b"BDV0", _) => Some((0x221A, &[0x03, 0xE2])),
                (b"BCL0", _) => Some((0x2BB2, &[0xFF, 0x1F])),
                // Another game has this serial too.
                (b"ABC0", 125_829_120) => Some((0x240E, &[0x07, 0xE3])),
                _ => None,
            };
        if let Some((at, value)) = read {
            let mut sent = vec![0; value.len()];
            image.seek(SeekFrom::Start(at as u64)).unwrap();
            image.read_exact(&mut sent).unwrap();
            assert_eq!(sent, value, "{}", path.display());
        }
    }
}
