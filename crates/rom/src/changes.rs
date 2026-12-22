//! Bytes laid over a file, kept as runs so that a megabyte of changes costs
//! a megabyte.

use std::collections::BTreeMap;

use crate::error::{Error, Result};

/// The most changed bytes one image may carry. Settings, SRAM and patches
/// need well under one megabyte; only a damaged or hostile file asks for more.
pub const MAX_CHANGED: usize = 16 * 1024 * 1024;

/// Changed bytes by position. Runs never touch or overlap.
#[derive(Clone, Debug, Default)]
pub(crate) struct Changes {
    runs: BTreeMap<i64, Vec<u8>>,
    total: usize,
}

impl Changes {
    pub fn runs(&self) -> impl Iterator<Item = (i64, &[u8])> {
        self.runs.iter().map(|(&at, bytes)| (at, bytes.as_slice()))
    }

    pub fn clear(&mut self) {
        self.runs.clear();
        self.total = 0;
    }

    pub fn get(&self, at: i64) -> Option<u8> {
        let (&start, bytes) = self.runs.range(..=at).next_back()?;
        bytes.get(usize::try_from(at - start).ok()?).copied()
    }

    /// Whether anything from `start` up to `end` is changed.
    pub fn any(&self, start: i64, end: i64) -> bool {
        start < end && self.runs.range(..end).next_back().is_some_and(|(&at, bytes)| at + bytes.len() as i64 > start)
    }

    pub fn set(&mut self, at: i64, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.total + bytes.len() > MAX_CHANGED {
            return Err(Error::Limit("changes to the game"));
        }
        let end = at + bytes.len() as i64;
        // The run this one lands in or continues, if any.
        let touching = self
            .runs
            .range(..=at)
            .next_back()
            .filter(|(start, run)| *start + run.len() as i64 >= at)
            .map(|(&start, _)| start);
        let (start, mut run) = match touching {
            Some(start) => (start, self.runs.remove(&start).unwrap_or_default()),
            None => (at, Vec::new()),
        };
        self.total -= run.len();
        let from = (at - start) as usize;
        let overlap = bytes.len().min(run.len() - from);
        run[from..from + overlap].copy_from_slice(&bytes[..overlap]);
        run.extend_from_slice(&bytes[overlap..]);
        // Swallow the runs this one now reaches.
        while let Some((&next, _)) = self.runs.range(start..=end).next() {
            let other = self.runs.remove(&next).unwrap_or_default();
            self.total -= other.len();
            let covered = (start + run.len() as i64 - next) as usize;
            if covered < other.len() {
                run.extend_from_slice(&other[covered..]);
            }
        }
        self.total += run.len();
        self.runs.insert(start, run);
        Ok(())
    }

    /// Forgets every change at or after `size`. Says whether there were any.
    pub fn truncate(&mut self, size: i64) -> bool {
        let dropped = self.runs.split_off(&size);
        let mut any = !dropped.is_empty();
        self.total -= dropped.values().map(Vec::len).sum::<usize>();
        if let Some((&start, run)) = self.runs.iter_mut().next_back() {
            let keep = (size - start) as usize;
            if run.len() > keep {
                self.total -= run.len() - keep;
                run.truncate(keep);
                any = true;
            }
        }
        any
    }

    /// Lays the changes over `bytes`, which were read from `start`.
    pub fn lay_over(&self, start: i64, bytes: &mut [u8]) {
        let end = start + bytes.len() as i64;
        for (&at, run) in self.runs.range(..end).rev() {
            let run_end = at + run.len() as i64;
            if run_end <= start {
                break;
            }
            let from = at.max(start);
            let to = run_end.min(end);
            bytes[(from - start) as usize..(to - start) as usize]
                .copy_from_slice(&run[(from - at) as usize..(to - at) as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The runs must always say the same as one entry per byte would.
    #[test]
    fn runs_match_a_plain_map() {
        let mut state = 1u32;
        let mut next = |limit: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 16) % limit
        };
        let mut changes = Changes::default();
        let mut plain = BTreeMap::new();
        for _ in 0..5000 {
            let at = i64::from(next(200));
            if next(20) == 0 {
                let any = plain.range(at..).next().is_some();
                plain.split_off(&at);
                assert_eq!(changes.truncate(at), any);
            } else {
                let bytes: Vec<u8> = (0..next(12)).map(|_| next(256) as u8).collect();
                changes.set(at, &bytes).unwrap();
                plain.extend((at..).zip(bytes));
            }
            assert_eq!(changes.total, plain.len());
            for at in 0..215 {
                assert_eq!(changes.get(at), plain.get(&at).copied());
                assert_eq!(changes.any(at, at + 7), plain.range(at..at + 7).next().is_some());
            }
            let mut laid = [0xEE; 60];
            changes.lay_over(90, &mut laid);
            for (at, byte) in (90..).zip(laid) {
                assert_eq!(byte, plain.get(&at).copied().unwrap_or(0xEE));
            }
            let ends: Vec<i64> = changes.runs().map(|(at, b)| at + b.len() as i64).collect();
            assert!(changes.runs().skip(1).zip(ends).all(|((at, _), end)| at > end));
        }
    }

    #[test]
    fn a_flood_of_changes_is_refused() {
        let mut changes = Changes::default();
        changes.set(0, &vec![0; MAX_CHANGED]).unwrap();
        assert!(matches!(changes.set(0, &[1]), Err(Error::Limit(_))));
    }
}
