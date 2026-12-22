//! What Booty can do for a game beyond sending it as it is: show the whole
//! cast, play without coins, keep it quiet, and choose its own settings.
//!
//! A patch belongs to one game and one size of file. The title inside says
//! which game it is, because a patch of a few bytes can fit a file it was never
//! made for.

use std::collections::BTreeMap;

use crate::header::Region;
use crate::identify::Identity;
use crate::prepare::{Choice, EepromPlan, Half, Patch, PrepareError, Request};
use crate::settings::naomi::has_definition;

/// What the owner wants from a game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extras {
    pub unlock: bool,
    pub free_play: bool,
    pub mute: bool,
    /// The game's own settings: names and labels of values, as in its definition file.
    pub settings: BTreeMap<String, String>,
}

/// How to give a game what the owner wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub request: Request,
    /// The patches in the request that unlock something.
    unlock_patches: Vec<String>,
    unlock_setting: bool,
}

#[derive(Debug, thiserror::Error)]
#[error("no unlock is known for this file")]
pub struct NoUnlock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Unlock,
    FreePlay,
    Mute,
}

struct Known {
    /// As written in the file. For a conversion, the original game's.
    title: &'static str,
    kind: Kind,
    name: &'static str,
    text: &'static str,
}

macro_rules! patch {
    ($title:literal, $kind:ident, $name:literal) => {
        Known {
            title: $title,
            kind: Kind::$kind,
            name: $name,
            text: include_str!(concat!("../assets/patches/", $name)),
        }
    };
}

/// The patches the catalog lists for files we have tried them on.
const PATCHES: &[Known] = &[
    patch!("CAPCOM VS SNK  JAPAN", Unlock, "Capcom_vs_SNK_Millenium_Fight_2000_unlocked.binpatch"),
    patch!("CAPCOM VS SNK  JAPAN", FreePlay, "CapcomVsSNKMillenniumFight_freeplay.binpatch"),
    patch!("CAPCOM VS SNK  JAPAN", Mute, "Capcom_vs_SNK_Millenium_Fight_2000_regular_or_Pro_no_attract.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", Unlock, "Capcom_vs_SNK_2_Millionaire_Fighting_2001_unlocked.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", FreePlay, "CapcomVsSNK2_Millionaire_fighting_freeplay.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", Mute, "CapcomVsSNK2_Millionaire_fighting_no_attract.binpatch"),
    patch!("CAPCOM VS SNK PRO  JAPAN", FreePlay, "Capcom_vs_SNK_Millenium_Fight_2000_Pro_freeplay.binpatch"),
    patch!("CAPCOM VS SNK PRO  JAPAN", Mute, "Capcom_vs_SNK_Millenium_Fight_2000_regular_or_Pro_no_attract.binpatch"),
    patch!("DEAD OR ALIVE 2", FreePlay, "Dead_or_Alive_2_Millennium_freeplay.binpatch"),
    patch!("DEAD OR ALIVE 2", Mute, "Dead_or_Alive_2_no_attract.binpatch"),
    patch!("GUILTY GEAR XX ACCENT CORE", FreePlay, "Guilty_Gear_XX_Accent_Core_freeplay.binpatch"),
    patch!("GUILTY GEAR XX ACCENT CORE", Mute, "Guilty_Gear_XX_Accent_Core_no_attract.binpatch"),
    patch!("MARVEL VS CAPCOM2  JAPAN", Unlock, "MarvelVsCapcom2_unlocked.binpatch"),
    patch!("MARVEL VS CAPCOM2  JAPAN", Mute, "MarvelVsCapcom2_no_attract.binpatch"),
    patch!("MELTY BLOOD ACT CADENZA VER B", FreePlay, "Melty_Blood_Act_Cadenza_ver_a_freeplay.binpatch"),
    patch!("MELTY BLOOD ACT CADENZA VER B", Mute, "Melty_Blood_Act_Cadenza_ver_a_no_attract.binpatch"),
    patch!("MELTY BLOOD ACTRESS AGAIN", FreePlay, "MeltyBloodActressAgain_freeplay.binpatch"),
    patch!("MELTY BLOOD ACTRESS AGAIN", Mute, "MeltyBloodActressAgain_no_attract.binpatch"),
    patch!("MOERO JUSTICE GAKUEN  JAPAN", FreePlay, "Moero_Justice_Gakuen_Project_Justice_unlocked_freeplay.binpatch"),
    patch!("MOERO JUSTICE GAKUEN  JAPAN", Mute, "Moero_Justice_Gakuen_Project_Justice_unlocked_no_attract.binpatch"),
    patch!("STREET FIGHTER ZERO3 UPPER", FreePlay, "StreetFighterZero3Upper_freeplay.binpatch"),
    patch!("STREET FIGHTER ZERO3 UPPER", Mute, "StreetFighterZero3Upper_no_attract.binpatch"),
    patch!("THE KING OF FIGHTERS XI", Unlock, "the_king_of_fighters_xi-all_fighters.patch"),
    patch!("The Rumble Fish", Unlock, "the_rumble_fish-characters_unlocked.patch"),
    patch!("The Rumble Fish 2", Unlock, "the_rumble_fish_2-unlocked.patch"),
];

/// Unlocks that are a setting: serial, setting, value. The cabinet's memory may
/// hold "locked" from before, and settings are written again at every boot.
const UNLOCK_SETTINGS: [(&[u8; 4], &str, &str); 1] = [(b"BBG0", "Character Unlock Level", "Full Unlock")];

/// Works out what to ask of [`crate::prepare`]. An unlock that is wanted and not known is an error.
/// So is every other wish that cannot be met, but that only shows when preparing.
pub fn plan(file: &Identity, wanted: &Extras) -> Result<Plan, NoUnlock> {
    let serial = file.naomi.as_ref().map(|label| label.serial);
    let mut request = Request::default();
    let mut choices: Vec<Choice> =
        wanted.settings.iter().map(|(name, value)| Choice::new(Half::Game, name, value)).collect();

    let (mut unlock_patches, mut unlock_setting) = (Vec::new(), false);
    if wanted.unlock {
        request.patches = patches(file, Kind::Unlock);
        unlock_patches = request.patches.iter().map(|patch| patch.name.clone()).collect();
        // Last, so that it wins over the owner's own choice of the same setting.
        if let Some((_, name, value)) = UNLOCK_SETTINGS.iter().find(|(game, ..)| serial == Some(**game)) {
            choices.push(Choice::new(Half::Game, *name, *value));
            unlock_setting = true;
        }
        if unlock_patches.is_empty() && !unlock_setting {
            return Err(NoUnlock);
        }
    }
    if wanted.free_play {
        if serial.is_some_and(has_definition) {
            choices.push(Choice::free_play());
        } else {
            let found = patches(file, Kind::FreePlay);
            request.force_free_play = found.is_empty();
            request.patches.extend(found);
        }
    }
    if wanted.mute {
        let found = patches(file, Kind::Mute);
        request.force_silent_attract = found.is_empty();
        request.patches.extend(found);
    }
    if !choices.is_empty() {
        // Japan is what the source takes when nobody says which region the cabinet is.
        request.eeprom = Some(EepromPlan::Choices { region: Region::Japan, choices });
    }
    Ok(Plan { request, unlock_patches, unlock_setting })
}

impl Plan {
    /// Whether this error means that the unlock could not be applied.
    pub fn lost_unlock(&self, error: &PrepareError) -> bool {
        match error {
            PrepareError::Patch { name, .. } => self.unlock_patches.contains(name),
            PrepareError::Settings(_) => self.unlock_setting,
            PrepareError::UnknownSetting(name)
            | PrepareError::FixedSetting(name)
            | PrepareError::UnknownValue { setting: name, .. } => {
                self.unlock_setting && UNLOCK_SETTINGS.iter().any(|(_, setting, _)| setting == name)
            }
            PrepareError::File(_) | PrepareError::FreePlay(_) | PrepareError::Silence(_) | PrepareError::Sram(_) => {
                false
            }
        }
    }
}

fn patches(file: &Identity, kind: Kind) -> Vec<Patch> {
    let old = file.atomiswave.as_ref().and_then(|label| label.title.as_ref());
    let title = old.or_else(|| file.naomi.as_ref()?.titles.first());
    let known = PATCHES.iter().filter(|known| known.kind == kind && title.is_some_and(|title| title == known.title));
    known.map(|known| Patch::new(known.name, known.text)).filter(|patch| patch.file_size() == Some(file.size)).collect()
}
