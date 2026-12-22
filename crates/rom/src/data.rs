//! What the patchers need from a game image. The source takes either plain
//! bytes or a `FileBytes`, and the two differ in small ways; each difference
//! is here and nowhere else.

use std::io::{Read, Seek};

use crate::error::{Error, Result};
use crate::file_bytes::FileBytes;

pub trait RomData: Clone {
    fn size(&self) -> Result<i64>;

    /// The bytes from `start` up to `stop`, cut where the image ends.
    fn part(&self, start: i64, stop: i64) -> Result<Vec<u8>>;

    fn append(&mut self, bytes: &[u8]) -> Result<()>;

    /// Cuts the image off at `size`.
    fn cut(&mut self, size: i64) -> Result<()>;

    /// Puts `bytes` at `at` in place of as many bytes.
    fn overwrite(&mut self, at: i64, bytes: &[u8]) -> Result<()>;

    /// Finds `needle` between `start` and `end`.
    fn find(&self, needle: &[u8], start: i64, end: i64) -> Result<Option<i64>>;

    /// The next place between `start` and `end` a trojan's settings might be.
    fn find_marker(&self, start: i64, end: i64) -> Result<Option<i64>>;

    /// Finds room for `count` bytes, left filled with `filler`.
    fn find_room(&self, filler: u8, count: usize) -> Result<Option<i64>>;
}

/// Four of these open a trojan's settings.
const MARKER: [u8; 4] = [0xEE; 4];

fn clamp(at: i64, length: usize) -> usize {
    usize::try_from(at.max(0)).unwrap_or(usize::MAX).min(length)
}

/// Where Python cuts bytes for a slice: a place before zero counts from the end.
fn cut_at(at: i64, length: usize) -> usize {
    clamp(if at < 0 { at.saturating_add(length as i64) } else { at }, length)
}

fn window(bytes: &[u8], start: i64, stop: i64) -> &[u8] {
    let start = cut_at(start, bytes.len());
    &bytes[start..cut_at(stop, bytes.len()).max(start)]
}

impl RomData for Vec<u8> {
    fn size(&self) -> Result<i64> {
        Ok(self.len() as i64)
    }

    fn part(&self, start: i64, stop: i64) -> Result<Vec<u8>> {
        Ok(window(self, start, stop).to_vec())
    }

    fn append(&mut self, bytes: &[u8]) -> Result<()> {
        self.extend_from_slice(bytes);
        Ok(())
    }

    fn cut(&mut self, size: i64) -> Result<()> {
        self.truncate(clamp(size, usize::MAX));
        Ok(())
    }

    /// Past the end, the bytes land on the end and the image grows. When they begin before zero and end at or after
    /// it, what follows them starts earlier than they do, and the image grows as well.
    fn overwrite(&mut self, at: i64, bytes: &[u8]) -> Result<()> {
        let start = cut_at(at, self.len());
        let stop = cut_at(at.saturating_add(bytes.len() as i64), self.len());
        if start <= stop {
            self.splice(start..stop, bytes.iter().copied());
        } else {
            let rest = self[stop..].to_vec();
            self.truncate(start);
            self.extend_from_slice(bytes);
            self.extend(rest);
        }
        Ok(())
    }

    fn find(&self, needle: &[u8], start: i64, end: i64) -> Result<Option<i64>> {
        if needle.is_empty() {
            return Ok((start < end + 1).then_some(start));
        }
        Ok(window(self, start, end)
            .windows(needle.len())
            .position(|window| window == needle)
            .map(|at| start + at as i64))
    }

    fn find_marker(&self, start: i64, end: i64) -> Result<Option<i64>> {
        let end = end - 27;
        let found = (start..end.min(self.len() as i64)).find(|&at| MARKER.starts_with(window(self, at, at + 4)));
        // Beyond the image there is nothing to say no, and the source takes
        // that for a match.
        Ok(found.or_else(|| {
            let past = start.max(self.len() as i64);
            (past < end).then_some(past)
        }))
    }

    fn find_room(&self, filler: u8, count: usize) -> Result<Option<i64>> {
        if count == 0 {
            return Ok(Some(0));
        }
        Ok(self.windows(count).position(|window| window.iter().all(|&byte| byte == filler)).map(|at| at as i64))
    }
}

impl<H: Read + Seek> RomData for FileBytes<H> {
    fn size(&self) -> Result<i64> {
        self.len().map(|length| length as i64)
    }

    fn part(&self, start: i64, stop: i64) -> Result<Vec<u8>> {
        self.slice(Some(start), Some(stop), None)
    }

    fn append(&mut self, bytes: &[u8]) -> Result<()> {
        FileBytes::append(self, bytes)
    }

    fn cut(&mut self, size: i64) -> Result<()> {
        self.truncate(size)
    }

    fn overwrite(&mut self, at: i64, bytes: &[u8]) -> Result<()> {
        self.set_slice(Some(at), Some(at + bytes.len() as i64), None, bytes)
    }

    fn find(&self, needle: &[u8], start: i64, end: i64) -> Result<Option<i64>> {
        self.search(needle, Some(start), Some(end))
    }

    fn find_marker(&self, start: i64, end: i64) -> Result<Option<i64>> {
        if start >= end {
            return Ok(None);
        }
        // Where nothing is changed, places that look right at first and cannot be settings are passed over here.
        let may_be =
            |bytes: &[u8]| bytes.starts_with(&MARKER) && bytes.ends_with(&MARKER) && matches!(bytes[16], 0 | 1 | 0xDD);
        match self.scan_file(start, end - MARKER.len() as i64, 28, may_be)? {
            Ok(at) => Ok(Some(at)),
            Err(start) => self.search(&MARKER, Some(start), Some(end)),
        }
    }

    /// The source means to look for `count` bytes of `filler`, but looks for
    /// `filler` times as many zeros.
    fn find_room(&self, filler: u8, count: usize) -> Result<Option<i64>> {
        let zeros = usize::from(filler).checked_mul(count).ok_or(Error::Limit("search"))?;
        self.search(&vec![0; zeros], None, None)
    }
}
