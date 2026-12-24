//! Preparing made-up games, where every byte is known.
//! How the results compare to the original tools is for parity/rom to judge.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, SeekFrom};

use booty_rom::header::{Executable, Header, Region, Section};
use booty_rom::rom_patch::SettingsPatcher;
use booty_rom::{
    Choice, EepromPlan, Error, Extras, Half, NoUnlock, Outcome, OwnSetting, Patch, PrepareError, Request, Wish,
    identify, own_settings, plan, prepare, sha1,
};

/// A game with this serial and nothing else in it.
fn game(serial: &[u8; 4], size: usize) -> Cursor<Vec<u8>> {
    let mut header = Header::default();
    let section = Section { offset: 0x1000, length: 0x100, load_address: 0x0C02_1000 };
    header.set_main_executable(&Executable { entrypoint: 0x0C02_1000, sections: vec![section] }).unwrap();
    let mut bytes = header.data().to_vec();
    // Not by `set_serial`, which refuses the placeholder ABC0 as the source does.
    bytes[0x134..0x138].copy_from_slice(serial);
    bytes.resize(size, 0);
    Cursor::new(bytes)
}

fn unlock() -> Patch {
    Patch::new("unlock", "# File size: 8192\n\n1100: 00 00 -> 0C 01\r\n1200: * -> 05\n")
}

fn choices(choices: Vec<Choice>) -> Request {
    Request { eeprom: Some(EepromPlan::Choices { region: Region::Usa, choices }), ..Request::default() }
}

#[test]
fn nothing_asked_changes_nothing() {
    let file = game(b"BBG0", 0x2000);
    let mut image = prepare(file.clone(), &Request::default()).unwrap();
    let mut out = Vec::new();
    image.read_to_end(&mut out).unwrap();
    assert_eq!(out, *file.get_ref());
    assert_eq!(image.crc().unwrap(), !crc32fast::hash(file.get_ref()));
    assert!(image.patches().is_empty());
}

#[test]
fn a_patch_is_applied_once() {
    let request = Request { patches: vec![unlock()], ..Request::default() };
    let mut image = prepare(game(b"BBG0", 0x2000), &request).unwrap();
    assert_eq!(image.patches(), [("unlock".to_owned(), Outcome::Applied)]);
    let mut patched = Vec::new();
    image.read_to_end(&mut patched).unwrap();
    assert_eq!(patched[0x1100..0x1102], [0x0C, 1]);
    assert_eq!(patched[0x1200], 5);

    let again = prepare(Cursor::new(patched.clone()), &request).unwrap();
    assert_eq!(again.patches(), [("unlock".to_owned(), Outcome::AlreadyInFile)]);
    assert_eq!(again.crc().unwrap(), !crc32fast::hash(&patched));
}

#[test]
fn a_patch_that_does_not_fit_is_named() {
    let refuse = |file, patch: Patch| {
        let request = Request { patches: vec![patch], ..Request::default() };
        match prepare(file, &request) {
            Err(PrepareError::Patch { name, reason }) => (name, reason),
            Err(other) => panic!("wrong error: {other}"),
            Ok(_) => panic!("accepted"),
        }
    };
    let (name, reason) = refuse(game(b"BBG0", 0x2001), unlock());
    assert_eq!(name, "unlock");
    assert!(matches!(reason, Error::Diff(_)));
    // Half there is not there.
    let mut half = game(b"BBG0", 0x2000);
    half.get_mut()[0x1100] = 0x0C;
    assert!(matches!(refuse(half, unlock()).1, Error::Diff(_)));
    // An empty file would otherwise pass for a successful unlock.
    assert!(matches!(refuse(game(b"BBG0", 0x2000), Patch::new("empty", "# nothing\n")).1, Error::Diff(_)));
}

#[test]
fn settings_are_chosen_by_name() {
    let request = choices(vec![Choice::free_play(), Choice::new(Half::Game, "Character Unlock Level", "Full Unlock")]);
    let file = game(b"BBG0", 0x2000);
    let mut image = prepare(file.clone(), &request).unwrap();
    assert!(image.len() > 0x2000);
    let mut out = Vec::new();
    image.read_to_end(&mut out).unwrap();
    assert_eq!(out.len() as u64, image.len());

    let eeprom = SettingsPatcher::new(&out, None).unwrap().get_eeprom().unwrap().unwrap();
    let settings = booty_rom::settings::naomi::SettingsManager::built_in().from_eeprom(&eeprom).unwrap();
    let current = |half: &booty_rom::settings::model::Settings, name: &str| {
        half.settings.iter().find(|setting| setting.name == name).unwrap().current.unwrap().value
    };
    assert_eq!(current(&settings.system, "Coin Assignments"), 0x1A);
    assert_eq!(current(&settings.game, "Character Unlock Level"), 4);
}

#[test]
fn unknown_settings_are_errors() {
    let refuse = |choice| prepare(game(b"BBG0", 0x2000), &choices(vec![choice])).err().unwrap();
    let error = refuse(Choice::new(Half::Game, "Coin Assignments", "#27 (Free Play)"));
    assert!(matches!(error, PrepareError::UnknownSetting(name) if name == "Coin Assignments"));
    let error = refuse(Choice::new(Half::Game, "Character Unlock Level", "Everything"));
    assert!(matches!(error, PrepareError::UnknownValue { value, .. } if value == "Everything"));
}

#[test]
fn a_file_that_is_no_game_takes_no_settings() {
    for size in [0, 4, 0x2000] {
        let nonsense = || Cursor::new(vec![7; size]);
        assert!(matches!(prepare(nonsense(), &choices(vec![])), Err(PrepareError::Settings(_))));
        assert_eq!(prepare(nonsense(), &Request::default()).unwrap().len(), size as u64);
        let identity = identify(&mut nonsense()).unwrap();
        assert_eq!((identity.size, identity.naomi, identity.atomiswave), (size as u64, None, None));
    }
}

#[test]
fn protected_games_need_their_own_patch_first() {
    // The right serial on the wrong file: the protection cannot be removed.
    let error = prepare(game(b"BAC0", 0x2000), &choices(vec![])).err().unwrap();
    assert!(matches!(error, PrepareError::Patch { name, .. } if name == "CrazyTaxi_noprotect"));
    // With nothing attached there is nothing to notice.
    assert!(prepare(game(b"BAC0", 0x2000), &Request::default()).is_ok());
}

#[test]
fn generic_patches_say_when_they_find_nothing() {
    let free = Request { force_free_play: true, ..Request::default() };
    assert!(matches!(prepare(game(b"BBG0", 0x2000), &free), Err(PrepareError::FreePlay(_))));
    let quiet = Request { force_silent_attract: true, ..Request::default() };
    assert!(matches!(prepare(game(b"BBG0", 0x2000), &quiet), Err(PrepareError::Silence(_))));
}

#[test]
fn an_image_can_go_to_the_thread_that_sends_it() {
    let mut image = prepare(game(b"BBG0", 0x2000), &Request::default()).unwrap();
    let count = std::thread::spawn(move || std::io::copy(&mut image, &mut std::io::sink()).unwrap()).join().unwrap();
    assert_eq!(count, 0x2000);
}

#[test]
fn an_image_seeks_like_a_file() {
    let request = Request { patches: vec![unlock()], ..Request::default() };
    let mut image = prepare(game(b"BBG0", 0x2000), &request).unwrap();
    let mut two = [0; 2];
    image.seek(SeekFrom::End(-0xF00)).unwrap();
    image.read_exact(&mut two).unwrap();
    assert_eq!(two, [0x0C, 1]);
    assert_eq!(image.seek(SeekFrom::Current(-2)).unwrap(), 0x1100);
    assert!(image.seek(SeekFrom::Current(-0x1101)).is_err());
    assert_eq!(image.seek(SeekFrom::Start(u64::MAX)).unwrap(), u64::MAX);
    assert_eq!(image.read(&mut two).unwrap(), 0);
}

#[test]
fn labels_are_read() {
    let mut file = game(b"ABC0", 0x10000);
    let label = b"SYSTEM_X_APP    SNK PLAYMORE                    SAMURAI SPIRITS 6               20050829";
    file.get_mut()[0xFF00..0xFF00 + label.len()].copy_from_slice(label);
    let identity = identify(&mut file).unwrap();
    assert_eq!(identity.naomi.unwrap().serial, *b"ABC0");
    let old = identity.atomiswave.unwrap();
    assert_eq!(old.maker.unwrap(), "SNK PLAYMORE");
    assert_eq!(old.title.unwrap(), "SAMURAI SPIRITS 6");
    assert_eq!(old.date.unwrap().to_string(), "2005-08-29");
    file.get_mut()[0xFF50] = 0xFF;
    assert_eq!(identify(&mut file).unwrap().atomiswave.unwrap().date, None);
    // "abc", the example in the standard.
    let known = "a9993e364706816aba3e25717850c26c9cd0d89d";
    let hash: String = sha1(&mut Cursor::new(b"abc")).unwrap().iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(hash, known);
}

fn wanted(file: &mut Cursor<Vec<u8>>, extras: Extras) -> Result<Request, NoUnlock> {
    plan(&identify(file).unwrap(), &extras).map(|plan| plan.request)
}

#[test]
fn an_unlock_by_setting_needs_no_patch_and_wins_over_the_owner() {
    let locked = [("Character Unlock Level".to_owned(), "No Unlocks".to_owned())].into();
    let request = wanted(
        &mut game(b"BBG0", 0x2000),
        Extras { unlock: true, free_play: true, region: Region::Korea, settings: locked, ..Extras::default() },
    );
    let request = request.unwrap();
    assert!(request.patches.is_empty() && !request.force_free_play);
    let Some(EepromPlan::Choices { choices, region: Region::Korea }) = request.eeprom else { panic!("no settings") };
    assert_eq!(choices[0], Choice::new(Half::Game, "Region", "Korea"), "first, so that the owner's own wins");
    assert_eq!(choices[2], Choice::new(Half::Game, "Character Unlock Level", "Full Unlock"));
    assert_eq!(choices[3], Choice::free_play());
}

#[test]
fn a_game_without_a_known_unlock_is_refused_and_plain_wishes_are_plain() {
    let mut file = game(b"ABC0", 0x2000);
    assert!(wanted(&mut file, Extras { unlock: true, ..Extras::default() }).is_err());
    assert_eq!(wanted(&mut file, Extras::default()).unwrap(), Request::default());
    let quiet = wanted(&mut file, Extras { mute: true, ..Extras::default() }).unwrap();
    assert_eq!(quiet, Request { force_silent_attract: true, ..Request::default() });
}

#[test]
fn a_wish_that_cannot_be_met_is_named() {
    let unmet = |serial, extras| {
        let mut file = game(serial, 0x2000);
        let plan = plan(&identify(&mut file).unwrap(), &extras).unwrap();
        plan.unmet(&prepare(file, &plan.request).err().unwrap())
    };
    assert_eq!(unmet(b"ABC0", Extras { free_play: true, ..Extras::default() }), Some(Wish::FreePlay));
    assert_eq!(unmet(b"ABC0", Extras { mute: true, ..Extras::default() }), Some(Wish::Mute));
    // Crazy Taxi's protection cannot be taken out of this file, so nothing can be attached.
    assert_eq!(unmet(b"BAC0", Extras { free_play: true, ..Extras::default() }), Some(Wish::FreePlay));
    let OwnSetting { name, default, .. } = own_settings(*b"BAC0", 0x2000, Region::Japan, &chosen(&[])).remove(0);
    let one = Extras { settings: chosen(&[(&name, &default)]), ..Extras::default() };
    assert_eq!(unmet(b"BAC0", one), Some(Wish::Setting(name)));
}

fn chosen(all: &[(&str, &str)]) -> BTreeMap<String, String> {
    all.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect()
}

/// The image a game with this serial becomes, and which choices were left out.
fn made(serial: &[u8; 4], region: Region, settings: &[(&str, &str)]) -> (Vec<u8>, Vec<String>) {
    let mut file = game(serial, 0x2000);
    let wanted = Extras { unlock: true, region, settings: chosen(settings), ..Extras::default() };
    let plan = plan(&identify(&mut file).unwrap(), &wanted).unwrap();
    let mut out = Vec::new();
    prepare(file, &plan.request).unwrap().read_to_end(&mut out).unwrap();
    (out, plan.ignored)
}

#[test]
fn a_choice_that_is_not_possible_counts_as_the_default() {
    let plain = made(b"BBG0", Region::Usa, &[]).0;
    for (name, value) in [
        ("Difficulty", "9"),
        ("Gone", "On"),
        ("Voice Type", "On"),
        ("VM Write", "On"),
        ("Region", "Mars"),
        ("Unknown", "1"),
    ] {
        assert_eq!(made(b"BBG0", Region::Usa, &[(name, value)]), (plain.clone(), vec![name.to_owned()]), "{name}");
    }
    let event = made(b"BBG0", Region::Usa, &[("Event", "On")]);
    assert_ne!(event.0, plain);
    assert_eq!(made(b"BBG0", Region::Usa, &[("Continue", "Off"), ("Event", "On")]), (event.0, vec!["Continue".into()]));
    // A game whose settings nobody knows.
    let plan = plan(
        &identify(&mut game(b"ABC0", 0x2000)).unwrap(),
        &Extras { settings: chosen(&[("Difficulty", "3")]), ..Extras::default() },
    );
    let plan = plan.unwrap();
    assert_eq!((plan.request, plan.ignored), (Request::default(), vec!["Difficulty".to_owned()]));
}

#[test]
fn every_choice_offered_is_accepted_and_changes_the_image() {
    for region in Region::ALL {
        let plain = made(b"BBG0", region, &[]).0;
        for setting in own_settings(*b"BBG0", 0x2000, region, &chosen(&[])) {
            assert_eq!(setting.current, setting.default);
            for choice in &setting.choices {
                let (image, ignored) = made(b"BBG0", region, &[(&setting.name, choice)]);
                assert!(ignored.is_empty(), "{setting:?} {choice}");
                assert_eq!(image == plain, *choice == setting.default, "{setting:?} {choice}");
            }
        }
    }
}

const MVC2: (u64, [u64; 2]) = (143_242_752, [0x1D8390, 0x3CC020]);
const CVS2: (u64, [u64; 2]) = (159_383_552, [0x116450, 0x20BAD0]);

/// As large as the real one, and empty but for the function that tells the region and the two places that fill it in.
fn regional(serial: &[u8; 4], (size, at): (u64, [u64; 2])) -> Cursor<Vec<u8>> {
    let mut file = game(serial, size as usize);
    for at in at {
        file.get_mut()[at as usize..][..10].copy_from_slice(&[0x11, 0xD0, 0x0B, 0, 9, 0, 9, 0, 9, 0]);
        file.get_mut()[at as usize + 0x3D4..][..2].copy_from_slice(&[0xC3, 0x66]);
        file.get_mut()[at as usize + 0x564..][..2].copy_from_slice(&[0xB3, 0x66]);
    }
    file
}

/// The region in both copies, the same in all three places of each, or `None` if they were left alone.
fn runs_as(file: &Cursor<Vec<u8>>, (_, at): (u64, [u64; 2]), extras: Extras) -> [Option<u8>; 2] {
    let mut file = file.clone();
    let request = wanted(&mut file, extras).unwrap();
    let mut out = Vec::new();
    prepare(file, &request).unwrap().read_to_end(&mut out).unwrap();
    at.map(|at| match (&out[at as usize..][..10], &out[at as usize + 0x3D4..][..2], &out[at as usize + 0x564..][..2]) {
        ([0x11, 0xD0, region, 0xE1, 0x12, 0x20, 0x0B, 0, 9, 0], [a, 0xE6], [b, 0xE6]) if a == region && b == region => {
            Some(*region)
        }
        (_, [0xC3, 0x66], [0xB3, 0x66]) => None,
        other => panic!("only some of it was changed: {other:02X?}"),
    })
}

#[test]
fn two_games_run_as_a_region_of_their_own() {
    let as_usa = Extras { region: Region::Usa, ..Extras::default() };
    let (mvc2, cvs2) = (regional(b"BBG0", MVC2), regional(b"BDV0", CVS2));
    for cabinet in [Extras::default(), as_usa] {
        assert_eq!(runs_as(&mvc2, MVC2, cabinet.clone()), [Some(1); 2]);
        assert_eq!(runs_as(&cvs2, CVS2, cabinet.clone()), [Some(0); 2]);
        let korea = Extras { settings: chosen(&[("Region", "Korea")]), ..cabinet };
        assert_eq!(runs_as(&mvc2, MVC2, korea.clone()), [Some(3); 2]);
        assert_eq!(runs_as(&cvs2, CVS2, korea), [Some(3); 2]);
    }
    // Another version keeps the function elsewhere: it is sent as it is.
    let mut other = mvc2;
    other.get_mut()[MVC2.1[1] as usize] = 0;
    assert_eq!(runs_as(&other, MVC2, Extras::default()), [None; 2]);
}

#[test]
fn settings_name_the_region_the_game_runs_in() {
    let region = |settings| {
        let extras = Extras { free_play: true, settings, ..Extras::default() };
        let request = wanted(&mut regional(b"BBG0", MVC2), extras).unwrap();
        let Some(EepromPlan::Choices { region, choices }) = request.eeprom else { panic!("no settings") };
        (region, choices[0].clone())
    };
    assert_eq!(region(chosen(&[])), (Region::Usa, Choice::new(Half::Game, "Region", "USA")));
    let japan = chosen(&[("Region", "Japan"), ("VM-Kit Type", "SEGA")]);
    assert_eq!(region(japan), (Region::Japan, Choice::new(Half::Game, "Region", "Japan")));
}

#[test]
fn the_region_is_offered_where_it_can_be_chosen() {
    let offered = |serial, size, settings: &[_]| own_settings(serial, size, Region::Japan, &chosen(settings));
    let mvc2 = offered(*b"BBG0", MVC2.0, &[]);
    assert_eq!((mvc2[0].name.as_str(), mvc2[0].default.as_str(), mvc2[0].current.as_str()), ("Region", "USA", "USA"));
    assert_eq!(mvc2[0].choices.len(), 5);
    assert!(!mvc2.iter().any(|setting| setting.name == "VM Write"), "only in Japan");
    let japan = offered(*b"BBG0", MVC2.0, &[("Region", "Japan")]);
    assert_eq!(japan[0].current, "Japan");
    assert!(japan.iter().any(|setting| setting.name == "VM Write"));
    let cvs2 = offered(*b"BDV0", CVS2.0, &[]);
    assert_eq!((cvs2.len(), cvs2[0].default.as_str()), (1, "Japan"), "its other settings are not known");
    assert!(offered(*b"BDV0", 0x2000, &[]).is_empty());
}
