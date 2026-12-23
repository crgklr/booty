//! Which Booty this copy of the app puts on SD cards, and where it gets it. Given when a release is built, from outside:
//! `BOOTY_IMAGE_URL`, `BOOTY_IMAGE_SHA256`, `BOOTY_UPDATE_URL`, `BOOTY_UPDATE_SHA256` and `BOOTY_VERSION`.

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
    Some(Download { from: Source::Web(url?.to_owned()), sha256: sha256?.parse().ok()? })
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
