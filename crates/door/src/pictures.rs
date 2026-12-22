//! Loads, cuts and scales pictures away from the drawing thread, and remembers the recent ones.
//!
//! Each picture is made at exactly the size it is shown. Asking never waits: the answer is the picture if it is
//! ready, and otherwise nothing for now, with a call when it arrives. A missing or damaged file stays nothing.

use anyhow::Context;
use booty_library::{Crop, Image as Art, Picture, System};
use fast_image_resize::{PixelType, ResizeOptions, Resizer, images::Image as Plane};
use image::ImageReader;
use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::HashMap,
    io::Cursor,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread,
};

/// Enough for a screen of covers and both neighbors of the open game, on a Pi with 1 GB.
const BUDGET: usize = 48 << 20;
/// No picture Booty uses is larger. A file that claims to be is not worth the memory.
const LARGEST_SIDE: u32 = 8192;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    File(PathBuf),
    /// Craig's painting of a system. These ship inside the program.
    Painting(System),
    /// His arcade.
    Arcade,
    /// One of the two frames of his Geese.
    Geese(usize),
}

pub const WHOLE: Crop = Crop { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 };

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Cut {
    source: Source,
    /// Left, top, right and bottom of the part of the picture, in millionths so it can be compared.
    part: [i32; 4],
    width: u32,
    height: u32,
    /// Cut to the shape of the logo's B.
    logo: bool,
}

impl Cut {
    /// A part of a picture. A space of another shape gets the middle of it, never a stretched one.
    pub fn new(source: Source, part: Crop, width: u32, height: u32) -> Self {
        let part = [part.left, part.top, part.right, part.bottom].map(|v| (v * 1e6) as i32);
        Self { source, part, width, height, logo: false }
    }

    pub fn of(picture: &Picture, width: u32, height: u32) -> Self {
        Self::new(Source::File(picture.image.path.clone()), picture.crop, width, height)
    }

    pub fn whole(image: &Art, width: u32, height: u32) -> Self {
        Self::new(Source::File(image.path.clone()), WHOLE, width, height)
    }

    /// A picture for the splash, inside the big B.
    pub fn logo(source: Source, part: Crop) -> Self {
        Self { logo: true, ..Self::new(source, part, 610, 554) }
    }

    /// Left, top, width and height in a picture of this size: the right shape, and always inside the picture.
    fn area(&self, width: f64, height: f64) -> [f64; 4] {
        let [left, top, right, bottom] = self.part.map(|v| f64::from(v) / 1e6);
        let (part_width, part_height) = (right - left, bottom - top);
        let ratio = f64::from(self.width) / f64::from(self.height);
        let room = (part_width * width).clamp(1.0, width).min((part_height * height).clamp(1.0, height) * ratio);
        let (w, h) = (room, room / ratio);
        let x = left * width + (part_width * width - w) / 2.0;
        let y = top * height + (part_height * height - h) / 2.0;
        // Rounding can leave a hair less than nothing beside a part as wide as its picture.
        [x.clamp(0.0, (width - w).max(0.0)), y.clamp(0.0, (height - h).max(0.0)), w, h]
    }
}

enum Pixels {
    Plain(SharedPixelBuffer<Rgb8Pixel>),
    Shaped(SharedPixelBuffer<Rgba8Pixel>),
}

#[derive(Default)]
struct Desk {
    /// The newest request is served first: it is the one on screen.
    wanted: Vec<Cut>,
    done: Vec<(Cut, Option<Pixels>)>,
}

struct Kept {
    image: Option<slint::Image>,
    bytes: usize,
    used: u64,
}

pub struct Pictures {
    desk: Arc<(Mutex<Desk>, Condvar)>,
    kept: HashMap<Cut, Kept>,
    waiting: Vec<Cut>,
    turn: u64,
}

impl Pictures {
    /// `arrived` is called on a loading thread; answer by calling [`Pictures::collect`] on the drawing thread.
    pub fn new(arrived: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        let desk = Arc::new((Mutex::new(Desk::default()), Condvar::new()));
        let arrived = Arc::new(arrived);
        for n in 0..2 {
            let (desk, arrived) = (desk.clone(), arrived.clone());
            thread::Builder::new().name(format!("pictures {n}")).spawn(move || {
                let mut resizer = Resizer::new();
                loop {
                    let cut = next(&desk);
                    let pixels = make(&cut, &mut resizer)
                        .inspect_err(|e| log::debug!("no picture from {:?}: {e:#}", cut.source))
                        .ok();
                    lock(&desk.0).done.push((cut, pixels));
                    arrived();
                }
            })?;
        }
        Ok(Self { desk, kept: HashMap::new(), waiting: Vec::new(), turn: 0 })
    }

    pub fn get(&mut self, cut: &Cut) -> Option<slint::Image> {
        self.turn += 1;
        if let Some(kept) = self.kept.get_mut(cut) {
            kept.used = self.turn;
            return kept.image.clone();
        }
        if !self.waiting.contains(cut) {
            self.waiting.push(cut.clone());
            lock(&self.desk.0).wanted.push(cut.clone());
            self.desk.1.notify_one();
        }
        None
    }

    /// The picture wanted, or the spare one when there is none or its file is no good.
    pub fn get_or(&mut self, wanted: Option<Cut>, spare: Cut) -> Option<slint::Image> {
        match wanted.filter(|cut| !matches!(self.kept.get(cut), Some(Kept { image: None, .. }))) {
            Some(cut) => self.get(&cut),
            None => self.get(&spare),
        }
    }

    /// Whether a picture is ready, or never will be.
    pub fn decided(&self, cut: &Cut) -> bool {
        self.kept.contains_key(cut)
    }

    /// Takes in the pictures that have arrived, and says how many.
    pub fn collect(&mut self) -> usize {
        let done = std::mem::take(&mut lock(&self.desk.0).done);
        let new = done.len();
        for (cut, pixels) in done {
            self.waiting.retain(|w| *w != cut);
            let bytes = pixels.as_ref().map_or(0, |_| cut.width as usize * cut.height as usize * 4);
            let image = pixels.map(|p| match p {
                Pixels::Plain(p) => slint::Image::from_rgb8(p),
                Pixels::Shaped(p) => slint::Image::from_rgba8_premultiplied(p),
            });
            self.turn += 1;
            self.kept.insert(cut, Kept { image, bytes, used: self.turn });
        }
        self.tidy();
        new
    }

    /// Lets go of the pictures not asked for in the longest time. Ones on screen stay alive there.
    fn tidy(&mut self) {
        let mut total: usize = self.kept.values().map(|k| k.bytes).sum();
        while total > BUDGET {
            let Some(oldest) = self.kept.iter().filter(|(_, k)| k.bytes > 0).min_by_key(|(_, k)| k.used) else {
                return;
            };
            let (cut, bytes) = (oldest.0.clone(), oldest.1.bytes);
            self.kept.remove(&cut);
            total -= bytes;
        }
    }
}

fn lock(desk: &Mutex<Desk>) -> MutexGuard<'_, Desk> {
    desk.lock().unwrap_or_else(|e| e.into_inner())
}

fn next(desk: &(Mutex<Desk>, Condvar)) -> Cut {
    let mut held = lock(&desk.0);
    loop {
        if let Some(cut) = held.wanted.pop() {
            return cut;
        }
        held = desk.1.wait(held).unwrap_or_else(|e| e.into_inner());
    }
}

fn make(cut: &Cut, resizer: &mut Resizer) -> anyhow::Result<Pixels> {
    let bytes = match &cut.source {
        Source::File(path) => std::fs::read(path)?.into(),
        Source::Painting(system) => std::borrow::Cow::Borrowed(painting(*system)),
        Source::Arcade => std::borrow::Cow::Borrowed(&include_bytes!("../assets/paintings/arcade.jpg")[..]),
        Source::Geese(frame) => return geese(*frame, cut),
    };
    let mut reader = ImageReader::new(Cursor::new(&bytes[..])).with_guessed_format()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(LARGEST_SIDE), Some(LARGEST_SIDE));
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let whole = reader.decode()?.into_rgb8();
    let (w, h) = whole.dimensions();
    let [left, top, width, height] = cut.area(f64::from(w), f64::from(h));
    let from = Plane::from_vec_u8(w, h, whole.into_raw(), PixelType::U8x3)?;
    let mut to = SharedPixelBuffer::<Rgb8Pixel>::new(cut.width, cut.height);
    let mut plane = Plane::from_slice_u8(cut.width, cut.height, to.make_mut_bytes(), PixelType::U8x3)?;
    resizer.resize(&from, &mut plane, &ResizeOptions::new().crop(left, top, width, height))?;
    Ok(if cut.logo { Pixels::Shaped(inside_b(&to)?) } else { Pixels::Plain(to) })
}

/// Craig's GIF pixel for pixel: only the empty background at its sides is left off.
fn geese(frame: usize, cut: &Cut) -> anyhow::Result<Pixels> {
    use image::AnimationDecoder;
    let gif = image::codecs::gif::GifDecoder::new(Cursor::new(&include_bytes!("../assets/paintings/geese.gif")[..]))?;
    let frame = gif.into_frames().nth(frame).context("Geese has two frames")??.into_buffer();
    let [left, top, _, _] = cut.part.map(|v| f64::from(v) / 1e6);
    let (x, y) = ((left * f64::from(frame.width())).round() as u32, (top * f64::from(frame.height())).round() as u32);
    anyhow::ensure!(x + cut.width <= frame.width() && y + cut.height <= frame.height(), "outside the frame");
    let part = image::imageops::crop_imm(&frame, x, y, cut.width, cut.height).to_image();
    let mut out = SharedPixelBuffer::<Rgb8Pixel>::new(cut.width, cut.height);
    for (to, from) in out.make_mut_slice().iter_mut().zip(part.pixels()) {
        *to = Rgb8Pixel { r: from.0[0], g: from.0[1], b: from.0[2] };
    }
    Ok(Pixels::Plain(out))
}

fn painting(system: System) -> &'static [u8] {
    match system {
        System::Naomi => include_bytes!("../assets/paintings/naomi.jpg"),
        System::Naomi2 => include_bytes!("../assets/paintings/naomi2.jpg"),
        System::Triforce => include_bytes!("../assets/paintings/triforce.jpg"),
        System::Chihiro => include_bytes!("../assets/paintings/chihiro.jpg"),
        System::Atomiswave => include_bytes!("../assets/paintings/atomiswave.jpg"),
    }
}

fn inside_b(art: &SharedPixelBuffer<Rgb8Pixel>) -> anyhow::Result<SharedPixelBuffer<Rgba8Pixel>> {
    let shape = image::load_from_memory(include_bytes!("../assets/b.png"))?.into_rgba8();
    anyhow::ensure!(shape.dimensions() == (art.width(), art.height()), "the art is not the size of the B");
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(art.width(), art.height());
    for ((to, from), shape) in out.make_mut_slice().iter_mut().zip(art.as_slice()).zip(shape.pixels()) {
        let alpha = shape.0[3];
        let ink = |v: u8| (u16::from(v) * u16::from(alpha) / 255) as u8;
        *to = Rgba8Pixel { r: ink(from.r), g: ink(from.g), b: ink(from.b), a: alpha };
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(part: Crop, width: u32, height: u32) -> Cut {
        Cut::new(Source::Arcade, part, width, height)
    }

    #[test]
    fn a_picture_of_any_size_can_fill_any_space() {
        for (width, height) in (1..400).flat_map(|w| [(w, 7 * w % 391 + 1), (w, w), (w * 3, w * 4)]) {
            for (w, h) in [(250, 333), (640, 600), (60, 400), (1067, 800), (1, 1)] {
                let [x, y, wide, tall] = cut(WHOLE, w, h).area(f64::from(width), f64::from(height));
                assert!(x >= 0.0 && y >= 0.0 && wide > 0.0 && tall > 0.0);
                assert!(x + wide <= f64::from(width) + 1e-6 && y + tall <= f64::from(height) + 1e-6);
            }
        }
    }

    #[test]
    fn a_part_is_always_inside_the_picture_and_never_stretched() {
        for (left, top, right, bottom) in [(0.9, 0.0, 1.2, 0.5), (-3.0, 9.0, 4.0, 9.0), (0.2, 0.2, 0.3, 0.3)] {
            let [x, y, w, h] = cut(Crop { left, top, right, bottom }, 96, 200).area(1000.0, 700.0);
            assert!((w / h - 0.48).abs() < 1e-6);
            assert!(x >= 0.0 && y >= 0.0 && x + w <= 1000.0 && y + h <= 700.0, "{x} {y} {w} {h}");
        }
    }

    #[test]
    fn the_whole_picture_gives_its_middle() {
        assert_eq!(cut(WHOLE, 800, 600).area(1920.0, 1080.0), [240.0, 0.0, 1440.0, 1080.0]);
        assert_eq!(cut(WHOLE, 800, 600).area(600.0, 800.0), [0.0, 175.0, 600.0, 450.0]);
    }

    #[test]
    fn geese_has_two_different_frames() {
        let frame = |n| {
            let part = Crop { left: 98.0 / 1280.0, ..WHOLE };
            let Pixels::Plain(p) = geese(n, &Cut::new(Source::Geese(n), part, 900, 800)).unwrap() else { panic!() };
            p.as_bytes().to_vec()
        };
        assert_ne!(frame(0), frame(1));
        assert!(geese(2, &cut(WHOLE, 900, 800)).is_err());
    }

    #[test]
    fn a_missing_file_is_an_answer_too() {
        let (send, arrived) = std::sync::mpsc::channel();
        let mut pictures = Pictures::new(move || send.send(()).unwrap()).unwrap();
        let missing = Cut::new(Source::File("/nowhere/at/all.jpg".into()), WHOLE, 10, 10);
        assert!(pictures.get(&missing).is_none());
        arrived.recv().unwrap();
        pictures.collect();
        assert!(pictures.decided(&missing) && pictures.get(&missing).is_none());
    }

    #[test]
    fn a_damaged_picture_gives_way_to_the_spare_one() {
        let mut pictures = Pictures::new(|| ()).unwrap();
        let bad = Cut::new(Source::File("/nowhere.jpg".into()), WHOLE, 96, 200);
        let spare = Cut::new(Source::Arcade, WHOLE, 96, 200);
        for _ in 0..500 {
            if pictures.get_or(Some(bad.clone()), spare.clone()).is_some() {
                return;
            }
            thread::sleep(std::time::Duration::from_millis(10));
            pictures.collect();
        }
        panic!("the spare picture never came");
    }

    #[test]
    fn a_painting_comes_out_at_the_size_asked_for() {
        let wanted = Cut::new(Source::Painting(System::Naomi), WHOLE, 88, 200);
        let Pixels::Plain(p) = make(&wanted, &mut Resizer::new()).unwrap() else { panic!("not cut to the B") };
        assert_eq!((p.width(), p.height()), (88, 200));
        let Pixels::Shaped(p) = make(&Cut::logo(Source::Arcade, WHOLE), &mut Resizer::new()).unwrap() else {
            panic!("cut to the B")
        };
        assert_eq!(p.as_slice()[0].a, 0, "the corner is outside the B");
    }
}
