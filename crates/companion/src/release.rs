//! The newest Booty, for the SD cards this app makes and updates. The app does not come with one: it reads a small signed file
//! at `BOOTY_NEWEST_URL`, given when it is built. An app built without that has nothing to write.
//!
//! The file is a minisign signature, four lines, and then what it signs:
//!
//! ```text
//! booty 0.4.0
//! app 0.3.0
//! image <sha256> <address>
//! update <sha256> <address>
//! newest-app 0.5.0
//! linux <sha256> <address>
//! mac <sha256> <address>
//! windows <sha256> <address>
//! ```
//!
//! `app` is the oldest version of this app that can use it. The key is the one that signs updates for the Pi, and the
//! checksums are under the signature, so whoever can change the file or what it points at still cannot pass off another
//! Booty. The last four are the newest version of this app itself, and can be left out. Lines with other names are for later versions of the app.

use crate::renew::SYSTEM;
use booty_cardmaker::{Download, Problem, Source};
use minisign_verify::{PublicKey, Signature};
use std::{fs, io::Read, time::Duration};

pub(crate) const KEY: &str = "RWRf4+E0lkJawcEwQz1jYMvtvKLSeEPVAIB53GLCmkb/9IjzFR1v6yDd";
/// Signed along with the file. Updates have their version here, so none can be taken for this file.
const PURPOSE: &str = "newest";
const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: u64 = 64 << 10;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    /// For a new SD card.
    pub image: Option<Download>,
    /// For one that has an older Booty, with the version it brings.
    pub update: Option<(Download, String)>,
    /// The newest Booty, when this app is too old for it. Then the others are empty.
    pub beyond: Option<String>,
    /// A newer version of this app, and the file for this kind of computer.
    pub app: Option<(String, Option<Download>)>,
}

/// Where the newest Booty is told, if this build knows.
pub fn address() -> Option<&'static str> {
    option_env!("BOOTY_NEWEST_URL").filter(|address| !address.is_empty())
}

pub fn look(address: &str) -> Result<Release, Problem> {
    read(&text(address)?, KEY, env!("CARGO_PKG_VERSION")).ok_or(Problem::FileDamaged)
}

/// A small file on the internet, or on this computer.
pub(crate) fn text(address: &str) -> Result<String, Problem> {
    match file_here(address) {
        Some(path) => fs::read_to_string(path).map_err(|e| Problem::FileUnreadable(e.to_string())),
        None => get(address),
    }
}

fn get(address: &str) -> Result<String, Problem> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .timeout_global(Some(PATIENCE))
        .build()
        .into();
    let mut answer = agent.get(address).call().map_err(|e| {
        log::warn!("{address}: {e}");
        Problem::Offline
    })?;
    if answer.status() != 200 {
        return Err(Problem::ServerRefused(answer.status().as_u16()));
    }
    let mut text = String::new();
    answer.body_mut().as_reader().take(LARGEST).read_to_string(&mut text).map_err(|_| Problem::Offline)?;
    Ok(text)
}

/// What a signed file says: a minisign signature, four lines, and then that. `None` if it is not signed with `key` for `purpose`.
pub(crate) fn signed<'a>(text: &'a str, key: &str, purpose: &str) -> Option<&'a str> {
    let (at, _) = text.match_indices('\n').nth(3)?;
    let (signature, told) = text.split_at(at + 1);
    let signature = Signature::decode(signature).ok()?;
    PublicKey::from_base64(key).ok()?.verify(told.as_bytes(), &signature, false).ok()?;
    (signature.trusted_comment() == purpose).then_some(told)
}

/// What comes after `name` on its line.
pub(crate) fn line<'a>(told: &'a str, name: &str) -> Option<&'a str> {
    told.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
}

/// `None` if it is not signed with `key`, or lacks something. `app` is the version of this one.
fn read(text: &str, key: &str, app: &str) -> Option<Release> {
    let told = signed(text, key, PURPOSE)?;
    let line = |name| line(told, name);
    let version = line("booty")?.to_owned();
    let newest = line("newest-app").filter(|newest| newer(newest, Some(app)));
    let newest = newest.map(|newest| (newest.to_owned(), line(SYSTEM).and_then(download)));
    let oldest = line("app")?;
    if newer(oldest, Some(app)) {
        let app = newest.or_else(|| Some((oldest.to_owned(), None)));
        return Some(Release { beyond: Some(version), app, ..Release::default() });
    }
    let (image, update) = (download(line("image")?)?, download(line("update")?)?);
    Some(Release { image: Some(image), update: Some((update, version)), beyond: None, app: newest })
}

/// A checksum and an address: `https://`, or `file:///` to try a Booty on the computer it was built on.
pub(crate) fn download(line: &str) -> Option<Download> {
    let (sha256, address) = line.split_once(' ')?;
    let from = match file_here(address) {
        Some(path) => Source::File(path.into()),
        None => Source::Web(address.to_owned()),
    };
    Some(Download { from, sha256: sha256.parse().ok()? })
}

fn file_here(address: &str) -> Option<&str> {
    address.strip_prefix("file://").filter(|path| path.starts_with('/'))
}

/// `1.10.0` is newer than `1.9.0`. An SD card that does not say has an old one.
pub fn newer(offered: &str, there: Option<&str>) -> bool {
    let numbers = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    there.is_none_or(|there| numbers(offered) > numbers(there))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed with a key that was made for this test and thrown away.
    const THEIRS: &str = "RWSi3ftkpTE9uavF6zfzpKt4ik6i9rPx13rFnFscNkaK2fZwcK8kzKLh";
    const FILE: &str = "\
untrusted comment: signature from minisign secret key
RUSi3ftkpTE9uX1lXPchpWv8ZcEkmsO6ilYLuiOJ6lhnEn7w96F0RML1vOl5C8sPC+Lpj9hqz8jc89yfwjEkNzkaebqpLJa79gI=
trusted comment: newest
fF4d9pRyiINrZwpO2srUMflzztRgWwcpE+4i9uoTIxsBTNhsxCOEK58ePpWB/koMabicQMcBc7Ae0DEaiyW6Bg==
booty 0.4.0
app 0.3.0
image 0000000000000000000000000000000000000000000000000000000000000001 https://example.com/b.img.xz
update 0000000000000000000000000000000000000000000000000000000000000002 https://example.com/B.booty
";

    #[test]
    fn the_file_says_what_to_write() {
        for app in ["0.3.0", "0.3.1", "1.0.0"] {
            let release = read(FILE, THEIRS, app).unwrap();
            let image = release.image.unwrap();
            assert_eq!(image.from, Source::Web("https://example.com/b.img.xz".into()));
            assert_eq!(image.sha256.0[31], 1);
            let (update, version) = release.update.unwrap();
            assert_eq!((update.sha256.0[31], &*version, release.beyond), (2, "0.4.0", None));
        }
    }

    #[test]
    fn an_app_that_is_too_old_is_told_so_and_gets_nothing_to_write() {
        let release = read(FILE, THEIRS, "0.2.9").unwrap();
        assert_eq!(
            release,
            Release { beyond: Some("0.4.0".into()), app: Some(("0.3.0".into(), None)), ..Release::default() }
        );
    }

    #[test]
    fn only_the_right_key_counts_and_every_letter_is_signed() {
        assert_eq!(read(FILE, KEY, "0.3.0"), None);
        for (from, to) in [
            ("booty 0.4.0", "booty 0.5.0"),
            ("0001 ", "0003 "),
            ("example.com/B", "example.org/B"),
            ("comment: newest", "comment: 0.4.0"),
        ] {
            assert!(FILE.contains(from));
            assert_eq!(read(&FILE.replace(from, to), THEIRS, "0.3.0"), None, "{from}");
        }
        for cut in [0, 60, 200, FILE.len() - 1] {
            assert_eq!(read(&FILE[..cut], THEIRS, "0.3.0"), None);
        }
    }

    #[test]
    fn bootys_own_key_can_be_read() {
        assert!(PublicKey::from_base64(KEY).is_ok());
    }

    #[test]
    fn booty_comes_from_the_web_or_from_a_file_here_and_never_without_a_checksum() {
        let sum = "ab".repeat(32);
        let from = |address: &str| download(&format!("{sum} {address}")).map(|download| download.from);
        assert_eq!(from("file:///a/b c.img.xz"), Some(Source::File("/a/b c.img.xz".into())));
        assert_eq!(from("file://x/b"), Some(Source::Web("file://x/b".into())), "refused later: not https");
        assert_eq!(download("https://x.y/b.img.xz"), None);
        assert_eq!(download("12 https://x.y/b.img.xz"), None);
    }

    #[test]
    fn versions_are_numbers() {
        assert!(newer("0.10.0", Some("0.9.0")) && newer("0.1.0", None));
        assert!(!newer("0.1.0", Some("0.1.0")) && !newer("0.1.0", Some("1.0")));
    }
}
