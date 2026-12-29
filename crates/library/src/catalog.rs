//! The catalog, read once into memory. Never written.

use crate::{
    matching::{Evidence, Matcher},
    model::{Color, Colors, Credit, Crop, Gave, Highlight, Need, Needs, Region, Screen},
};
use booty_proto::System;
use rusqlite::{
    Connection, OpenFlags, Row,
    types::{Type, ValueRef},
};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Component, Path, PathBuf},
    time::Duration,
};

const VERSION: i64 = 3;

/// The number of a list of games, higher for one that was made later. `None`: this Booty cannot use it.
pub fn list_number(path: &Path) -> Option<i64> {
    Catalog::open(path).ok()?;
    let db =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()?;
    db.query_row("PRAGMA application_id", [], |r| r.get(0)).ok()
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("the catalog could not be read: {0}")]
    Read(#[from] rusqlite::Error),
    #[error("the catalog is version {0}, this program needs version {VERSION}")]
    Version(i64),
}

#[derive(Debug)]
pub(crate) struct Catalog {
    pub systems: Vec<SystemEntry>,
    pub games: HashMap<i64, Entry>,
    pub matcher: Matcher,
    /// Best first.
    pub splash: Vec<SplashEntry>,
    pub credits: Vec<Credit>,
}

#[derive(Debug)]
pub(crate) struct SystemEntry {
    pub system: System,
    pub slug: String,
    pub name: String,
    pub description: Option<String>,
    pub colors: Colors,
    pub foot: Crop,
    pub square: Crop,
}

#[derive(Debug)]
pub(crate) struct Entry {
    pub title: String,
    pub sort_title: String,
    pub main_title: String,
    pub rest_of_title: String,
    pub system: System,
    pub genre: Option<String>,
    pub year: Option<u16>,
    pub release_date: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub players: Option<u8>,
    pub play_style: Option<String>,
    pub highlight: Option<Highlight>,
    pub modes: Option<String>,
    pub description: Option<String>,
    pub screen: Option<Screen>,
    pub colors: Colors,
    pub version: Option<String>,
    pub version_of: Option<i64>,
    pub special: bool,
    pub needs: Needs,
    /// Main one first, within each kind.
    pub media: Vec<Media>,
    pub crops: Vec<CropEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaKind {
    Cover,
    Screenshot,
    Artwork,
    Title,
    Logo,
    Marquee,
    Flyer,
    Gameplay,
}

#[derive(Debug)]
pub(crate) struct Media {
    pub kind: MediaKind,
    /// Inside the media folder.
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub seconds: Option<f32>,
    /// Of a gameplay clip that was measured.
    pub part: Option<ClipPart>,
}

#[derive(Debug)]
pub(crate) struct ClipPart {
    pub start: Duration,
    pub end: Duration,
    pub poster: (PathBuf, u32, u32),
}

#[derive(Debug)]
pub(crate) struct SplashEntry {
    pub game: i64,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub crop: Crop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CropUse {
    Foot,
    Square,
    Cover,
}

#[derive(Debug)]
pub(crate) struct CropEntry {
    pub used_for: CropUse,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub crop: Crop,
}

impl Catalog {
    pub fn open(path: &Path) -> Result<Self, CatalogError> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        let version = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != VERSION {
            return Err(CatalogError::Version(version));
        }
        let mut games = games(&db)?;
        needs(&db, &mut games)?;
        page_words(&db, &mut games)?;
        media(&db, &mut games)?;
        crops(&db, &mut games)?;
        let matcher = matcher(&db, &games)?;
        Ok(Self { systems: systems(&db)?, games, matcher, splash: splash(&db)?, credits: credits(&db)? })
    }

    pub fn system(&self, system: System) -> Option<&SystemEntry> {
        self.systems.iter().find(|s| s.system == system)
    }
}

fn systems(db: &Connection) -> rusqlite::Result<Vec<SystemEntry>> {
    let mut query = db.prepare(
        "SELECT s.slug, s.name, s.description, s.field, s.text, s.accent, s.accent_text,
                f.x0, f.y0, f.x1, f.y1, q.x0, q.y0, q.x1, q.y1
         FROM systems s JOIN system_crops f ON f.system_id=s.id AND f.used_for='foot'
                        JOIN system_crops q ON q.system_id=s.id AND q.used_for='square' ORDER BY s.position",
    )?;
    let rows = query.query_map([], |r| {
        Ok(SystemEntry {
            system: word(r, 0, system)?,
            slug: r.get(0)?,
            name: r.get(1)?,
            description: r.get(2)?,
            colors: colors(r, 3)?,
            foot: crop(r, 7)?,
            square: crop(r, 11)?,
        })
    })?;
    rows.collect()
}

fn games(db: &Connection) -> rusqlite::Result<HashMap<i64, Entry>> {
    let mut query = db.prepare(
        "SELECT g.id, g.title, g.sort_title, g.main_title, g.rest_of_title, s.slug, g.genre, g.year, g.release_date, g.developer, g.publisher,
                g.players_max, g.modes, g.description, g.screen, g.field, g.text, g.accent, g.accent_text,
                g.version, g.variant_of, g.special, g.controls, g.needs_note, g.memory_mb, g.refused_by
         FROM games g JOIN systems s ON s.id=g.system_id",
    )?;
    let rows = query.query_map([], |r| {
        let entry = Entry {
            title: r.get(1)?,
            sort_title: r.get(2)?,
            main_title: r.get(3)?,
            rest_of_title: r.get(4)?,
            system: word(r, 5, system)?,
            genre: r.get(6)?,
            year: r.get(7)?,
            release_date: r.get(8)?,
            developer: r.get(9)?,
            publisher: r.get(10)?,
            players: r.get(11)?,
            play_style: None,
            highlight: None,
            modes: r.get(12)?,
            description: r.get(13)?,
            screen: r.get::<_, Option<String>>(14)?.and_then(|s| match s.as_str() {
                "horizontal" => Some(Screen::Horizontal),
                "vertical" => Some(Screen::Vertical),
                _ => None,
            }),
            colors: colors(r, 15)?,
            version: r.get(19)?,
            version_of: r.get(20)?,
            special: r.get(21)?,
            needs: Needs {
                controls: r.get(22)?,
                note: r.get(23)?,
                memory_mb: r.get(24)?,
                refused_by: r.get::<_, Option<String>>(25)?.and_then(|region| match region.as_str() {
                    "japan" => Some(Region::Japan),
                    "usa" => Some(Region::Usa),
                    _ => None,
                }),
                ..Needs::default()
            },
            media: Vec::new(),
            crops: Vec::new(),
        };
        Ok((r.get(0)?, entry))
    })?;
    rows.collect()
}

fn page_words(db: &Connection, games: &mut HashMap<i64, Entry>) -> rusqlite::Result<()> {
    let mut query = db.prepare("SELECT game_id, play_style, line FROM page_words")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        if let Some(game) = games.get_mut(&r.get(0)?) {
            game.play_style = r.get(1)?;
            game.highlight = r.get::<_, Option<String>>(2)?.map(Highlight::Line);
        }
    }
    let mut rosters: BTreeMap<i64, BTreeMap<i64, Vec<String>>> = BTreeMap::new();
    let mut query = db.prepare("SELECT game_id, row, word FROM roster_words ORDER BY game_id, row, position")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        rosters.entry(r.get(0)?).or_default().entry(r.get(1)?).or_default().push(r.get(2)?);
    }
    for (id, roster) in rosters {
        if let Some(game) = games.get_mut(&id) {
            game.highlight = Some(Highlight::Roster(roster.into_values().collect()));
        }
    }
    Ok(())
}

fn credits(db: &Connection) -> rusqlite::Result<Vec<Credit>> {
    let mut gives = db.prepare("SELECT gave FROM credit_gives WHERE credit=?")?;
    let mut query = db.prepare("SELECT position, name, url FROM credits ORDER BY position")?;
    let mut rows = query.query([])?;
    let mut credits = Vec::new();
    while let Some(r) = rows.next()? {
        let position: i64 = r.get(0)?;
        let mut gave =
            gives.query_map([position], |g| word(g, 0, Gave::parse))?.collect::<rusqlite::Result<Vec<_>>>()?;
        gave.sort_unstable();
        credits.push(Credit { name: r.get(1)?, url: r.get(2)?, gave });
    }
    Ok(credits)
}

fn needs(db: &Connection, games: &mut HashMap<i64, Entry>) -> rusqlite::Result<()> {
    let mut query = db.prepare("SELECT game_id, need FROM game_needs ORDER BY game_id, rowid")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let need = word(r, 1, Need::parse)?;
        if let Some(game) = games.get_mut(&r.get(0)?) {
            game.needs.fit.push(need);
        }
    }
    let mut query = db.prepare(
        "SELECT r.game_id, s.slug FROM game_runs_on r JOIN systems s ON s.id=r.system_id ORDER BY r.game_id, s.position",
    )?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let system = word(r, 1, system)?;
        if let Some(game) = games.get_mut(&r.get(0)?) {
            game.needs.runs_on.push(system);
        }
    }
    Ok(())
}

fn media(db: &Connection, games: &mut HashMap<i64, Entry>) -> rusqlite::Result<()> {
    let mut query = db.prepare(
        "SELECT m.game_id, m.kind, m.path, m.width, m.height, m.seconds, c.start_ms, c.end_ms, c.poster_path, c.poster_width, c.poster_height
         FROM media m LEFT JOIN clips c ON c.media_id=m.id
         WHERE m.path IS NOT NULL ORDER BY m.game_id, m.is_primary DESC, m.position",
    )?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let media = Media {
            kind: word(r, 1, media_kind)?,
            path: inside_media(&r.get::<_, String>(2)?).map_err(|_| bad(2, "path"))?,
            width: r.get(3)?,
            height: r.get(4)?,
            seconds: r.get(5)?,
            part: if r.get_ref(6)? == ValueRef::Null { None } else { Some(clip_part(r)?) },
        };
        if let Some(game) = games.get_mut(&r.get(0)?) {
            game.media.push(media);
        }
    }
    Ok(())
}

/// Columns 6 to 10 of the media query.
fn clip_part(r: &Row) -> rusqlite::Result<ClipPart> {
    let time = |column| -> rusqlite::Result<_> { Ok(Duration::from_millis(u64::from(r.get::<_, u32>(column)?))) };
    let poster = inside_media(&r.get::<_, String>(8)?).map_err(|_| bad(8, "path"))?;
    Ok(ClipPart { start: time(6)?, end: time(7)?, poster: (poster, r.get(9)?, r.get(10)?) })
}

fn splash(db: &Connection) -> rusqlite::Result<Vec<SplashEntry>> {
    let mut query = db.prepare(
        "SELECT s.game_id, m.path, m.width, m.height, s.x0, s.y0, s.x1, s.y1 FROM splash s JOIN media m ON m.id=s.media_id
         ORDER BY s.rank",
    )?;
    let rows = query.query_map([], |r| {
        Ok(SplashEntry {
            game: r.get(0)?,
            path: inside_media(&r.get::<_, String>(1)?).map_err(|_| bad(1, "path"))?,
            width: r.get(2)?,
            height: r.get(3)?,
            crop: crop(r, 4)?,
        })
    })?;
    rows.collect()
}

fn crops(db: &Connection, games: &mut HashMap<i64, Entry>) -> rusqlite::Result<()> {
    let mut query = db.prepare(
        "SELECT c.game_id, c.used_for, m.path, m.width, m.height, c.x0, c.y0, c.x1, c.y1 FROM crops c JOIN media m ON m.id=c.media_id",
    )?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let entry = CropEntry {
            used_for: word(r, 1, crop_use)?,
            path: inside_media(&r.get::<_, String>(2)?).map_err(|_| bad(2, "path"))?,
            width: r.get(3)?,
            height: r.get(4)?,
            crop: crop(r, 5)?,
        };
        if let Some(game) = games.get_mut(&r.get(0)?) {
            game.crops.push(entry);
        }
    }
    Ok(())
}

fn matcher(db: &Connection, games: &HashMap<i64, Entry>) -> rusqlite::Result<Matcher> {
    let memory = games.iter().filter_map(|(id, game)| Some((*id, game.needs.memory_mb?)));
    let mut matcher = Matcher { memory: memory.collect(), ..Matcher::default() };
    let mut query = db.prepare("SELECT inside, game_id, certainty FROM inside_titles ORDER BY inside, rank")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        matcher.inside.entry(r.get(0)?).or_default().push((r.get(1)?, word(r, 2, evidence)?));
    }
    let mut query = db.prepare("SELECT serial, game_id, certainty FROM serials ORDER BY serial, game_id")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        matcher.serials.entry(r.get(0)?).or_default().push((r.get(1)?, word(r, 2, evidence)?));
    }
    let mut query = db.prepare("SELECT inside, game_id FROM inside_corrections")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        matcher.corrections.insert(r.get(0)?, r.get(1)?);
    }
    let mut query = db.prepare("SELECT sha1, size, game_id FROM fingerprints")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        let game = r.get(2)?;
        matcher.fingerprints.insert(r.get(0)?, game);
        match r.get::<_, Option<i64>>(1)? {
            Some(size) => {
                let size = u64::try_from(size).map_err(|_| bad(1, "size"))?;
                matcher.sizes.entry(size).or_default().push(game);
            }
            None => {
                matcher.unsized_games.insert(game);
            }
        }
    }
    let mut query = db.prepare("SELECT filename, game_id FROM known_files")?;
    let mut rows = query.query([])?;
    while let Some(r) = rows.next()? {
        matcher.filenames.insert(r.get::<_, String>(0)?.to_lowercase(), r.get(1)?);
    }
    Ok(matcher)
}

/// `media/igdb/x.jpg` in the catalog is `igdb/x.jpg` in the media folder. Anything that could lead outside it is refused.
pub(crate) fn inside_media(path: &str) -> Result<PathBuf, ()> {
    let path = Path::new(path.strip_prefix("media/").ok_or(())?);
    let plain = path.components().all(|c| matches!(c, Component::Normal(_)));
    if plain { Ok(path.to_path_buf()) } else { Err(()) }
}

pub(crate) fn bad(column: usize, what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, Type::Text, format!("not a usable {what}").into())
}

fn word<T>(r: &Row, column: usize, read: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    read(&r.get::<_, String>(column)?).ok_or_else(|| bad(column, "word"))
}

fn system(slug: &str) -> Option<System> {
    Some(match slug {
        "naomi" => System::Naomi,
        "naomi2" => System::Naomi2,
        "triforce" => System::Triforce,
        "chihiro" => System::Chihiro,
        "atomiswave" => System::Atomiswave,
        _ => return None,
    })
}

fn evidence(certainty: &str) -> Option<Evidence> {
    Some(match certainty {
        "confirmed" | "two sources" => Evidence::Sure,
        "one source" | "inferred" | "name" => Evidence::Likely,
        _ => return None,
    })
}

fn media_kind(kind: &str) -> Option<MediaKind> {
    Some(match kind {
        "cover" => MediaKind::Cover,
        "screenshot" => MediaKind::Screenshot,
        "artwork" => MediaKind::Artwork,
        "title" => MediaKind::Title,
        "logo" => MediaKind::Logo,
        "marquee" => MediaKind::Marquee,
        "flyer" => MediaKind::Flyer,
        "gameplay" => MediaKind::Gameplay,
        _ => return None,
    })
}

fn crop_use(used_for: &str) -> Option<CropUse> {
    Some(match used_for {
        "foot" => CropUse::Foot,
        "square" => CropUse::Square,
        "cover" => CropUse::Cover,
        _ => return None,
    })
}

fn colors(r: &Row, first: usize) -> rusqlite::Result<Colors> {
    let color = |n: usize| word(r, first + n, Color::parse);
    Ok(Colors { field: color(0)?, text: color(1)?, accent: color(2)?, accent_text: color(3)? })
}

fn crop(r: &Row, first: usize) -> rusqlite::Result<Crop> {
    Ok(Crop { left: r.get(first)?, top: r.get(first + 1)?, right: r.get(first + 2)?, bottom: r.get(first + 3)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_paths_stay_in_the_media_folder() {
        assert_eq!(inside_media("media/igdb/a.jpg"), Ok(PathBuf::from("igdb/a.jpg")));
        for bad in ["igdb/a.jpg", "media/../a", "media//etc/passwd", "/media/a"] {
            assert_eq!(inside_media(bad), Err(()), "{bad}");
        }
    }
}
