//! Measures lettering by its ink, not by its text box.
//!
//! Every margin in the design is counted from where a letter's ink starts, and titles are sized so their ink
//! exactly fills a space. The screens ask here for both numbers, per unit of type size.

use crate::{Face, Fit};
use harfrust::{FontRef, ShapeOptions, ShaperData, UnicodeBuffer};
use skrifa::{MetadataProvider, instance::LocationRef, instance::Size};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Extent {
    /// From the start of the text box to the first ink.
    pub left: f32,
    pub width: f32,
}

#[derive(Default)]
pub struct Ink {
    known: RefCell<HashMap<Face, HashMap<String, Extent>>>,
}

impl Ink {
    pub fn of(&self, text: &str, face: Face) -> Extent {
        if let Some(extent) = self.known.borrow().get(&face).and_then(|known| known.get(text)) {
            return *extent;
        }
        let extent = measure(text, font(face)).unwrap_or_default();
        let mut known = self.known.borrow_mut();
        let known = known.entry(face).or_default();
        // Counting text such as a percentage would otherwise grow this forever.
        if known.len() > 2000 {
            known.clear();
        }
        known.insert(text.to_owned(), extent);
        extent
    }

    /// The narrowest poster cut whose capitals stay within `most` when the words fill `width`. The widest cut is the
    /// last resort, and then the words stay narrower than the space.
    pub fn fit(&self, text: &str, width: f32, most: f32) -> Fit {
        const CUTS: [Face; 6] =
            [Face::Poster, Face::Poster75, Face::Poster88, Face::Poster100, Face::Poster112, Face::Wide];
        let fits = CUTS.into_iter().map(|face| Fit { face, size: width / self.of(text, face).width.max(0.1) });
        // A short word may stand a little taller, which looks better than a gap beside it.
        let mut widest = Fit { face: Face::Wide, size: most * 1.2 / CAP };
        for fit in fits {
            if fit.size * CAP <= most {
                return fit;
            }
            widest.size = widest.size.min(fit.size);
        }
        widest
    }

    /// Breaks a sentence into lines. A word longer than the line gets one of its own.
    pub fn wrap(&self, text: &str, width: f32, size: f32) -> Vec<String> {
        self.wrap_in(Face::Body, text, width, size)
    }

    pub fn wrap_in(&self, face: Face, text: &str, width: f32, size: f32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for word in text.split_whitespace() {
            if let Some(line) = lines.last_mut() {
                let longer = format!("{line} {word}");
                if self.of(&longer, face).width * size <= width {
                    *line = longer;
                    continue;
                }
            }
            lines.push(word.to_owned());
        }
        lines
    }

    /// A name in capitals, on two lines of about the same length when it has the words for it.
    pub fn name_lines(&self, name: &str) -> Vec<String> {
        self.halves(&name.to_uppercase(), Face::Poster)
    }

    /// A short note: on one line where it fits, or else on two of about the same length.
    pub fn note_lines(&self, note: &str, width: f32, size: f32) -> Vec<String> {
        let lines = self.wrap(note, width, size);
        if lines.len() == 2 { self.halves(note, Face::Body) } else { lines }
    }

    fn halves(&self, text: &str, face: Face) -> Vec<String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let halves = |at: usize| [words[..at].join(" "), words[at..].join(" ")];
        let longest = |at: usize| halves(at).iter().map(|half| self.of(half, face).width).fold(0.0, f32::max);
        // "VS." belongs to the name before it, as on the games' own covers.
        let breaks = (1..words.len()).filter(|&at| words[at] != "VS.");
        match breaks.min_by(|&a, &b| longest(a).total_cmp(&longest(b))) {
            Some(at) => halves(at).into(),
            None => vec![text.to_owned()],
        }
    }
}

/// Lets the screens ask.
pub fn connect(ink: Rc<Ink>, to: &crate::Ink<'_>) {
    let known = ink.clone();
    to.on_width(move |text, face| known.of(&text, face).width);
    let known = ink.clone();
    to.on_left(move |text, face| known.of(&text, face).left);
    let known = ink.clone();
    to.on_fit(move |text, width, most| known.fit(&text, width, most));
    let lines = |lines: Vec<String>| {
        let lines: Vec<slint::SharedString> = lines.into_iter().map(Into::into).collect();
        slint::ModelRc::new(slint::VecModel::from(lines))
    };
    let known = ink.clone();
    to.on_wrap(move |text, width, size| lines(known.wrap(&text, width, size)));
    to.on_name_lines(move |name| lines(ink.name_lines(&name)));
}

/// Height of a capital letter, per unit of type size.
pub const CAP: f32 = 0.688;

fn font(face: Face) -> &'static [u8] {
    match face {
        Face::Poster => include_bytes!("../assets/fonts/BootyPoster.ttf"),
        Face::Poster75 => include_bytes!("../assets/fonts/BootyPoster75.ttf"),
        Face::Poster88 => include_bytes!("../assets/fonts/BootyPoster88.ttf"),
        Face::Poster100 => include_bytes!("../assets/fonts/BootyPoster100.ttf"),
        Face::Poster112 => include_bytes!("../assets/fonts/BootyPoster112.ttf"),
        Face::Wide => include_bytes!("../assets/fonts/BootyWide.ttf"),
        Face::Second => include_bytes!("../assets/fonts/BootySecond.ttf"),
        Face::Label => include_bytes!("../assets/fonts/BootyLabel.ttf"),
        Face::Detail => include_bytes!("../assets/fonts/BootyDetail.ttf"),
        Face::Body => include_bytes!("../assets/fonts/BootyBody.ttf"),
    }
}

fn measure(text: &str, font: &[u8]) -> Option<Extent> {
    let font = FontRef::new(font).ok()?;
    let per_em = f32::from(font.metrics(Size::unscaled(), LocationRef::default()).units_per_em);
    let glyphs = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let data = ShaperData::new(&font);
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let shaped = data.shaper(&font).build().shape(buffer, ShapeOptions::default());
    let (mut pen, mut left, mut right) = (0.0_f32, f32::MAX, f32::MIN);
    for (glyph, place) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        if let Some(b) = glyphs.bounds(glyph.glyph_id.into()).filter(|b| b.x_max > b.x_min) {
            let x = pen + place.x_offset as f32;
            left = left.min(x + b.x_min);
            right = right.max(x + b.x_max);
        }
        pen += place.x_advance as f32;
    }
    (right > left).then(|| Extent { left: left / per_em, width: (right - left) / per_em })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_fills_its_space_as_the_design_does() {
        // In the design "PLAY" fills 152 px at size 82.16, and "ATOMISWAVE" 304 px at size 60.5.
        let ink = Ink::default();
        assert!((152.0 / ink.of("PLAY", Face::Poster).width - 82.16).abs() < 0.5);
        assert!((304.0 / ink.of("ATOMISWAVE", Face::Poster).width - 60.5).abs() < 0.4);
    }

    #[test]
    fn short_names_get_wider_letters_not_taller_ones() {
        let ink = Ink::default();
        let long = ink.fit("CAPCOM VS.", 432.0, 92.0);
        assert_eq!(long.face, Face::Poster);
        let short = ink.fit("FISH", 432.0, 92.0);
        assert!(short.face != Face::Poster && short.size * CAP <= 92.0 * 1.2 + 0.01, "{short:?}");
        assert!(ink.fit("X", 432.0, 92.0).size * CAP <= 92.0 * 1.2 + 0.01);
    }

    #[test]
    fn names_break_evenly_and_sentences_where_they_must() {
        let ink = Ink::default();
        assert_eq!(ink.name_lines("Marvel vs. Capcom 2"), ["MARVEL VS.", "CAPCOM 2"]);
        assert_eq!(ink.name_lines("The King of Fighters XI"), ["THE KING OF", "FIGHTERS XI"]);
        assert_eq!(ink.name_lines("Ikaruga"), ["IKARUGA"]);
        assert!(ink.name_lines("").iter().all(String::is_empty));
        let lines = ink.wrap("They are on your shelf and ready to play.", 332.0, 28.0);
        assert_eq!(lines, ["They are on your shelf and", "ready to play."]);
        assert!(ink.wrap("  ", 332.0, 28.0).is_empty());
        assert_eq!(ink.note_lines("50 seconds to go", 176.0, 28.0), ["50 seconds", "to go"]);
        assert_eq!(ink.note_lines("Starting", 176.0, 28.0), ["Starting"]);
    }

    #[test]
    fn nothing_and_spaces_have_no_ink() {
        let ink = Ink::default();
        assert_eq!(ink.of("", Face::Body), Extent::default());
        assert_eq!(ink.of("  ", Face::Body), Extent::default());
    }
}
