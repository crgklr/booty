//! What Booty can do for a game beyond sending it as it is: show the whole
//! cast, play without coins, keep it quiet, and choose its own settings.
//!
//! A patch belongs to one game and one size of file. The title inside says
//! which game it is, because a patch of a few bytes can fit a file it was never
//! made for.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek};

use crate::error::Error;
use crate::header::Region;
use crate::identify::{Identity, identify};
use crate::prepare::{Choice, EepromPlan, Half, Patch, PrepareError, Request, prepare};
use crate::region;
use crate::settings::json::Int;
use crate::settings::model::Setting;
use crate::settings::naomi::{SettingsManager, has_definition};

/// What the owner wants from a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extras {
    pub unlock: bool,
    pub free_play: bool,
    pub mute: bool,
    /// What the cabinet is set to. Settings start from what the game has for it. Some games run as a region of their
    /// own instead: the setting called "Region", or else what is usual for the game.
    pub region: Region,
    /// The game's own settings: names and labels of values, as in its definition file.
    pub settings: BTreeMap<String, String>,
}

/// Nothing, on a Japanese cabinet: what the source assumes when nobody says.
impl Default for Extras {
    fn default() -> Self {
        Extras { unlock: false, free_play: false, mute: false, region: Region::Japan, settings: BTreeMap::new() }
    }
}

/// One of the things in [`Extras`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wish {
    Unlock,
    FreePlay,
    Mute,
    Setting(String),
}

/// What a file can be given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Takes {
    pub unlock: bool,
    pub free_play: bool,
    pub mute: bool,
    /// The game's own settings, listed by [`own_settings`].
    pub settings: bool,
}

/// How to give a game what the owner wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub request: Request,
    /// Settings that were asked for and are left at their defaults, because the game has no such setting or value, or
    /// does not let it be changed as things are.
    pub ignored: Vec<String>,
    /// What each patch in the request is for.
    patches: Vec<(String, Wish)>,
    /// What each setting in the request is for.
    settings: Vec<(String, Wish)>,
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
    // An unlock that only changes what the game starts from does nothing on a cabinet with settings saved for that
    // game. So each of those has a second one, in the code that reads the saved settings.
    patch!("CAPCOM VS SNK  JAPAN", Unlock, "Capcom_vs_SNK_Millenium_Fight_2000_unlocked.binpatch"),
    patch!("CAPCOM VS SNK  JAPAN", Unlock, "Capcom_vs_SNK_Millenium_Fight_2000_always_unlocked.binpatch"),
    patch!("CAPCOM VS SNK  JAPAN", FreePlay, "CapcomVsSNKMillenniumFight_freeplay.binpatch"),
    patch!("CAPCOM VS SNK  JAPAN", Mute, "Capcom_vs_SNK_Millenium_Fight_2000_regular_or_Pro_no_attract.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", Unlock, "Capcom_vs_SNK_2_Millionaire_Fighting_2001_unlocked.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", Unlock, "Capcom_vs_SNK_2_Millionaire_Fighting_2001_always_unlocked.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", FreePlay, "CapcomVsSNK2_Millionaire_fighting_freeplay.binpatch"),
    patch!("CAPCOM VS SNK 2  JAPAN", Mute, "CapcomVsSNK2_Millionaire_fighting_no_attract.binpatch"),
    // Only what the game starts from when the cabinet has nothing saved, so the second one makes sure.
    patch!("CAPCOM VS SNK PRO  JAPAN", FreePlay, "Capcom_vs_SNK_Millenium_Fight_2000_Pro_freeplay.binpatch"),
    patch!("CAPCOM VS SNK PRO  JAPAN", FreePlay, "Capcom_vs_SNK_Millenium_Fight_2000_Pro_always_freeplay.binpatch"),
    patch!("CAPCOM VS SNK PRO  JAPAN", Mute, "Capcom_vs_SNK_Millenium_Fight_2000_regular_or_Pro_no_attract.binpatch"),
    patch!("DEAD OR ALIVE 2", FreePlay, "Dead_or_Alive_2_Millennium_freeplay.binpatch"),
    patch!("DEAD OR ALIVE 2", Mute, "Dead_or_Alive_2_no_attract.binpatch"),
    patch!("GUILTY GEAR XX ACCENT CORE", FreePlay, "Guilty_Gear_XX_Accent_Core_freeplay.binpatch"),
    patch!("GUILTY GEAR XX ACCENT CORE", Mute, "Guilty_Gear_XX_Accent_Core_no_attract.binpatch"),
    patch!("MARVEL VS CAPCOM2  JAPAN", Unlock, "MarvelVsCapcom2_unlocked.binpatch"),
    patch!("MARVEL VS CAPCOM2  JAPAN", Unlock, "MarvelVsCapcom2_always_unlocked.binpatch"),
    patch!("MARVEL VS CAPCOM2  JAPAN", FreePlay, "MarvelVsCapcom2_always_freeplay.binpatch"),
    patch!("MARVEL VS CAPCOM2  JAPAN", Mute, "MarvelVsCapcom2_no_attract.binpatch"),
    patch!("MELTY BLOOD ACT CADENZA VER B", FreePlay, "Melty_Blood_Act_Cadenza_ver_a_freeplay.binpatch"),
    patch!("MELTY BLOOD ACT CADENZA VER B", Mute, "Melty_Blood_Act_Cadenza_ver_a_no_attract.binpatch"),
    patch!("MELTY BLOOD ACTRESS AGAIN", FreePlay, "MeltyBloodActressAgain_freeplay.binpatch"),
    patch!("MELTY BLOOD ACTRESS AGAIN", Mute, "MeltyBloodActressAgain_no_attract.binpatch"),
    // The game releases its hidden characters by how many minutes the cabinet has been on. This is the set it always has.
    patch!("MOERO JUSTICE GAKUEN  JAPAN", Unlock, "Moero_Justice_Gakuen_Project_Justice_always_unlocked.binpatch"),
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

/// What the games that have one call the setting for the region they run in, and what the owner's choice is called.
pub const REGION: &str = "Region";

/// Works out what to ask of [`crate::prepare`]. An unlock that is wanted and not known is an error.
/// So is every other wish that cannot be met, but that only shows when preparing.
pub fn plan(file: &Identity, wanted: &Extras) -> Result<Plan, NoUnlock> {
    let serial = file.naomi.as_ref().map(|label| label.serial);
    let mut request = Request::default();
    let mut wishes = wanted.settings.clone();
    let mut ignored = Vec::new();
    let mut region = wanted.region;
    let asked = wishes.remove(REGION);
    if let Some(game) = file.region {
        region = game.region(asked.as_ref());
        request.patches.push(game.patch(region));
    }
    // The settings must name the region the game runs in, or it throws them away.
    if asked.is_some_and(|asked| file.region.is_none() || asked != region::name(region)) {
        ignored.push(REGION.to_owned());
    }
    let known = serial.and_then(|serial| settle(serial, region, &wishes));
    let own = known.as_ref().and_then(|(all, _)| own_region(all, region));
    let chosen = known.map(|(_, chosen)| chosen).unwrap_or_default();
    ignored.extend(wishes.keys().filter(|name| !chosen.contains_key(*name)).cloned());
    let mut choices: Vec<Choice> = chosen.iter().map(|(name, value)| Choice::new(Half::Game, name, value)).collect();
    let mut settings: Vec<_> = chosen.keys().map(|name| (name.clone(), Wish::Setting(name.clone()))).collect();
    let mut names = Vec::new();
    let mut add = |request: &mut Request, found: Vec<Patch>, wish: Wish| {
        names.extend(found.iter().map(|patch| (patch.name.clone(), wish.clone())));
        request.patches.extend(found);
    };

    if wanted.unlock {
        let found = patches(file, Kind::Unlock);
        let setting = UNLOCK_SETTINGS.iter().find(|(game, ..)| serial == Some(**game));
        if found.is_empty() && setting.is_none() {
            return Err(NoUnlock);
        }
        add(&mut request, found, Wish::Unlock);
        // Last, so that it wins over the owner's own choice of the same setting.
        if let Some((_, name, value)) = setting {
            choices.push(Choice::new(Half::Game, *name, *value));
            settings.push(((*name).to_owned(), Wish::Unlock));
        }
    }
    if wanted.free_play {
        let found = patches(file, Kind::FreePlay);
        if serial.is_some_and(has_definition) {
            let choice = Choice::free_play();
            settings.push((choice.setting.clone(), Wish::FreePlay));
            choices.push(choice);
        } else {
            request.force_free_play = found.is_empty();
        }
        add(&mut request, found, Wish::FreePlay);
    }
    if wanted.mute {
        let found = patches(file, Kind::Mute);
        request.force_silent_attract = found.is_empty();
        add(&mut request, found, Wish::Mute);
    }
    if !choices.is_empty() {
        // The owner's own choice comes later and wins.
        choices.splice(0..0, own);
        request.eeprom = Some(EepromPlan::Choices { region, choices });
    }
    Ok(Plan { request, ignored, patches: names, settings })
}

/// One of a game's own settings that its owner may change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnSetting {
    pub name: String,
    pub choices: Vec<String>,
    pub default: String,
    pub current: String,
}

/// The settings to offer for a game with this serial and size, after the choices made so far: one choice can open or
/// close another. The unlock is not among them. [`REGION`] is, first of all, for the games that can run as any.
/// `region` is the cabinet's.
pub fn own_settings(serial: [u8; 4], size: u64, region: Region, chosen: &BTreeMap<String, String>) -> Vec<OwnSetting> {
    let mut chosen = chosen.clone();
    let asked = chosen.remove(REGION);
    let game = region::known(serial, size);
    let region = game.map_or(region, |game| game.region(asked.as_ref()));
    let first = game.map(|game| OwnSetting {
        name: REGION.to_owned(),
        choices: region::NAMES.map(|(_, name)| name.to_owned()).into(),
        default: region::name(game.usual()).to_owned(),
        current: region::name(region).to_owned(),
    });
    let known = settle(serial, region, &chosen).map(|(all, _)| offered(serial, &all));
    first.into_iter().chain(known.unwrap_or_default()).collect()
}

fn offered(serial: [u8; 4], all: &[Setting]) -> Vec<OwnSetting> {
    let is_ours =
        |name: &str| name == REGION || UNLOCK_SETTINGS.iter().any(|(game, own, _)| **game == serial && *own == name);
    let open = all.iter().filter(|setting| !is_ours(&setting.name) && matches!(setting.is_read_only(all), Ok(false)));
    open.filter_map(|setting| {
        let label = |value: Option<Int>| setting.values.get(value?.value).map(str::to_owned);
        let default = label(setting.default_value(all).ok()?)?;
        Some(OwnSetting {
            name: setting.name.clone(),
            choices: setting.values.iter().map(|(_, label)| label.to_owned()).collect(),
            current: label(setting.current).unwrap_or_else(|| default.clone()),
            default,
        })
    })
    .collect()
}

/// A game's own settings with these choices made, and the choices that could be.
fn settle(
    serial: [u8; 4],
    region: Region,
    chosen: &BTreeMap<String, String>,
) -> Option<(Vec<Setting>, BTreeMap<String, String>)> {
    if !has_definition(serial) {
        return None;
    }
    let defaults = SettingsManager::built_in().from_serial(&serial).ok()?.game.settings;
    let region = own_region(&defaults, region);
    let mut kept = chosen.clone();
    loop {
        let mut all = defaults.clone();
        if let Some(choice) = &region {
            choose(&mut all, &choice.setting, &choice.value);
        }
        kept.retain(|name, value| choose(&mut all, name, value));
        // One at a time: without it, another may be open again.
        let is_closed = |name: &&String| {
            all.iter().any(|setting| setting.name == **name && !matches!(setting.is_read_only(&all), Ok(false)))
        };
        match kept.keys().find(is_closed).cloned() {
            Some(name) => kept.remove(&name),
            None => return Some((all, kept)),
        };
    }
}

/// Says whether there is such a setting with such a value.
fn choose(all: &mut [Setting], name: &str, label: &str) -> bool {
    let Some(setting) = all.iter_mut().find(|setting| setting.name == name) else { return false };
    let value = setting.values.iter().find(|(_, own)| *own == label).map(|(value, _)| Int::from(value));
    if value.is_some() {
        setting.current = value;
    }
    value.is_some()
}

/// Some games keep the cabinet's region among their own settings. When a game makes them itself it writes the region
/// it runs in, and so must whoever writes them for it.
fn own_region(settings: &[Setting], region: Region) -> Option<Choice> {
    let label = region::name(region);
    let own = settings.iter().find(|setting| setting.name == REGION)?;
    own.values.iter().any(|(_, value)| value == label).then(|| Choice::new(Half::Game, REGION, label))
}

impl Plan {
    /// Which wish could not be met, going by the error from [`crate::prepare`]. `None` when it is about the file.
    pub fn unmet(&self, error: &PrepareError) -> Option<Wish> {
        // When no setting can be attached, a lost unlock matters most.
        let any_setting = || {
            let unlock = self.settings.iter().find(|(_, wish)| *wish == Wish::Unlock);
            unlock.or(self.settings.first()).map(|(_, wish)| wish.clone())
        };
        let find = |list: &[(String, Wish)], wanted: &String| {
            list.iter().find(|(name, _)| name == wanted).map(|(_, wish)| wish.clone())
        };
        match error {
            PrepareError::File(_) => None,
            PrepareError::FreePlay(_) => Some(Wish::FreePlay),
            PrepareError::Silence(_) => Some(Wish::Mute),
            // A patch that is not in the plan was put there so that settings can be attached.
            PrepareError::Patch { name, .. } => find(&self.patches, name).or_else(any_setting),
            PrepareError::UnknownSetting(name)
            | PrepareError::FixedSetting(name)
            | PrepareError::UnknownValue { setting: name, .. } => find(&self.settings, name),
            PrepareError::Settings(_) | PrepareError::Sram(_) => any_setting(),
        }
    }
}

/// Tries each wish on a file, and says which it can be given. Reads only what the changes need.
pub fn takes(file: &mut (impl Read + Seek)) -> io::Result<Takes> {
    let label = identify(file)?;
    let mut can = |wanted: Extras| {
        let Ok(plan) = plan(&label, &wanted) else { return Ok(false) };
        match prepare(&mut *file, &plan.request) {
            Ok(_) => Ok(true),
            Err(PrepareError::File(Error::Io(error))) => Err(error),
            Err(_) => Ok(false),
        }
    };
    let serial = label.naomi.as_ref().map(|label| label.serial);
    // Where the settings are known, free play is one of them.
    let free_play = can(Extras { free_play: true, ..Extras::default() })?;
    Ok(Takes {
        settings: free_play && serial.is_some_and(has_definition),
        unlock: can(Extras { unlock: true, ..Extras::default() })?,
        free_play,
        mute: can(Extras { mute: true, ..Extras::default() })?,
    })
}

fn patches(file: &Identity, kind: Kind) -> Vec<Patch> {
    let old = file.atomiswave.as_ref().and_then(|label| label.title.as_ref());
    let title = old.or_else(|| file.naomi.as_ref()?.titles.first());
    let known = PATCHES.iter().filter(|known| known.kind == kind && title.is_some_and(|title| title == known.title));
    known.map(|known| Patch::new(known.name, known.text)).filter(|patch| patch.file_size() == Some(file.size)).collect()
}
