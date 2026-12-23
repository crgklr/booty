//! Which Booty this copy of the app puts on SD cards, and where it gets it. Given when a release is built, from outside:
//! `BOOTY_IMAGE_URL`, `BOOTY_IMAGE_SHA256`, `BOOTY_UPDATE_URL`, `BOOTY_UPDATE_SHA256` and `BOOTY_VERSION`. An address is
//! `https://`, or `file:///` for a build that is tried out where it was made. Both are compared with the checksum.

use booty_cardmaker::{Download, Source};

#[derive(Debug, Clone, Default)]
pub struct Release {
    /// For a new SD card.
    pub image: Option<Download>,
    /// For one that has an older Booty, with the version it brings.
    pub update: Option<(Download, String)>,
}

impl Release {
    pub fn built_in() -> Self {
        let update = download(option_env!("BOOTY_UPDATE_URL"), option_env!("BOOTY_UPDATE_SHA256"));
        Self {
            image: download(option_env!("BOOTY_IMAGE_URL"), option_env!("BOOTY_IMAGE_SHA256")),
            update: update.zip(option_env!("BOOTY_VERSION").map(str::to_owned)),
        }
    }
}

fn download(url: Option<&str>, sha256: Option<&str>) -> Option<Download> {
    let url = url?;
    let here = url.strip_prefix("file://").filter(|path| path.starts_with('/'));
    let from = here.map_or_else(|| Source::Web(url.to_owned()), |path| Source::File(path.into()));
    Some(Download { from, sha256: sha256?.parse().ok()? })
}

/// `1.10.0` is newer than `1.9.0`. An SD card that does not say has an old one.
pub fn newer(offered: &str, there: Option<&str>) -> bool {
    let numbers = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    there.is_none_or(|there| numbers(offered) > numbers(there))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn booty_comes_from_the_web_or_from_a_file_here_and_never_without_a_checksum() {
        let sum = "ab".repeat(32);
        let from = |url| download(Some(url), Some(&sum)).map(|download| download.from);
        assert_eq!(from("https://x.y/b.img.xz"), Some(Source::Web("https://x.y/b.img.xz".into())));
        assert_eq!(from("file:///a/b c.img.xz"), Some(Source::File("/a/b c.img.xz".into())));
        assert_eq!(
            from("file://x/b.img.xz"),
            Some(Source::Web("file://x/b.img.xz".into())),
            "refused later: not https"
        );
        assert_eq!(download(Some("file:///a/b.img.xz"), None), None);
        assert_eq!(download(Some("file:///a/b.img.xz"), Some("12")), None);
    }

    #[test]
    fn versions_are_numbers() {
        assert!(newer("0.10.0", Some("0.9.0")) && newer("0.1.0", None));
        assert!(!newer("0.1.0", Some("0.1.0")) && !newer("0.1.0", Some("1.0")));
    }

    #[test]
    fn half_an_answer_is_none() {
        assert!(download(Some("https://example.com/booty.img.xz"), None).is_none());
        assert!(download(Some("https://example.com/booty.img.xz"), Some("short")).is_none());
        assert!(download(Some("https://example.com/booty.img.xz"), Some(&"0a".repeat(32))).is_some());
    }
}
