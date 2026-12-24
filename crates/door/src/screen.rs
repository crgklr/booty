//! How the door fits the display it is on.
//!
//! Every screen is drawn 1280 wide and made larger or smaller as a whole. Displays differ a little in shape, so the
//! height is 800 on a 1280x800 display, 768 on 800x480 and 750 on 1024x600. The Slint side of this is `Stage.tall`.

use std::sync::OnceLock;

const WIDTH: f32 = 1280.0;
const TALLEST: f32 = 800.0;
const SHORTEST: f32 = 750.0;
/// Gameplay in the open book, and the top of the row below it.
const GAMEPLAY: f32 = 600.0;

static TALL: OnceLock<f32> = OnceLock::new();

/// The door's height and how much larger than that to draw it, for a display of this many pixels.
pub fn fit(width: u32, height: u32) -> (f32, f32) {
    let (width, height) = (width as f32, height as f32);
    // On a display that is wider still, the height decides, so that nothing is cut off.
    let scale = (width / WIDTH).min(height / SHORTEST);
    ((height / scale).clamp(SHORTEST, TALLEST).floor(), scale)
}

/// Said once, before anything is drawn.
pub fn set_tall(tall: f32) {
    let _ = TALL.set(tall);
}

pub fn tall() -> f32 {
    TALL.get().copied().unwrap_or(TALLEST)
}

/// Height of the row below the gameplay.
pub fn foot() -> f32 {
    tall() - GAMEPLAY
}

/// Width of gameplay as tall as the screen.
pub fn wide() -> f32 {
    (tall() * 4.0 / 3.0).round()
}

/// Height of a row in a list. Eight of them stand above the letters.
pub fn row() -> f32 {
    ((tall() - 94.0) / 8.0).floor()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_door_fills_the_displays_it_is_made_for() {
        for (width, height, tall, scale) in [(1280, 800, 800.0, 1.0), (1024, 600, 750.0, 0.8), (800, 480, 768.0, 0.625)]
        {
            assert_eq!(fit(width, height), (tall, scale));
            assert_eq!((WIDTH * scale, tall * scale), (width as f32, height as f32));
        }
    }

    #[test]
    fn nothing_is_cut_off_on_other_displays() {
        for (width, height) in [(1920, 1080), (1920, 1200), (1280, 720), (1024, 768), (720, 1280)] {
            let (tall, scale) = fit(width, height);
            assert!(WIDTH * scale <= width as f32 + 0.5 && tall * scale <= height as f32 + 0.5, "{width}x{height}");
        }
    }
}
