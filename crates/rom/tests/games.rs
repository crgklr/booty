//! Craig's own games, read only. Needs `BOOTY_TEST_ROMS`; without it these
//! tests say they were skipped.
#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use booty_rom::header::Region;
use booty_rom::settings::naomi::SettingsManager;
use booty_rom::{Choice, EepromPlan, Half, Request, identify, prepare};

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
