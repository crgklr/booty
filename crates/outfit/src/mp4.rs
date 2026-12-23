//! Finds the pictures in an MP4 file. Reads only what [`crate::still`] and [`crate::play`] need, and trusts nothing the file says about itself.

use std::{
    io::{self, Read, Seek, SeekFrom},
    time::Duration,
};

/// The index of an hour of video is far smaller.
const LARGEST_INDEX: u64 = 32 << 20;
const LARGEST_PICTURE: u32 = 16 << 20;
const MOST_PICTURES: u32 = 1_000_000;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Mp4Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("not a usable video: {0}")]
    Bad(&'static str),
}

type Result<T> = std::result::Result<T, Mp4Error>;

/// The picture part of a video.
#[derive(Debug)]
pub(crate) struct Movie {
    pub width: u32,
    pub height: u32,
    pub length: Duration,
    /// In the order a decoder wants them, which is not quite the order they are shown in.
    pub pictures: Vec<Place>,
    /// Which of them need no other.
    pub keys: Vec<usize>,
    /// What an H.264 decoder has to be given first, as the file has it: `avcC`.
    pub setup: Vec<u8>,
    /// The file says its colors are those of HD video.
    pub says_hd_color: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Place {
    /// When it is shown.
    pub at: Duration,
    offset: u64,
    size: u32,
}

impl Movie {
    pub fn read(file: &mut (impl Read + Seek)) -> Result<Self> {
        let index = index(file)?;
        let mut tracks = Boxes(&index).filter(|b| &b.0 == b"trak");
        let movie = tracks.find_map(|track| match video(track.1, &index) {
            Ok(None) => None,
            Ok(Some(movie)) => Some(Ok(movie)),
            Err(error) => Some(Err(error)),
        });
        movie.ok_or(Mp4Error::Bad("no video in it"))?
    }

    pub fn picture(&self, file: &mut (impl Read + Seek), place: &Place) -> Result<Vec<u8>> {
        file.seek(SeekFrom::Start(place.offset))?;
        let mut data = vec![0; place.size as usize];
        file.read_exact(&mut data)?;
        Ok(data)
    }
}

/// The inside of the `moov` box.
fn index(file: &mut (impl Read + Seek)) -> Result<Vec<u8>> {
    let end = file.seek(SeekFrom::End(0))?;
    let mut at = 0;
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 8];
        file.read_exact(&mut head)?;
        let small = u64::from(u32_at(&head, 0)?);
        let (skip, size) = match small {
            0 => (8, end - at),
            1 => {
                let mut large = [0; 8];
                file.read_exact(&mut large)?;
                (16, u64::from_be_bytes(large))
            }
            size => (8, size),
        };
        if size < skip || size > end - at {
            return Err(Mp4Error::Bad("cut off"));
        }
        if &head[4..] == b"moov" {
            if size > LARGEST_INDEX {
                return Err(Mp4Error::Bad("too large an index"));
            }
            let mut index = vec![0; (size - skip) as usize];
            file.read_exact(&mut index)?;
            return Ok(index);
        }
        at += size;
    }
    Err(Mp4Error::Bad("no index"))
}

/// `None` for a track that is not H.264 video.
fn video(track: &[u8], index: &[u8]) -> Result<Option<Movie>> {
    let media = inside(track, b"mdia")?;
    if inside(media, b"hdlr")?.get(8..12) != Some(b"vide") {
        return Ok(None);
    }
    let (scale, length) = clock(inside(media, b"mdhd")?)?;
    let table = inside(inside(media, b"minf")?, b"stbl")?;
    let kind = inside(table, b"stsd")?.get(8..).ok_or(CUT)?;
    let Some((_, entry)) = Boxes(kind).find(|b| &b.0 == b"avc1" || &b.0 == b"avc3") else { return Ok(None) };
    let extra = entry.get(78..).ok_or(CUT)?;
    let color = inside(extra, b"colr").ok();

    let starts = starts(inside(table, b"stts")?)?;
    let shifts = inside(table, b"ctts").ok().map(shifts).transpose()?.unwrap_or_default();
    let places = places(table)?;
    let skipped = skipped(track, index, scale)?;
    let keys = match inside(table, b"stss").ok() {
        Some(list) => {
            let count = count(list, 4, 8, 4)?;
            (0..count).map(|n| Ok(u32_at(list, 8 + 4 * n)?.wrapping_sub(1) as usize)).collect::<Result<Vec<_>>>()?
        }
        None => (0..places.len()).collect(),
    };
    let pictures: Vec<Place> = places
        .iter()
        .zip(&starts)
        .enumerate()
        .map(|(n, (&(offset, size), &start))| {
            let shift = i64::from(shifts.get(n).copied().unwrap_or(0));
            let at = i64::try_from(start).unwrap_or(i64::MAX).saturating_add(shift).saturating_sub(skipped);
            Place { at: time(at.max(0) as u64, scale), offset, size }
        })
        .collect();
    let keys = keys.into_iter().filter(|&n| n < pictures.len()).collect();
    Ok(Some(Movie {
        width: u32::from(u16_at(entry, 24)?),
        height: u32::from(u16_at(entry, 26)?),
        length: time(length, scale),
        pictures,
        keys,
        setup: inside(extra, b"avcC")?.to_vec(),
        // Its third number is the matrix; 1 is BT.709.
        says_hd_color: color
            .is_some_and(|c| (c.starts_with(b"nclx") || c.starts_with(b"nclc")) && c.get(8..10) == Some(&[0, 1])),
    }))
}

/// When each picture is decoded.
fn starts(table: &[u8]) -> Result<Vec<u64>> {
    let mut all = Vec::new();
    let mut now = 0_u64;
    for n in 0..count(table, 4, 8, 8)? {
        let (pictures, each) = (u32_at(table, 8 + 8 * n)?, u32_at(table, 12 + 8 * n)?);
        if all.len() + pictures as usize > MOST_PICTURES as usize {
            return Err(Mp4Error::Bad("too many pictures"));
        }
        for _ in 0..pictures {
            all.push(now);
            now += u64::from(each);
        }
    }
    Ok(all)
}

/// How much later than that each one is shown.
fn shifts(table: &[u8]) -> Result<Vec<i32>> {
    let mut all = Vec::new();
    for n in 0..count(table, 4, 8, 8)? {
        let pictures = u32_at(table, 8 + 8 * n)? as usize;
        if all.len() + pictures > MOST_PICTURES as usize {
            return Err(Mp4Error::Bad("too many pictures"));
        }
        all.resize(all.len() + pictures, u32_at(table, 12 + 8 * n)? as i32);
    }
    Ok(all)
}

/// Where each picture is in the file, and how long.
fn places(table: &[u8]) -> Result<Vec<(u64, u32)>> {
    let sizes = inside(table, b"stsz")?;
    let (same, pictures) = (u32_at(sizes, 4)?, u32_at(sizes, 8)?);
    if pictures > MOST_PICTURES {
        return Err(Mp4Error::Bad("too many pictures"));
    }
    let chunks: Vec<u64> = match inside(table, b"stco") {
        Ok(list) => {
            (0..count(list, 4, 8, 4)?).map(|n| Ok(u64::from(u32_at(list, 8 + 4 * n)?))).collect::<Result<_>>()?
        }
        Err(_) => {
            let list = inside(table, b"co64")?;
            let half = |at| Ok::<_, Mp4Error>(u64::from(u32_at(list, at)?));
            (0..count(list, 4, 8, 8)?).map(|n| Ok(half(8 + 8 * n)? << 32 | half(12 + 8 * n)?)).collect::<Result<_>>()?
        }
    };
    let runs = inside(table, b"stsc")?;
    let run_count = count(runs, 4, 8, 12)?;
    let (mut all, mut run) = (Vec::new(), 0);
    for (n, &chunk) in chunks.iter().enumerate() {
        while run + 1 < run_count && u32_at(runs, 8 + 12 * (run + 1))? as usize <= n + 1 {
            run += 1;
        }
        let mut offset = chunk;
        for _ in 0..u32_at(runs, 12 + 12 * run)? {
            if all.len() == pictures as usize {
                return Ok(all);
            }
            let size = if same != 0 { same } else { u32_at(sizes, 12 + 4 * all.len())? };
            if size > LARGEST_PICTURE {
                return Err(Mp4Error::Bad("too large a picture"));
            }
            all.push((offset, size));
            offset = offset.saturating_add(u64::from(size));
        }
    }
    Ok(all)
}

/// How much of the start is left out when the video is played, in the track's own time. Negative: it starts late.
fn skipped(track: &[u8], index: &[u8], scale: u32) -> Result<i64> {
    let Ok(list) = inside(track, b"edts").and_then(|edits| inside(edits, b"elst")) else { return Ok(0) };
    let (movie_scale, _) = clock(inside(index, b"mvhd")?)?;
    let long = list.first() == Some(&1);
    let step = if long { 20 } else { 12 };
    let number = |at: usize| -> Result<i64> {
        Ok(if long {
            (i64::from(u32_at(list, at)?) << 32) | i64::from(u32_at(list, at + 4)?)
        } else {
            i64::from(u32_at(list, at)? as i32)
        })
    };
    let mut late = 0_i64;
    for n in 0..count(list, 4, 8, step)? {
        let at = 8 + step * n;
        let start = number(at + step / 2 - 2)?;
        if start >= 0 {
            return Ok(start.saturating_sub(late));
        }
        late = number(at)?.saturating_mul(i64::from(scale)) / i64::from(movie_scale);
    }
    Ok(0)
}

/// Ticks per second, and the length in ticks, of an `mdhd` or `mvhd` box.
fn clock(head: &[u8]) -> Result<(u32, u64)> {
    let (scale, length) = match head.first() {
        Some(1) => (u32_at(head, 20)?, u64::from(u32_at(head, 24)?) << 32 | u64::from(u32_at(head, 28)?)),
        _ => (u32_at(head, 12)?, u64::from(u32_at(head, 16)?)),
    };
    if scale == 0 { Err(Mp4Error::Bad("no clock")) } else { Ok((scale, length)) }
}

fn time(ticks: u64, scale: u32) -> Duration {
    let scale = u64::from(scale);
    Duration::new(ticks / scale, (ticks % scale * 1_000_000_000 / scale) as u32)
}

/// The number of rows a table says it has, if they fit in it.
fn count(table: &[u8], at: usize, from: usize, step: usize) -> Result<usize> {
    let count = u32_at(table, at)? as usize;
    if count > table.len().saturating_sub(from) / step { Err(CUT) } else { Ok(count) }
}

const CUT: Mp4Error = Mp4Error::Bad("cut off");

fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let four = data.get(at..).and_then(|d| d.first_chunk()).ok_or(CUT)?;
    Ok(u32::from_be_bytes(*four))
}

fn u16_at(data: &[u8], at: usize) -> Result<u16> {
    let two = data.get(at..).and_then(|d| d.first_chunk()).ok_or(CUT)?;
    Ok(u16::from_be_bytes(*two))
}

fn inside<'a>(data: &'a [u8], name: &[u8; 4]) -> Result<&'a [u8]> {
    Boxes(data).find(|b| &b.0 == name).map(|b| b.1).ok_or(Mp4Error::Bad("a part is missing"))
}

/// Name and inside of each box in a row. Stops at the first that does not fit.
struct Boxes<'a>(&'a [u8]);

impl<'a> Iterator for Boxes<'a> {
    type Item = ([u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let size = u32_at(self.0, 0).ok()? as usize;
        let name = *self.0.get(4..)?.first_chunk()?;
        let inside = self.0.get(8..size)?;
        self.0 = &self.0[size..];
        Some((name, inside))
    }
}
