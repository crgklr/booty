//! Stand-ins for the library and the cabinet service while the door is built, and a way to jump to any screen.
//!
//! Only in builds with the `dev` feature, which refuses to compile without debug assertions, so no release has it.
//!
//! | Variable | Means |
//! |---|---|
//! | `BOOTY_DEV_LIBRARY` | `mine` (Craig's 15 games), `big` (the whole catalog), `none`, or a number: that many of the 15 |
//! | `BOOTY_DEV_CABINET` | `loaded:146`, `sending:114`, `checking:114`, `empty`; not set, the real service is used |
//! | `BOOTY_DEV_SCREEN` | `splash@1200`, `arriving@0.5`, `home:triforce`, `shelf:all:146`, `shelf:naomi:179` |

#[cfg(not(debug_assertions))]
compile_error!("the `dev` feature must never be in a release build");

use crate::catalog::{Catalog, Colors, Game, Library, Part, Picture, Set, SystemEntry};
use anyhow::{Context, anyhow};
use booty_proto::{Now, PowerOn, State, System};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Deserialize;
use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub const SYSTEMS: [(&str, System); 5] = [
    ("naomi", System::Naomi),
    ("naomi2", System::Naomi2),
    ("triforce", System::Triforce),
    ("chihiro", System::Chihiro),
    ("atomiswave", System::Atomiswave),
];

fn system(slug: &str) -> anyhow::Result<System> {
    SYSTEMS.iter().find(|s| s.0 == slug).map(|s| s.1).with_context(|| format!("no system is called {slug}"))
}

/// Reads the catalog the way the screens need it. The pictures the design's shelf shows, and the ones flipping in
/// its splash, are not in the catalog; their names and crops are in `dev/look.json`.
pub struct DevLibrary;

#[derive(Deserialize)]
struct Look {
    stills: HashMap<i64, PathBuf>,
    splash: Vec<(PathBuf, f32, f32, f32, f32)>,
}

impl Library for DevLibrary {
    fn load(&mut self) -> anyhow::Result<Catalog> {
        let media = PathBuf::from(env::var_os("BOOTY_MEDIA").context("BOOTY_MEDIA is not set")?);
        let which = env::var("BOOTY_DEV_LIBRARY").unwrap_or_else(|_| "mine".into());
        let look: Look = serde_json::from_str(include_str!("../dev/look.json"))?;
        let mut games = games(which == "big", &media)?;
        for game in &mut games {
            if let Some(still) = game.id.and_then(|id| look.stills.get(&id)) {
                game.still = Some(Picture { path: media.join(still), part: Part::WHOLE });
            }
        }
        match which.as_str() {
            "mine" | "big" => {}
            "none" => games.clear(),
            n => games.truncate(n.parse().context("BOOTY_DEV_LIBRARY is not one of its values")?),
        }
        let entry = |system| {
            let years = || games.iter().filter(move |g: &&Game| g.system == system).filter_map(|g| g.year);
            let found = games.iter().any(|g| g.system == system);
            found.then(|| SystemEntry { system, years: years().min().zip(years().max()) })
        };
        let systems = SYSTEMS.iter().filter_map(|s| entry(s.1)).collect();
        let splash = look
            .splash
            .into_iter()
            .map(|(path, left, top, width, height)| Picture {
                path: media.join(path),
                part: Part { left, top, width, height },
            })
            .collect();
        Ok(Catalog { systems, games, splash })
    }
}

/// The whole catalog, or only Craig's own files.
fn games(big: bool, media: &Path) -> anyhow::Result<Vec<Game>> {
    let path = env::var_os("BOOTY_CATALOG").context("BOOTY_CATALOG is not set")?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let mut query = db.prepare(
        "SELECT g.id, s.slug, g.main_title, g.rest_of_title, g.developer, g.year,
                COALESCE(g.field, s.field), COALESCE(g.text, s.text), COALESCE(g.accent, s.accent),
                COALESCE(g.accent_text, s.accent_text),
                (SELECT path FROM media m WHERE m.game_id = g.id AND m.kind = 'screenshot' AND m.is_primary = 1),
                (SELECT path FROM media m WHERE m.game_id = g.id AND m.kind = 'gameplay' AND m.is_primary = 1)
         FROM games g JOIN systems s ON s.id = g.system_id
         WHERE ?1 OR g.id IN (SELECT game_id FROM fingerprints) ORDER BY g.sort_title",
    )?;
    let mut crop = db.prepare(
        "SELECT m.path, c.x0, c.y0, c.x1 - c.x0, c.y1 - c.y0 FROM crops c JOIN media m ON m.id = c.media_id
         WHERE c.game_id = ?1 AND c.used_for = ?2",
    )?;
    // The catalog's paths start at the project's folder; the door's start at the art folder inside it.
    let in_media = |path: String| media.join(path.strip_prefix("media/").unwrap_or(&path));
    let mut rows = query.query([big])?;
    let mut games = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let color = |n: usize| -> anyhow::Result<u32> {
            Ok(u32::from_str_radix(row.get_ref(n)?.as_str()?.trim_start_matches('#'), 16)?)
        };
        let mut picture = |used_for: &str| {
            let found = crop.query_row((id, used_for), |r| {
                let part = Part { left: r.get(1)?, top: r.get(2)?, width: r.get(3)?, height: r.get(4)? };
                Ok(Picture { path: in_media(r.get(0)?), part })
            });
            found.optional()
        };
        games.push(Game {
            id: Some(id),
            system: system(&row.get::<_, String>(1)?)?,
            main: row.get(2)?,
            rest: row.get(3)?,
            // The design leaves off the studio's internal division.
            maker: row.get::<_, Option<String>>(4)?.unwrap_or_default().replace(" Production Studio 1", ""),
            year: row.get(5)?,
            favorite: FAVORITES.contains(&id),
            colors: Colors { field: color(6)?, text: color(7)?, accent: color(8)?, accent_text: color(9)? },
            foot: picture("foot")?,
            square: picture("square")?,
            still: row.get::<_, Option<String>>(10)?.map(|p| Picture { path: in_media(p), part: Part::WHOLE }),
            clip: row.get::<_, Option<String>>(11)?.map(in_media),
        });
    }
    Ok(games)
}

/// Craig's: Capcom vs. SNK 2 and Azumanga Daioh Puzzle Bobble.
const FAVORITES: [i64; 2] = [135, 166];

/// Plays the cabinet service's part. Returns false when no pretend cabinet was asked for.
pub fn cabinet(heard: impl Fn(Option<State>) + Send + 'static) -> anyhow::Result<bool> {
    let Ok(script) = env::var("BOOTY_DEV_CABINET") else { return Ok(false) };
    let (what, id) = script.split_once(':').unwrap_or((&script, "0"));
    let id = id.parse()?;
    let game = booty_proto::Game {
        id: Some(id),
        title: String::new(),
        system: System::Naomi,
        file: PathBuf::new(),
        options: Default::default(),
    };
    let tell = move |now| heard(Some(State { cabinet: None, power_on: PowerOn::Nothing, now }));
    match what {
        "loaded" => tell(Now::Loaded { game, may_be_in_use: true }),
        "checking" => tell(Now::Checking { game }),
        "empty" => tell(Now::Empty),
        "sending" => {
            thread::spawn(move || {
                let (total, bytes_per_second) = (143 << 20, 3 << 20);
                for sent in (0..=total).step_by(bytes_per_second as usize / 4) {
                    tell(Now::Sending { game: game.clone(), sent, total, bytes_per_second });
                    thread::sleep(Duration::from_millis(250));
                }
                tell(Now::Loaded { game, may_be_in_use: true });
            });
        }
        _ => return Err(anyhow!("BOOTY_DEV_CABINET is not one of its values")),
    }
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Jump {
    /// The splash, stopped at a moment.
    Splash(Duration),
    /// Home on its way in, stopped with this much still to go.
    Arriving(f32),
    Home(System),
    Shelf(Set, i64),
}

pub fn jump() -> anyhow::Result<Option<Jump>> {
    env::var("BOOTY_DEV_SCREEN").ok().map(|text| read_jump(&text)).transpose()
}

fn read_jump(text: &str) -> anyhow::Result<Jump> {
    if let Some((screen, moment)) = text.split_once('@') {
        return match screen {
            "splash" => Ok(Jump::Splash(Duration::from_millis(moment.parse()?))),
            "arriving" => Ok(Jump::Arriving(moment.parse()?)),
            _ => Err(anyhow!("no moments in {screen}")),
        };
    }
    let parts: Vec<&str> = text.split(':').collect();
    match parts[..] {
        ["home"] => Ok(Jump::Home(System::Naomi)),
        ["home", slug] => Ok(Jump::Home(system(slug)?)),
        ["shelf", "all", id] => Ok(Jump::Shelf(Set::All, id.parse()?)),
        ["shelf", slug, id] => Ok(Jump::Shelf(Set::System(system(slug)?), id.parse()?)),
        _ => Err(anyhow!("BOOTY_DEV_SCREEN is not one of its values")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jumps_are_read_or_refused() {
        assert_eq!(read_jump("splash@1200").unwrap(), Jump::Splash(Duration::from_millis(1200)));
        assert_eq!(read_jump("home:triforce").unwrap(), Jump::Home(System::Triforce));
        assert_eq!(read_jump("shelf:naomi:179").unwrap(), Jump::Shelf(Set::System(System::Naomi), 179));
        assert!(read_jump("shelf:nowhere:1").is_err() && read_jump("home@3").is_err());
    }

    #[test]
    fn the_design_s_picks_can_be_read() {
        let look: Look = serde_json::from_str(include_str!("../dev/look.json")).unwrap();
        assert_eq!(look.splash.len(), 16);
        assert!(look.stills.contains_key(&146));
    }
}
