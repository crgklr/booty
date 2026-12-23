//! Makes the still that is shown while a clip loads, from the clip. It has to be the very picture the clip starts with.

use crate::mp4::{Movie, Mp4Error};
use openh264::{
    decoder::{DecodedYUV, Decoder},
    formats::YUVSource,
};
use std::{
    io::{Read, Seek},
    time::Duration,
};

const QUALITY: u8 = 92;
/// Clip times are kept in whole milliseconds.
const ROUNDING: Duration = Duration::from_millis(1);
/// Half a picture at 25 a second.
const NEAR: Duration = Duration::from_millis(20);
/// Average brightness, of 255, of a picture that is black or as good as black.
const DARK: u32 = 10;

#[derive(Debug, thiserror::Error)]
pub(crate) enum StillError {
    #[error(transparent)]
    Mp4(#[from] Mp4Error),
    #[error("the picture could not be decoded: {0}")]
    Decode(#[from] openh264::Error),
    #[error("the picture could not be written: {0}")]
    Encode(#[from] jpeg_encoder::EncodingError),
    #[error("there is no picture there")]
    Nothing,
}

/// The picture on screen at `start`, as a JPEG.
pub(crate) fn make(clip: &mut (impl Read + Seek), start: Duration) -> Result<Vec<u8>, StillError> {
    let movie = Movie::read(clip)?;
    jpeg(&Picture::decode(clip, &movie, key_at(&movie, start).ok_or(StillError::Nothing)?)?)
}

/// Whether times measured on another edition of a clip hold for this one: the same shape, long enough, and a bright
/// picture of its own at the start.
pub(crate) fn fits(clip: &mut (impl Read + Seek), size: (u32, u32), start: Duration, end: Duration) -> bool {
    let Ok(movie) = Movie::read(clip) else { return false };
    let key = key_at(&movie, start).filter(|&key| start.saturating_sub(movie.pictures[movie.keys[key]].at) <= NEAR);
    let bright = |key| Picture::decode(clip, &movie, key).is_ok_and(|picture| picture.brightness() > DARK);
    (movie.width, movie.height) == size && movie.length + NEAR >= end && key.is_some_and(bright)
}

/// Which of the movie's keys is on screen at `start`.
pub(crate) fn key_at(movie: &Movie, start: Duration) -> Option<usize> {
    movie.keys.iter().take_while(|&&key| movie.pictures[key].at <= start + ROUNDING).count().checked_sub(1)
}

struct Picture {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl Picture {
    /// Some keys are whole pictures but not a place where a decoder can begin. The key before gets it going.
    fn decode(clip: &mut (impl Read + Seek), movie: &Movie, key: usize) -> Result<Self, StillError> {
        let mut data = |n: usize| -> Result<Vec<u8>, StillError> {
            stream(&movie.setup, &movie.picture(clip, &movie.pictures[movie.keys[n]])?).ok_or(StillError::Nothing)
        };
        let wanted = data(key)?;
        let mut decoder = Decoder::new()?;
        match decoder.decode(&wanted) {
            Ok(Some(picture)) => return Ok(Self::of(&picture, movie)),
            _ if key == 0 => return Err(StillError::Nothing),
            _ => {}
        }
        let mut decoder = Decoder::new()?;
        decoder.decode(&data(key - 1)?)?;
        Ok(Self::of(&decoder.decode(&wanted)?.ok_or(StillError::Nothing)?, movie))
    }

    fn of(picture: &DecodedYUV, movie: &Movie) -> Self {
        let (width, height) = picture.dimensions();
        Self { width, height, rgb: colors::<3>(picture, movie.says_hd_color) }
    }

    fn brightness(&self) -> u32 {
        let sum: u64 = self.rgb.iter().map(|&c| u64::from(c)).sum();
        (sum / self.rgb.len().max(1) as u64) as u32
    }
}

/// The picture in red, green and blue, and with `N` at 4 an opaque fourth.
pub(crate) fn colors<const N: usize>(picture: &DecodedYUV, says_hd_color: bool) -> Vec<u8> {
    let ((width, height), (y_step, u_step, v_step)) = (picture.dimensions(), picture.strides());
    // As a player takes it: HD colors when the clip says so, or is that large.
    let (red_v, green_u, green_v, blue_u) =
        if says_hd_color || height > 576 { (459, 55, 136, 541) } else { (409, 100, 208, 516) };
    let mut out = vec![255; width * height * N];
    for (row, out) in out.chunks_exact_mut((width * N).max(1)).enumerate() {
        let y = picture.y().get(row * y_step..).unwrap_or_default();
        let u = picture.u().get(row / 2 * u_step..).unwrap_or_default();
        let v = picture.v().get(row / 2 * v_step..).unwrap_or_default();
        for (((two, y), &u), &v) in out.chunks_mut(2 * N).zip(y.chunks(2)).zip(u).zip(v) {
            let (u, v) = (i32::from(u) - 128, i32::from(v) - 128);
            let shift = [red_v * v, -green_u * u - green_v * v, blue_u * u];
            for (pixel, &y) in two.as_chunks_mut::<N>().0.iter_mut().zip(y) {
                let light = 298 * (i32::from(y) - 16) + 128;
                for (color, shift) in pixel.iter_mut().zip(shift) {
                    *color = ((light + shift) >> 8).clamp(0, 255) as u8;
                }
            }
        }
    }
    out
}

fn jpeg(picture: &Picture) -> Result<Vec<u8>, StillError> {
    let mut out = Vec::new();
    let side = |n| u16::try_from(n).map_err(|_| StillError::Nothing);
    let encoder = jpeg_encoder::Encoder::new(&mut out, QUALITY);
    encoder.encode(&picture.rgb, side(picture.width)?, side(picture.height)?, jpeg_encoder::ColorType::Rgb)?;
    Ok(out)
}

/// One picture the way the decoder wants it: the setup from `avcC`, then each piece after a start mark instead of its length.
pub(crate) fn stream(setup: &[u8], picture: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(picture.len() + setup.len() + 64);
    let mut piece = |data: &[u8]| {
        out.extend([0, 0, 0, 1]);
        out.extend(data);
    };
    let mut rest = setup.get(5..)?;
    for mask in [0x1F, 0xFF] {
        let (count, mut left) = rest.split_first()?;
        for _ in 0..count & mask {
            let length = usize::from(u16::from_be_bytes(*left.first_chunk()?));
            piece(left.get(2..2 + length)?);
            left = &left[2 + length..];
        }
        rest = left;
    }
    for data in Pieces::of(setup, picture)? {
        piece(data?);
    }
    Some(out)
}

/// A place where a decoder can begin, knowing nothing yet.
pub(crate) fn is_beginning(setup: &[u8], picture: &[u8]) -> bool {
    const FRESH_START: u8 = 5;
    Pieces::of(setup, picture)
        .is_some_and(|mut all| all.any(|p| p.and_then(|p| p.first()).is_some_and(|kind| kind & 0x1F == FRESH_START)))
}

/// The pieces of a picture, each of which has its length before it. `None` where it is cut off.
struct Pieces<'a> {
    width: usize,
    rest: &'a [u8],
}

impl<'a> Pieces<'a> {
    fn of(setup: &[u8], picture: &'a [u8]) -> Option<Self> {
        Some(Self { width: usize::from(setup.get(4)? & 3) + 1, rest: picture })
    }
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Option<&'a [u8]>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let piece = self.rest.split_at_checked(self.width).and_then(|(length, rest)| {
            let length = length.iter().fold(0, |n, &b| n << 8 | usize::from(b));
            rest.split_at_checked(length)
        });
        self.rest = piece.map_or(&[], |(_, rest)| rest);
        Some(piece.map(|(piece, _)| piece))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, path::PathBuf};

    /// Writes a still for each clip of the catalog to `BOOTY_STILLS`, to look at or compare.
    #[test]
    fn every_clip_of_the_catalog_gives_its_still() {
        let place = |name| env::var_os(name).map(PathBuf::from).filter(|p| p.exists());
        let (Some(catalog), Some(media), Some(out)) =
            (place("BOOTY_CATALOG"), place("BOOTY_MEDIA"), place("BOOTY_STILLS"))
        else {
            println!("SKIPPED: BOOTY_CATALOG, BOOTY_MEDIA and BOOTY_STILLS are not all set");
            return;
        };
        let data = tempfile::tempdir().unwrap();
        let places =
            booty_library::Places { catalog, media: media.clone(), games: out.clone(), data: data.path().into() };
        let art = booty_library::Library::open(places).unwrap().art().unwrap();
        let (mut good, mut bad) = (0, Vec::new());
        for art in art.values().flatten() {
            let Some(clip) = &art.clip else { continue };
            let mut file = fs::File::open(media.join(&art.path)).unwrap();
            let (Some(poster), size) = (&clip.poster, (art.width, art.height)) else { continue };
            match make(&mut file, clip.start) {
                Ok(jpeg) if fits(&mut file, size, clip.start, clip.end) => {
                    fs::write(out.join(poster.file_name().unwrap()), jpeg).unwrap();
                    good += 1;
                }
                other => bad.push((art.path.clone(), other.err().map(|e| e.to_string()))),
            }
        }
        println!("{good} good, bad: {bad:#?}");
        assert!(bad.is_empty());
    }
}
