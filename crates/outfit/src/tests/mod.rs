//! The real SD card against made-up games, pictures and clips and a pretend server. No real art or games are in here.

mod adding;
mod art;
mod made_up;
mod removing;
mod server;

use crate::{
    Card, Outfit, Setup,
    fetch::Pictures,
    screenscraper::{Developer, ScreenScraper},
};
use rusqlite::Connection;
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const DEVELOPER: &str = "dev-secret-id";
const DEVELOPER_PASSWORD: &str = "dev-secret-word";

/// Games: 1 Alpha with art, 2 Beta with art of which one picture is Alpha's, 3 Gamma by filename only (Triforce).
struct Desk {
    dir: TempDir,
}

impl Desk {
    fn new() -> Self {
        let desk = Self { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(desk.at("sd/Games")).unwrap();
        fs::create_dir_all(desk.at("home")).unwrap();
        let db = Connection::open(desk.at("booty.db")).unwrap();
        db.execute_batch(include_str!("../../../library/catalog.sql")).unwrap();
        db.execute_batch(include_str!("catalog.sql")).unwrap();
        desk
    }

    /// Has the SD card reached through a link. Taking the link away is as near to pulling the SD card out as a test
    /// comes on every system: its files may be open, and Windows moves no folder with an open file in it.
    fn can_be_pulled_out(&self) {
        fs::rename(self.at("sd"), self.at("pocket")).unwrap();
        self.put_in();
    }

    fn put_in(&self) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(self.at("pocket"), self.at("sd")).unwrap();
        // Only an administrator may make a link on Windows. This does the same, and anyone may.
        #[cfg(windows)]
        {
            let mut link = std::process::Command::new("cmd");
            link.args(["/c", "mklink", "/J"]).args([self.at("sd"), self.at("pocket")]);
            assert!(link.output().unwrap().status.success());
        }
    }

    fn pull_out(&self) {
        #[cfg(unix)]
        fs::remove_file(self.at("sd")).unwrap();
        #[cfg(windows)]
        fs::remove_dir(self.at("sd")).unwrap();
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// One more game in the catalog and on the SD card.
    fn has_game(&self, id: i64) {
        let (db, name) = (Connection::open(self.at("booty.db")).unwrap(), format!("game{id}"));
        db.execute(
            "INSERT INTO games(id,title,sort_title,system_id,main_title,rest_of_title,field,text,accent,accent_text)
             VALUES(?1,?2,?2,1,?2,'','#010203','#FFFFFF','#FFFFFF','#000000')",
            rusqlite::params![id, name],
        )
        .unwrap();
        db.execute("INSERT INTO inside_titles VALUES(?,?,'file',0,'confirmed',NULL)", rusqlite::params![name, id])
            .unwrap();
        db.execute("INSERT INTO game_sources VALUES(?,'screenscraper','56',?,NULL)", rusqlite::params![id, id])
            .unwrap();
        let file = made_up::game(&name.to_uppercase(), 9000, 0);
        fs::write(self.at("sd/Games").join(format!("{name}.bin")), file).unwrap();
    }

    /// A catalog row for a file the server has.
    fn has_art(&self, game: i64, kind: &str, path: &str, source: (&str, &str), size: (u32, u32), data: &[u8]) -> i64 {
        let db = Connection::open(self.at("booty.db")).unwrap();
        db.execute(
            "INSERT INTO media(game_id,kind,path,source,source_id,width,height,seconds,bytes,sha1) VALUES(?,?,?,?,?,?,?,2,?,?)",
            rusqlite::params![game, kind, format!("media/{path}"), source.0, source.1, size.0, size.1, data.len() as i64, made_up::sha1(data)],
        )
        .unwrap();
        db.last_insert_rowid()
    }

    fn has_clip(&self, media: i64, times: (u32, u32), poster: &str) {
        let db = Connection::open(self.at("booty.db")).unwrap();
        let poster = format!("media/{poster}");
        db.execute(
            "INSERT INTO clips VALUES(?,?,?,'rule',?,64,48)",
            rusqlite::params![media, times.0, times.1, poster],
        )
        .unwrap();
    }

    fn drop(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.at("home").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        path
    }

    fn card(&self) -> Card {
        self.card_at(&self.at("sd"), "http://127.0.0.1:1/")
    }

    fn card_at(&self, folder: &Path, server: &str) -> Card {
        let developer = Developer { id: DEVELOPER.into(), password: DEVELOPER_PASSWORD.into() };
        let setup = Setup { catalog: self.at("booty.db"), cache: self.at("cache") };
        let site = ScreenScraper::at(&format!("{server}api2/"), Some(developer));
        let pictures = Pictures { igdb: format!("{server}igdb/"), booty: format!("{server}art/") };
        Card::open_with(folder, &setup, site, pictures).unwrap()
    }

    fn games(&self) -> Vec<String> {
        names(&self.at("sd/Games"))
    }
}

/// Everything in a folder, leftovers too.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() {
            names.extend(self::names(&entry.path()).iter().map(|inner| format!("{name}/{inner}")));
        } else {
            names.push(name);
        }
    }
    names.sort();
    names
}

fn titles(card: &Card) -> Vec<String> {
    card.shelf().games.into_iter().map(|game| game.title).collect()
}
