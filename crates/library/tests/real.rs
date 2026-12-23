//! The real catalog and Craig's own files. Skipped where they are not present.

#![cfg(unix)]

use booty_library::*;
use booty_proto::Region::Japan as JAPAN;
use std::{env, path::PathBuf, time::Instant};

#[test]
fn craigs_files_identify_themselves_without_their_filenames() {
    let place = |name| env::var_os(name).map(PathBuf::from).filter(|p| p.exists());
    let (Some(catalog), Some(roms)) = (place("BOOTY_CATALOG"), place("BOOTY_TEST_ROMS")) else {
        println!("SKIPPED: BOOTY_CATALOG and BOOTY_TEST_ROMS are not both set");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let games = dir.path().join("games");
    std::fs::create_dir(&games).unwrap();
    let mut count = 0;
    let mut folders = vec![roms];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bin")) {
                std::os::unix::fs::symlink(path, games.join(format!("{count}.bin"))).unwrap();
                count += 1;
            }
        }
    }
    let media = place("BOOTY_MEDIA").unwrap_or_default();
    let start = Instant::now();
    let library = Library::open(Places { catalog, media, games, data: dir.path().join("data") }).unwrap();
    println!("opened in {:?}", start.elapsed());
    let start = Instant::now();
    let mut steps = Vec::new();
    let report = library.scan(&RomReader, |step| steps.push(step)).unwrap();
    println!("scanned in {:?}: {report:?}\n{:?}", start.elapsed(), steps.last());
    for game in library.games(&Filter::default()) {
        let page = library.page(&game.key, JAPAN).unwrap().unwrap();
        println!(
            "{:?} {} [{} / {}] {:?} clip:{} logo:{} foot:{}",
            page.files[0].matched_by,
            game.title,
            game.main_title,
            game.rest_of_title,
            game.system,
            game.clip.is_some(),
            page.logo.is_some(),
            game.foot.is_some()
        );
    }
    assert_eq!((report.files, report.games), (count, count), "every file is a different, known game");
    assert!(report.unknown.is_empty() && report.damaged.is_empty() && report.twice.is_empty());
}
