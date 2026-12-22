//! Measures lettering by its ink, not by its text box.
//!
//! Every margin in the design is counted from where a letter's ink starts, and titles are sized so their ink
//! exactly fills a space. The screens ask here for both numbers, per unit of type size.

use crate::Face;
use harfrust::{FontRef, ShapeOptions, ShaperData, UnicodeBuffer};
use skrifa::{MetadataProvider, instance::LocationRef, instance::Size};
use std::{cell::RefCell, collections::HashMap};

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
}

fn font(face: Face) -> &'static [u8] {
    match face {
        Face::Poster => include_bytes!("../assets/fonts/BootyPoster.ttf"),
        Face::Second => include_bytes!("../assets/fonts/BootySecond.ttf"),
        Face::Label => include_bytes!("../assets/fonts/BootyLabel.ttf"),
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
    fn nothing_and_spaces_have_no_ink() {
        let ink = Ink::default();
        assert_eq!(ink.of("", Face::Body), Extent::default());
        assert_eq!(ink.of("  ", Face::Body), Extent::default());
    }
}
