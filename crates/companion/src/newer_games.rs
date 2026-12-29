//! A newer list of games than the one this app came with. It is asked for each time an SD card is opened that has a game
//! without its art, so that a game or a picture added later needs no new version of the app.
//!
//! The file at `BOOTY_GAMES_URL`, given when the app is built, is signed like the one in [`release`]:
//!
//! ```text
//! games 2026122801
//! catalog 3
//! list <sha256> <address>
//! ```
//!
//! `games` is the list's number, `catalog` the kind of list. An app that cannot read that kind leaves it alone.

use crate::{places, release};
use booty_cardmaker::{Download, Problem};
use booty_library::list_number;
use std::{fs, path::Path};

/// Signed along with the file, so that no other signed file can be taken for this one.
const PURPOSE: &str = "games";
const KIND: &str = "3";

/// Where the newest list is told, if this build knows.
pub fn address() -> Option<&'static str> {
    option_env!("BOOTY_GAMES_URL").filter(|address| !address.is_empty())
}

/// Gets the newest list if it is newer than what is here. `true`: there is one, and [`places::catalog`] gives it from now on.
/// Goes on the internet, so not for the drawing thread.
pub fn look(address: &str) -> bool {
    let text = match release::text(address) {
        Ok(text) => text,
        Err(why) => {
            log::warn!("no word of a newer list of games: {why}");
            return false;
        }
    };
    let Some((number, list)) = read(&text, release::KEY) else {
        log::warn!("the newest list of games is not for this version, or not signed");
        return false;
    };
    let here = places::catalog().ok().and_then(|here| list_number(&here));
    if here.is_some_and(|here| here >= number) {
        return false;
    }
    match take(&list, number, &places::kept()) {
        Ok(()) => log::info!("a newer list of games: {number}"),
        Err(why) => log::warn!("the newer list of games did not come: {why}"),
    }
    places::catalog().ok().and_then(|now| list_number(&now)) == Some(number)
}

fn read(text: &str, key: &str) -> Option<(i64, Download)> {
    let told = release::signed(text, key, PURPOSE)?;
    let kind = release::line(told, "catalog")?;
    let number = release::line(told, "games")?.parse().ok()?;
    let list = release::download(release::line(told, "list")?)?;
    (kind == KIND).then_some((number, list))
}

fn take(list: &Download, number: i64, kept: &Path) -> Result<(), Problem> {
    let unreadable = |e: std::io::Error| Problem::FileUnreadable(e.to_string());
    let came = booty_cardmaker::fetch(list, &kept.join("downloads"), |_| {})?;
    // Whatever is there must always be whole, so it is replaced in one step.
    let new = kept.join(format!("{}.{}", places::NEWER, std::process::id()));
    fs::copy(&came, &new).map_err(unreadable)?;
    if came.starts_with(kept) {
        let _ = fs::remove_file(&came);
    }
    if list_number(&new) != Some(number) {
        let _ = fs::remove_file(&new);
        return Err(Problem::FileDamaged);
    }
    fs::rename(&new, kept.join(places::NEWER)).map_err(unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed with a key that was made for this test and thrown away. The second is signed as the newest Booty is.
    const THEIRS: &str = "RWRaXHTfXEla6qbNQM7sRukB/RVJVuS0uUPXD9GIv1mHVU7fk14wQX9N";
    const FILE: &str = "\
untrusted comment: signature from minisign secret key
RURaXHTfXEla6heC0J6nCVFA5T+BFkyUhlgM1ktHlwYaOuUzfuj1QmV4Nl7ByjQdgKXT9nfnN1IHIVTSLsl+xST08uZFAzgkawg=
trusted comment: games
qjkfy8kNNlfyaTgqcMumIBnAQqdAxlRoVQrBlHjhUlDKKjU6esfqis+lD7YQ8dCAnawisLSJGqysj/g/v/yBCA==
games 2026122802
catalog 3
list 0000000000000000000000000000000000000000000000000000000000000001 https://example.com/games.db
";
    const FOR_SOMETHING_ELSE: &str = "\
untrusted comment: signature from minisign secret key
RURaXHTfXEla6heC0J6nCVFA5T+BFkyUhlgM1ktHlwYaOuUzfuj1QmV4Nl7ByjQdgKXT9nfnN1IHIVTSLsl+xST08uZFAzgkawg=
trusted comment: newest
5wzBoAxpBjJHpxDkVfmZg+sBA9NkfqjWMSSMpaXPA74/pMhTW76MZKHKu5L/Z+LA+sj6VWzXwor9VocFJp4CBQ==
games 2026122802
catalog 3
list 0000000000000000000000000000000000000000000000000000000000000001 https://example.com/games.db
";

    #[test]
    fn a_signed_list_is_taken_and_no_other() {
        let (number, list) = read(FILE, THEIRS).unwrap();
        assert_eq!(number, 2026122802);
        assert_eq!(list.from, booty_cardmaker::Source::Web("https://example.com/games.db".into()));
        assert!(read(FILE, release::KEY).is_none(), "someone else signed it");
        assert!(read(FOR_SOMETHING_ELSE, THEIRS).is_none(), "it was signed as something else");
        for (was, now) in
            [("games 2026122802", "games 2026122902"), ("example.com", "example.org"), ("catalog 3", "catalog 4")]
        {
            assert!(read(&FILE.replace(was, now), THEIRS).is_none(), "{now} is not what was signed");
        }
    }

    #[test]
    fn only_a_whole_list_replaces_what_is_there() {
        let kept = std::env::temp_dir().join(format!("booty-newer-{}", std::process::id()));
        fs::create_dir_all(&kept).unwrap();
        let file = kept.join("offered.db");
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/booty.db");
        let offer = |sum: &str| {
            let line = format!("{sum} file://{}", file.display());
            release::download(&line).unwrap()
        };
        fs::write(&file, "not a list").unwrap();
        // The checksum of those words.
        let words = "06a205df525ba8f7adbb948dd552b6478904f7090c3483442233d395d1343352";
        assert!(take(&offer(words), 1, &kept).is_err());
        assert!(take(&offer(&"0".repeat(64)), 1, &kept).is_err());
        assert!(!kept.join(places::NEWER).exists());
        assert!(list_number(&shipped).is_some(), "the list in the app has a number");
        assert!(list_number(&file).is_none());
        fs::remove_dir_all(kept).unwrap();
    }
}
