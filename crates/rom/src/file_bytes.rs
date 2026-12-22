//! A file with changes laid over it, read as if it were already changed.
//! Ported from arcadeutils 0.1.11 `filebytes.py` by DragonMinded (public domain).
//!
//! `slice` answers exactly as the source does, including two slips of its own
//! (see parity/rom/deviations.md). `read_at` has neither, and is what gets sent.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::changes::Changes;
use crate::error::{Error, Result};

/// A place changes can be written out to.
pub trait Storage: Read + Write + Seek {
    fn truncate(&mut self, size: u64) -> io::Result<()>;
}

impl Storage for File {
    fn truncate(&mut self, size: u64) -> io::Result<()> {
        self.set_len(size)
    }
}

impl Storage for Cursor<Vec<u8>> {
    fn truncate(&mut self, size: u64) -> io::Result<()> {
        // A cursor cannot hold more than memory does, so a larger size is no cut.
        self.get_mut().truncate(usize::try_from(size).unwrap_or(usize::MAX));
        Ok(())
    }
}

/// How much of the file still counts, and how long the image is.
#[derive(Clone, Copy, Debug, Default)]
struct Lengths {
    /// Bytes of the file that have not been cut off.
    file: i64,
    /// The file's own length.
    original: i64,
    /// The length of the image.
    image: i64,
}

/// What every clone of one image has in common.
struct Shared<H> {
    handle: H,
    /// The last few kilobytes read, and where they start. A search for settings reads a few bytes at every place.
    near: (i64, Vec<u8>),
    /// Which 32 KB blocks hold changes. The source shares this between
    /// clones, so one clone can rebuild it without another's changes.
    blocks: BTreeSet<i64>,
    /// Counts the times changes were written back to the file.
    writes: u64,
    /// The lengths left by the last write.
    written: Lengths,
}

pub struct FileBytes<H> {
    shared: Arc<Mutex<Shared<H>>>,
    changes: Changes,
    lengths: Lengths,
    lowest: Option<i64>,
    highest: Option<i64>,
    /// `Shared::writes` when this image was made or last wrote. Once they
    /// differ, the file changed underneath this image.
    seen: u64,
}

pub const BLOCK: i64 = 0x8000;

/// Reads up to this long are kept in memory with what is around them.
const SHORT: i64 = 512;
const NEAR: i64 = 0x2000;

impl<H: Read + Seek> Shared<H> {
    fn read_file(&mut self, start: i64, length: i64) -> Result<Vec<u8>> {
        let start = u64::try_from(start)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "position before the file"))?;
        self.handle.seek(SeekFrom::Start(start))?;
        let mut out = Vec::new();
        self.handle.by_ref().take(u64::try_from(length).unwrap_or(0)).read_to_end(&mut out)?;
        Ok(out)
    }

    /// The file's own bytes, fewer where it ends.
    fn read_up_to(&mut self, start: i64, length: i64) -> Result<Vec<u8>> {
        if !(1..=SHORT).contains(&length) || start < 0 {
            return self.read_file(start, length);
        }
        let held = |(from, bytes): &(i64, Vec<u8>)| *from <= start && start + length <= from + bytes.len() as i64;
        if !held(&self.near) {
            self.near = (start, self.read_file(start, NEAR)?);
        }
        let bytes = &self.near.1[(start - self.near.0) as usize..];
        Ok(bytes[..bytes.len().min(length as usize)].to_vec())
    }
}

impl<H: Read + Seek> FileBytes<H> {
    pub fn new(mut handle: H) -> Result<Self> {
        let length = i64::try_from(handle.seek(SeekFrom::End(0))?).map_err(|_| Error::Limit("game file"))?;
        let lengths = Lengths { file: length, original: length, image: length };
        Ok(FileBytes {
            shared: Arc::new(Mutex::new(Shared {
                handle,
                near: Default::default(),
                blocks: BTreeSet::new(),
                writes: 0,
                written: lengths,
            })),
            changes: Changes::default(),
            lengths,
            lowest: None,
            highest: None,
            seen: 0,
        })
    }

    fn shared(&self) -> MutexGuard<'_, Shared<H>> {
        // Nothing is left half done when a reader panics: each read seeks first.
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The shared part, unless the file changed underneath this image.
    fn fresh(&self) -> Result<MutexGuard<'_, Shared<H>>> {
        let shared = self.shared();
        if shared.writes == self.seen { Ok(shared) } else { Err(Error::Stale) }
    }

    fn check_fresh(&self) -> Result<()> {
        self.fresh().map(drop)
    }

    /// Works on the file itself.
    pub fn with_handle<T>(&self, work: impl FnOnce(&mut H) -> T) -> T {
        let mut shared = self.shared();
        shared.near = Default::default();
        work(&mut shared.handle)
    }

    pub fn len(&self) -> Result<u64> {
        self.check_fresh()?;
        Ok(self.lengths.image as u64)
    }

    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.len()? == 0)
    }

    /// Finds the first place `needle` occurs, beginning at or after `start`
    /// and ending by `end`.
    pub fn search(&self, needle: &[u8], start: Option<i64>, end: Option<i64>) -> Result<Option<i64>> {
        let image = {
            let shared = self.shared();
            if shared.writes == self.seen { self.lengths.image } else { shared.written.image }
        };
        let size = needle.len() as i64;
        let first = start.unwrap_or(0);
        if size > image || first < 0 || first > image - (size - 1) {
            return Ok(None);
        }
        let last = end.unwrap_or(image).saturating_sub(size - 1);
        if last <= first {
            return Ok(None);
        }

        // Read as the source reads, in the same pieces: `slice` depends on it.
        let piece = (size * 2).max(BLOCK);
        if let Some(at) = self.near_match(needle, first, last, piece * 3)? {
            return Ok(Some(at));
        }
        let mut held_from = first;
        let mut held = self.slice(Some(first), Some(first + piece * 3), None)?;
        for at in first..last {
            let held_to = held_from + held.len() as i64;
            if at + size > held_to {
                let more = self.slice(Some(held_to), Some(held_to + piece), None)?;
                if more.is_empty() {
                    return Ok(None);
                }
                held.extend_from_slice(&more);
                if held.len() as i64 >= 3 * piece {
                    held.drain(..piece as usize);
                    held_from += piece;
                }
            }
            // Short only if the file shrank while it was open.
            if held.get((at - held_from) as usize..).is_some_and(|rest| rest.starts_with(needle)) {
                return Ok(Some(at));
            }
        }
        Ok(None)
    }

    /// Looks through the first piece of a search a little at a time. A file that repeats what is searched for would
    /// otherwise have all of the piece read again for every place.
    fn near_match(&self, needle: &[u8], first: i64, last: i64, piece: i64) -> Result<Option<i64>> {
        if needle.is_empty() {
            return Ok(None);
        }
        let mut shared = self.fresh()?;
        let stop = (first + piece).min(self.lengths.image);
        // Whether changes are seen is decided for the whole piece.
        let changed = self.notices_changes(&mut shared.blocks, first, stop, 1);
        let mut reach = needle.len() as i64 * 8;
        while reach < stop - first {
            let held = self.view(&mut shared, first, first + reach, changed)?;
            let found = held.windows(needle.len()).take((last - first) as usize).position(|window| window == needle);
            if found.is_some() {
                return Ok(found.map(|at| first + at as i64));
            }
            reach *= 8;
        }
        Ok(None)
    }

    /// Finds the first place from `start` up to `last` whose `size` bytes are what `fits` looks for, reading each part
    /// of the file once: `Ok` with the place, or `Err` with where to go on with [`FileBytes::search`]. That is `start`
    /// itself when there are changes around, because then only `search` knows what the source would see.
    pub(crate) fn scan_file(
        &self,
        start: i64,
        last: i64,
        size: i64,
        fits: impl Fn(&[u8]) -> bool,
    ) -> Result<std::result::Result<i64, i64>> {
        let mut shared = self.fresh()?;
        let last = last.min(self.lengths.file - size);
        if start < 0 || start > last || self.changes.any(start, last + size) {
            return Ok(Err(start));
        }
        let mut from = start;
        while from <= last {
            let bytes = shared.read_file(from, (last + size - from).min(2 * BLOCK))?;
            if let Some(at) = bytes.windows(size as usize).position(&fits) {
                return Ok(Ok(from + at as i64));
            }
            let places = bytes.len() as i64 - size + 1;
            if places <= 0 {
                break; // the file shrank while it was open
            }
            from += places;
        }
        Ok(Err(from))
    }

    pub fn append(&mut self, bytes: &[u8]) -> Result<()> {
        self.check_fresh()?;
        let from = self.lengths.image;
        self.changes.set(from, bytes)?;
        let to = from + bytes.len() as i64;
        self.touch(from, to + 1);
        self.shared().blocks.clear();
        self.lengths.image = to;
        Ok(())
    }

    /// This image followed by `bytes`.
    pub fn plus(&self, bytes: &[u8]) -> Result<Self> {
        self.check_fresh()?;
        let mut longer = self.clone();
        longer.append(bytes)?;
        Ok(longer)
    }

    pub fn truncate(&mut self, size: i64) -> Result<()> {
        self.check_fresh()?;
        if size < 0 {
            return Err(Error::Unsupported);
        }
        if size >= self.lengths.image {
            return Ok(());
        }
        self.lengths.file = self.lengths.file.min(size);
        if self.changes.truncate(size) {
            self.shared().blocks.clear();
        }
        self.lengths.image = size;
        Ok(())
    }

    fn touch(&mut self, lowest: i64, highest: i64) {
        self.lowest = Some(self.lowest.map_or(lowest, |old| old.min(lowest)));
        self.highest = Some(self.highest.map_or(highest, |old| old.max(highest)));
    }

    /// Start, stop and step, with positions counted from the end resolved.
    fn bounds(&self, start: Option<i64>, stop: Option<i64>, step: Option<i64>) -> Result<(i64, i64, i64)> {
        let image = self.lengths.image;
        let step = step.unwrap_or(1);
        let from_end = |at: i64| if at < 0 { image + at } else { at };
        let start = start.map_or(if step > 0 { 0 } else { image - 1 }, from_end);
        let stop = stop.map_or(if step > 0 { image } else { -1 }, from_end);
        if start < 0 {
            return Err(Error::logic("Logic error!"));
        }
        Ok((start.min(image), stop.min(image), step))
    }

    pub fn at(&self, index: i64) -> Result<u8> {
        let mut shared = self.fresh()?;
        let index = self.index(index)?;
        if let Some(byte) = self.changes.get(index) {
            return Ok(byte);
        }
        if index >= self.lengths.file {
            return Err(Error::logic(FELL_THROUGH));
        }
        shared.read_up_to(index, 1)?.first().copied().ok_or(Error::Index("FileBytes index"))
    }

    fn index(&self, index: i64) -> Result<i64> {
        let index = if index < 0 { self.lengths.image + index } else { index };
        if index >= self.lengths.image {
            return Err(Error::Index("FileBytes index"));
        }
        Ok(index)
    }

    /// Whether the source notices a change between `start` and `stop`. It
    /// decides from an index of 32 KB blocks, and never looks up the last
    /// block of a range that starts in an earlier one.
    fn notices_changes(&self, blocks: &mut BTreeSet<i64>, start: i64, stop: i64, step: i64) -> bool {
        if start >= self.lengths.file && stop >= self.lengths.file {
            return true;
        }
        match (self.lowest, self.highest) {
            (Some(lowest), Some(highest))
                if !(start < lowest && stop < lowest) && !(start > highest && stop > highest) => {}
            _ => return false,
        }
        if blocks.is_empty() {
            for (at, run) in self.changes.runs() {
                let last = at + run.len() as i64 - 1;
                blocks.extend(at.div_euclid(BLOCK)..=last.div_euclid(BLOCK));
            }
            // The source starts out taking block -1, just before the file, as
            // already listed.
            if blocks.first() == Some(&-1) {
                blocks.pop_first();
            }
        }
        let (from, to) = if start > stop { (stop + 1, start + 1) } else { (start, stop) };
        let (from, to) = (from.div_euclid(BLOCK), to.div_euclid(BLOCK));
        let to = if to == from { to + 1 } else { to };
        if blocks.range(from..to).next().is_none() {
            return false;
        }
        match step {
            1 => self.changes.any(start, stop),
            -1 => self.changes.any(stop + 1, start + 1),
            _ => steps(start, stop, step).any(|at| self.changes.get(at).is_some()),
        }
    }

    /// The bytes from `start` up to `stop`, every `step`th one. Negative
    /// positions count from the end, and positions past the end are cut.
    pub fn slice(&self, start: Option<i64>, stop: Option<i64>, step: Option<i64>) -> Result<Vec<u8>> {
        let mut shared = self.fresh()?;
        let shared = &mut *shared;
        let (start, stop, step) = self.bounds(start, stop, step)?;
        if start == stop || (start > stop && step > 0) || (start < stop && step < 0) {
            return Ok(Vec::new());
        }
        if step == 0 {
            return Err(Error::Value("a step of zero".into()));
        }
        let changed = self.notices_changes(&mut shared.blocks, start, stop, step);
        if step.abs() == 1 {
            let (from, to) = if step == 1 { (start, stop) } else { (stop + 1, start + 1) };
            let mut out = self.view(shared, from, to, changed)?;
            if step == -1 {
                out.reverse();
            }
            return Ok(out);
        }
        let mut out = Vec::new();
        for at in steps(start, stop, step) {
            if let Some(byte) = self.changes.get(at) {
                out.push(byte);
            } else if at >= self.lengths.file {
                return Err(Error::logic(FELL_THROUGH));
            } else {
                out.extend(shared.read_up_to(at, 1)?);
            }
        }
        Ok(out)
    }

    /// The bytes from `from` up to `to`, with the changes laid over them or without.
    fn view(&self, shared: &mut Shared<H>, from: i64, to: i64, changed: bool) -> Result<Vec<u8>> {
        let mut out =
            if changed && from >= self.lengths.file { Vec::new() } else { shared.read_up_to(from, to - from)? };
        if changed {
            out.resize((to - from) as usize, 0);
            self.changes.lay_over(from, &mut out);
        }
        Ok(out)
    }

    pub fn set_at(&mut self, index: i64, value: u8) -> Result<()> {
        self.check_fresh()?;
        let index = self.index(index)?;
        self.changes.set(index, &[value])?;
        self.touch(index, index + 1);
        self.shared().blocks.clear();
        Ok(())
    }

    /// Replaces the bytes a slice names. The length must match.
    pub fn set_slice(&mut self, start: Option<i64>, stop: Option<i64>, step: Option<i64>, bytes: &[u8]) -> Result<()> {
        self.check_fresh()?;
        let (start, stop, step) = self.bounds(start, stop, step)?;
        if step == 0 {
            return Err(if start == stop && !bytes.is_empty() {
                Error::Resize
            } else {
                Error::Value("a step of zero".into())
            });
        }
        let count = if (start < stop) == (step > 0) && start != stop {
            start.abs_diff(stop).div_ceil(step.unsigned_abs())
        } else {
            0
        };
        if count != bytes.len() as u64 {
            return Err(Error::Resize);
        }
        if count == 0 {
            return Err(Error::EmptyAssignment);
        }
        if step == 1 {
            self.changes.set(start, bytes)?;
        } else {
            for (at, &byte) in steps(start, stop, step).zip(bytes) {
                self.changes.set(at, &[byte])?;
            }
        }
        let last = start + step * (count as i64 - 1);
        self.touch(start.min(last), start.max(last) + 1);
        self.shared().blocks.clear();
        Ok(())
    }

    /// Fills `out` from `at` onward and says how many bytes there were.
    /// Always right, whichever blocks the changes are in.
    pub fn read_at(&self, at: u64, out: &mut [u8]) -> Result<usize> {
        let mut shared = self.fresh()?;
        let image = self.lengths.image as u64;
        let count = (out.len() as u64).min(image.saturating_sub(at)) as usize;
        if count == 0 {
            return Ok(0);
        }
        let out = &mut out[..count];
        // `at` is now below the image's length, which is an i64.
        let at = at as i64;
        let from_file = (self.lengths.file - at).clamp(0, count as i64) as usize;
        if from_file > 0 {
            shared.handle.seek(SeekFrom::Start(at as u64))?;
            shared.handle.read_exact(&mut out[..from_file])?;
        }
        out[from_file..].fill(0);
        self.changes.lay_over(at, out);
        Ok(count)
    }

    fn write_runs(&self, to: &mut (impl Write + Seek)) -> Result<()> {
        for (at, run) in self.changes.runs() {
            let at = u64::try_from(at)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "position before the file"))?;
            to.seek(SeekFrom::Start(at))?;
            to.write_all(run)?;
        }
        Ok(())
    }

    /// Writes the changed image to another file. `new_file` is not emptied
    /// first.
    pub fn write_to(&self, new_file: &mut impl Storage) -> Result<()> {
        let mut shared = self.fresh()?;
        shared.handle.seek(SeekFrom::Start(0))?;
        new_file.seek(SeekFrom::Start(0))?;
        io::copy(&mut shared.handle, new_file)?;
        if self.lengths.file < self.lengths.original {
            new_file.truncate(self.lengths.file as u64)?;
        }
        self.write_runs(new_file)?;
        new_file.flush()?;
        Ok(())
    }
}

impl<H: Storage> FileBytes<H> {
    /// Writes the changes back into the file itself. Every other clone stops
    /// working, because what it was laid over is gone. Booty never does this
    /// to a game file: it opens them for reading only.
    pub fn write_back(&mut self) -> Result<()> {
        {
            let mut shared = self.fresh()?;
            if self.lengths.file < self.lengths.original {
                shared.handle.truncate(self.lengths.file as u64)?;
            }
        }
        if self.lengths.file < self.lengths.original {
            self.lengths.original = self.lengths.file;
        }
        if self.lengths.file > self.lengths.original {
            return Err(Error::logic("Logic error, somehow resized file bigger than it started?"));
        }
        {
            let mut shared = self.shared();
            shared.near = Default::default();
            self.write_runs(&mut shared.handle)?;
            shared.handle.flush()?;
            shared.blocks.clear();
        }
        self.changes.clear();
        self.lowest = None;
        self.highest = None;
        self.lengths.file = self.lengths.image;
        let mut shared = self.shared();
        shared.writes += 1;
        shared.written = self.lengths;
        let writes = shared.writes;
        drop(shared);
        self.seen = writes;
        Ok(())
    }
}

const FELL_THROUGH: &str = "Logic error, should never fall through to loading file bytes in area enlarged by patches!";

fn steps(start: i64, stop: i64, step: i64) -> impl Iterator<Item = i64> {
    std::iter::successors(Some(start), move |at| at.checked_add(step))
        .take_while(move |&at| if step > 0 { at < stop } else { at > stop })
}

/// A second image over the same file, changed separately from then on. A
/// clone of an image the file changed underneath starts afresh.
impl<H> Clone for FileBytes<H> {
    fn clone(&self) -> Self {
        let shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let stale = shared.writes != self.seen;
        FileBytes {
            shared: Arc::clone(&self.shared),
            changes: if stale { Changes::default() } else { self.changes.clone() },
            lengths: if stale { shared.written } else { self.lengths },
            lowest: self.lowest.filter(|_| !stale),
            highest: self.highest.filter(|_| !stale),
            seen: shared.writes,
        }
    }
}
