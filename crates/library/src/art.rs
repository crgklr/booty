//! Which pictures and clips the screens can show, and where they came from. For putting them on an SD card: the door needs none of it.

use crate::{
    catalog::{self, CatalogError, ClipPart, Media, MediaKind},
    library::Library,
};
use rusqlite::{Connection, OpenFlags, Row};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};

/// One file a game's screens show, whether or not it is there.
#[derive(Debug, Clone, PartialEq)]
pub struct Art {
    /// Inside the media folder. Two games may share a file.
    pub path: PathBuf,
    pub from: ArtFrom,
    pub bytes: u64,
    /// Small letters.
    pub sha1: String,
    pub width: u32,
    pub height: u32,
    /// Only for gameplay video.
    pub clip: Option<ArtClip>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtFrom {
    Igdb {
        image: String,
        cover: bool,
    },
    ScreenScraper {
        platform: String,
        game: String,
        media: String,
    },
    /// Made for Booty, for a game that no site has. Kept where Booty's own pictures are.
    Booty {
        file: String,
    },
}

/// The part of a clip that is played, and the still that goes with it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ArtClip {
    pub start: Duration,
    pub end: Duration,
    /// The picture at `start`. It is made from the clip, not downloaded.
    pub poster: Option<PathBuf>,
}

struct Source {
    from: ArtFrom,
    bytes: u64,
    sha1: String,
}

impl Library {
    /// By catalog number: everything the door shows when it is there and that can be downloaded. The most visible first.
    pub fn art(&self) -> Result<HashMap<i64, Vec<Art>>, CatalogError> {
        let sources = sources(&self.places.catalog)?;
        let mut all: HashMap<i64, Vec<Art>> = HashMap::new();
        for (id, game) in &self.catalog.games {
            let of = |kind| game.media.iter().filter(move |m| m.kind == kind).map(whole);
            let splash = self.catalog.splash.iter().filter(|s| s.game == *id);
            let shown = (game.crops.iter().map(|c| (&c.path, c.width, c.height, None)))
                .chain(of(MediaKind::Screenshot).take(1))
                .chain(of(MediaKind::Logo).take(1))
                .chain(splash.map(|s| (&s.path, s.width, s.height, None)))
                .chain(of(MediaKind::Title).take(1))
                .chain(of(MediaKind::Marquee).take(1))
                .chain(of(MediaKind::Flyer).take(1))
                .chain(of(MediaKind::Screenshot).skip(1))
                .chain(of(MediaKind::Artwork))
                .chain(of(MediaKind::Gameplay).take(1));
            let mut seen = HashSet::new();
            let list = shown.filter(|(path, ..)| seen.insert(*path)).filter_map(|(path, width, height, clip)| {
                let Source { from, bytes, sha1 } = sources.get(path)?;
                let (from, bytes, sha1) = (from.clone(), *bytes, sha1.clone());
                Some(Art { path: path.clone(), from, bytes, sha1, width, height, clip })
            });
            all.insert(*id, list.collect());
        }
        Ok(all)
    }
}

fn whole(media: &Media) -> (&PathBuf, u32, u32, Option<ArtClip>) {
    let clip = (media.kind == MediaKind::Gameplay).then(|| match &media.part {
        Some(ClipPart { start, end, poster }) => ArtClip { start: *start, end: *end, poster: Some(poster.0.clone()) },
        None => ArtClip::default(),
    });
    (&media.path, media.width, media.height, clip)
}

fn sources(catalog: &std::path::Path) -> rusqlite::Result<HashMap<PathBuf, Source>> {
    let db = Connection::open_with_flags(catalog, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let mut query = db.prepare(
        "SELECT m.path, m.source, m.source_id, m.kind, m.bytes, lower(m.sha1), s.platform
         FROM media m LEFT JOIN game_sources s ON s.game_id=m.game_id AND s.source=m.source
         WHERE m.path IS NOT NULL",
    )?;
    let rows = query.query_map([], |r| {
        let path = catalog::inside_media(&r.get::<_, String>(0)?).map_err(|_| catalog::bad(0, "path"))?;
        let bytes = r.get::<_, i64>(4)?.try_into().map_err(|_| catalog::bad(4, "size"))?;
        let sha1 = r.get(5)?;
        Ok((path, Source { from: from(r)?, bytes, sha1 }))
    })?;
    rows.collect()
}

fn from(r: &Row) -> rusqlite::Result<ArtFrom> {
    let (source, id): (String, String) = (r.get(1)?, r.get(2)?);
    if source == "home made" {
        catalog::inside_media(&format!("media/{id}")).map_err(|_| catalog::bad(2, "file"))?;
        return Ok(ArtFrom::Booty { file: id });
    }
    if source.starts_with("igdb") {
        return Ok(ArtFrom::Igdb { image: id, cover: r.get::<_, String>(3)? == "cover" });
    }
    let (game, media) = id.split_once('/').filter(|_| source == "screenscraper").ok_or(catalog::bad(1, "source"))?;
    Ok(ArtFrom::ScreenScraper { platform: r.get(6)?, game: game.into(), media: media.into() })
}
