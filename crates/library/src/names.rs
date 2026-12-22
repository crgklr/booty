//! How titles and filenames are compared. `tools/scan_roms.py` (`plain`) does the same when the catalog is made.

const REGIONS: [&str; 8] = ["japan", "usa", "export", "korea", "asia", "australia", "europe", "world"];

/// ASCII letters and digits only, small, without the region at the end: `CAPCOM VS SNK 2  JAPAN` is `capcomvssnk2`.
pub fn plain(title: &str) -> String {
    let title = title.to_lowercase();
    let mut words: Vec<&str> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    while words.len() > 1 && words.last().is_some_and(|w| REGIONS.contains(w)) {
        words.pop();
    }
    words.concat()
}

/// The filename without its type, for showing and as a last clue.
pub fn stem(filename: &str) -> &str {
    match filename.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => filename,
    }
}

/// `The King of Route 66` sorts under K.
pub fn sort_title(title: &str) -> String {
    let small = title.to_lowercase();
    let rest = small.strip_prefix("the ").or_else(|| small.strip_prefix("a ")).unwrap_or(&small);
    rest.trim_start().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_compare_without_region_spacing_or_marks() {
        assert_eq!(plain("CAPCOM VS SNK 2  JAPAN"), "capcomvssnk2");
        assert_eq!(plain("MARVEL VS CAPCOM2  JAPAN"), plain("Marvel vs. Capcom 2"));
        assert_eq!(plain("Guilty Gear XX #Reload"), "guiltygearxxreload");
        assert_eq!(plain("JAPAN"), "japan");
        assert_eq!(plain("ぷよぷよ"), "");
    }

    #[test]
    fn stems_and_sorting() {
        assert_eq!(stem("guilty_gear_x_ver._1.5.bin"), "guilty_gear_x_ver._1.5");
        assert_eq!(stem("noextension"), "noextension");
        assert_eq!(stem(".bin"), ".bin");
        assert_eq!(sort_title("The King of Route 66"), "king of route 66");
        assert_eq!(sort_title("Akatsuki"), "akatsuki");
    }
}
