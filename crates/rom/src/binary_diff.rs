//! Patch files: finding, reading, checking and applying differences.
//! Ported from arcadeutils 0.1.11 `binary.py` by DragonMinded (public domain).
//!
//! A patch is lines of `offset: old bytes -> new bytes` in hexadecimal. `*`
//! as an old byte means any. Lines starting with `#` are comments, two of
//! which mean something: `# File size:` and `# Description:`.

use std::io::{Read, Seek};

use crate::error::{Error, Result};
use crate::file_bytes::FileBytes;
use crate::text;

/// How many bytes are compared at once.
pub const CHUNK_SIZE: i64 = 1024;

/// One byte to change. `old` is `None` when any byte will do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    pub offset: i128,
    pub old: Option<u8>,
    pub new: u8,
}

/// A thing patches are applied to: plain bytes or a `FileBytes`. Positions
/// before zero count from the end, as they do in the source.
pub trait Patchable: Sized {
    fn length(&self) -> Result<i64>;

    fn chunk(&self, start: i64, stop: i64) -> Result<Vec<u8>>;

    /// The byte at `at`; an error past either end.
    fn byte(&self, at: i128) -> Result<u8>;

    /// The byte a one-byte slice at `at` holds, if it holds one.
    fn peek(&self, at: i128) -> Result<Option<u8>>;

    /// Applies `differences`, which are in order, checking each old byte.
    fn apply(&self, differences: &[Difference]) -> Result<Self>;
}

impl Patchable for Vec<u8> {
    fn length(&self) -> Result<i64> {
        Ok(self.len() as i64)
    }

    fn chunk(&self, start: i64, stop: i64) -> Result<Vec<u8>> {
        Ok(self[start as usize..stop as usize].to_vec())
    }

    fn byte(&self, at: i128) -> Result<u8> {
        let from_start = if at < 0 { at + self.len() as i128 } else { at };
        usize::try_from(from_start).ok().and_then(|at| self.get(at).copied()).ok_or(Error::Index("position"))
    }

    fn peek(&self, at: i128) -> Result<Option<u8>> {
        // The byte before the last-but-one position is `-1..0`, which is empty.
        Ok(if at == -1 { None } else { self.byte(at).ok() })
    }

    fn apply(&self, differences: &[Difference]) -> Result<Self> {
        let mut out = Vec::with_capacity(self.len());
        let mut done: i128 = 0;
        for difference in differences {
            check(self, difference)?;
            if done < difference.offset {
                out.extend_from_slice(between(self, done, Some(difference.offset)));
            }
            out.push(difference.new);
            done = difference.offset + 1;
        }
        out.extend_from_slice(between(self, done, None));
        Ok(out)
    }
}

/// A slice of plain bytes, where a position before zero counts from the end.
fn between(bytes: &[u8], start: i128, stop: Option<i128>) -> &[u8] {
    let length = bytes.len() as i128;
    let place = |at: i128| (if at < 0 { at + length } else { at }).clamp(0, length) as usize;
    let start = place(start);
    &bytes[start..stop.map_or(bytes.len(), place).max(start)]
}

impl<H: Read + Seek> Patchable for FileBytes<H> {
    fn length(&self) -> Result<i64> {
        self.len().map(|length| length as i64)
    }

    fn chunk(&self, start: i64, stop: i64) -> Result<Vec<u8>> {
        self.slice(Some(start), Some(stop), None)
    }

    fn byte(&self, at: i128) -> Result<u8> {
        self.at(narrow(at)?)
    }

    fn peek(&self, at: i128) -> Result<Option<u8>> {
        let at = narrow(at)?;
        Ok(self.slice(Some(at), Some(at + 1), None)?.first().copied())
    }

    fn apply(&self, differences: &[Difference]) -> Result<Self> {
        let mut out = self.clone();
        for difference in differences {
            check(&out, difference)?;
            let at = narrow(difference.offset)?;
            out.set_slice(Some(at), Some(at + 1), None, &[difference.new])?;
        }
        Ok(out)
    }
}

/// An offset already known not to be past the end of a file.
fn narrow(at: i128) -> Result<i64> {
    // Too far before the start is as wrong as just before it.
    Ok(i64::try_from(at).unwrap_or(i64::MIN / 2))
}

/// What is wrong with applying one difference, as the source words it.
fn complaint(data: &impl Patchable, difference: &Difference) -> Result<Option<String>> {
    let Difference { offset, old, .. } = *difference;
    if i128::from(data.length()?) < offset {
        return Ok(Some(format!("Patch offset {} is beyond the end of the binary!", hex(offset))));
    }
    let Some(old) = old else { return Ok(None) };
    if data.peek(offset)? == Some(old) {
        return Ok(None);
    }
    Ok(Some(format!(
        "Patch offset {} expecting {} but found {}!",
        hex(offset),
        hex(old.into()),
        hex(data.byte(offset)?.into())
    )))
}

fn check(data: &impl Patchable, difference: &Difference) -> Result<()> {
    match complaint(data, difference)? {
        Some(message) => Err(Error::Diff(message)),
        None => Ok(()),
    }
}

/// Capital hexadecimal, two digits at least.
fn hex(value: i128) -> String {
    let digits = text::hex(value).to_uppercase();
    if digits.len() == 1 { format!("0{digits}") } else { digits }
}

/// The patch that turns `old` into `new`. They must be the same length.
pub fn diff(old: &impl Patchable, new: &impl Patchable) -> Result<Vec<String>> {
    let length = old.length()?;
    if length != new.length()? {
        return Err(Error::Diff("Cannot diff different-sized binary blobs!".into()));
    }
    // Runs of changed bytes: where each starts, what was there, what is now.
    let mut runs: Vec<(i64, Vec<u8>, Vec<u8>)> = Vec::new();
    let mut at = 0;
    while at < length {
        let stop = length.min(at + CHUNK_SIZE);
        let same = old.chunk(at, stop)? == new.chunk(at, stop)?;
        for offset in if same { stop..stop } else { at..stop } {
            // Byte by byte, as the source does: its long reads can miss changes.
            let (before, after) = (old.byte(offset.into())?, new.byte(offset.into())?);
            if before == after {
                continue;
            }
            match runs.last_mut() {
                Some((start, olds, news)) if *start + olds.len() as i64 == offset => {
                    olds.push(before);
                    news.push(after);
                }
                _ => runs.push((offset, vec![before], vec![after])),
            }
        }
        at = stop;
    }
    if runs.is_empty() {
        return Ok(Vec::new());
    }
    let list = |bytes: &[u8]| {
        let bytes: Vec<String> = bytes.iter().map(|&byte| hex(byte.into())).collect();
        bytes.join(" ")
    };
    let mut lines = vec![format!("# File size: {length}")];
    lines.extend(
        runs.iter().map(|(start, old, new)| format!("{}: {} -> {}", hex((*start).into()), list(old), list(new))),
    );
    Ok(lines)
}

/// What a comment line says under `label`, in small letters.
fn comments<'a, S: AsRef<str>>(patch: &'a [S], label: &'a str) -> impl Iterator<Item = String> + 'a {
    patch.iter().filter_map(move |line| {
        let comment = line.as_ref().strip_prefix('#')?;
        let comment = text::strip(comment).to_lowercase();
        comment.strip_prefix(label).map(|rest| text::strip(rest).to_owned())
    })
}

/// The size of the file a patch is for, if it says.
pub fn size<S: AsRef<str>>(patch: &[S]) -> Result<Option<i128>> {
    match comments(patch, "file size:").next() {
        None => Ok(None),
        Some(size) => match text::int(&size, 10) {
            Ok(size) => Ok(Some(size)),
            Err(error) if error.is_value() => Ok(None),
            Err(error) => Err(error),
        },
    }
}

/// What a patch does, in its author's words but in small letters.
pub fn description<S: AsRef<str>>(patch: &[S]) -> Option<String> {
    comments(patch, "description:").next()
}

/// The bytes a patch changes, in the order written. With `reverse`, the
/// bytes that undo it.
pub fn differences<S: AsRef<str>>(patch: &[S], reverse: bool) -> Result<Vec<Difference>> {
    let mut out = Vec::new();
    for line in patch {
        let line = line.as_ref();
        if line.starts_with('#') {
            continue;
        }
        let unreadable = || Error::Value(format!("cannot read patch line {line:?}"));
        let (start, contents) = line.split_once(':').ok_or_else(unreadable)?;
        let (before, after) = contents.split_once("->").ok_or_else(unreadable)?;
        if after.contains("->") {
            return Err(unreadable());
        }
        let bytes = |side: &str| -> Result<Vec<Option<i128>>> {
            side.split(' ')
                .map(text::strip)
                .filter(|value| !value.is_empty())
                .map(|value| match value {
                    "*" => Ok(None),
                    value => text::int(value, 16).map(Some),
                })
                .collect()
        };
        let (before, after) = (bytes(before)?, bytes(after)?);
        if before.len() != after.len() {
            return Err(Error::Diff(format!("Patch before and after length mismatch at offset {start}!")));
        }
        if before.is_empty() {
            return Err(Error::Diff(format!("Must have at least one byte to change at offset {start}!")));
        }
        let offset = text::int(text::strip(start), 16)?;
        let byte = |value: i128| u8::try_from(value).map_err(|_| Error::Value(format!("{value:#x} is not a byte")));
        for (i, (old, new)) in (0..).zip(before.into_iter().zip(after)) {
            let new =
                new.ok_or_else(|| Error::Diff(format!("Cannot convert a location to a wildcard at offset {start}")))?;
            if old.is_none() && reverse {
                return Err(Error::Diff(format!("Patch offset {start} specifies a wildcard and cannot be reversed!")));
            }
            let (old, new) = (old.map(byte).transpose()?, byte(new)?);
            let (old, new) = match old {
                Some(old) if reverse => (Some(new), old),
                old => (old, new),
            };
            out.push(Difference { offset: offset.checked_add(i).ok_or(Error::Limit("number"))?, old, new });
        }
    }
    Ok(out)
}

pub(crate) fn wrong_size<S: AsRef<str>>(data: &impl Patchable, patch: &[S]) -> Result<Option<String>> {
    let length = data.length()?;
    Ok(size(patch)?
        .filter(|&size| size != i128::from(length))
        .map(|size| format!("Patch is for binary of size {size} but binary is {length} bytes long!")))
}

/// Applies a patch to a copy of `data`.
pub fn patch<D: Patchable, S: AsRef<str>>(
    data: &D,
    patch: &[S],
    reverse: bool,
    ignore_size_differences: bool,
) -> Result<D> {
    if !ignore_size_differences && let Some(message) = wrong_size(data, patch)? {
        return Err(Error::Diff(message));
    }
    let mut differences = differences(patch, reverse)?;
    differences.sort_by_key(|difference| difference.offset);
    data.apply(&differences)
}

/// Why a patch cannot be applied, or `None` when it can be.
pub fn cannot_patch<S: AsRef<str>>(
    data: &impl Patchable,
    patch: &[S],
    reverse: bool,
    ignore_size_differences: bool,
) -> Result<Option<String>> {
    if !ignore_size_differences && let Some(message) = wrong_size(data, patch)? {
        return Ok(Some(message));
    }
    let differences = match differences(patch, reverse) {
        Ok(differences) => differences,
        Err(Error::Diff(message)) => return Ok(Some(message)),
        Err(error) => return Err(error),
    };
    for difference in &differences {
        if let Some(message) = complaint(data, difference)? {
            return Ok(Some(message));
        }
    }
    Ok(None)
}

/// How long a file must be for a patch to fit.
pub fn needed_amount<S: AsRef<str>>(patch: &[S]) -> Result<i128> {
    Ok(differences(patch, false)?.iter().map(|difference| difference.offset + 1).max().unwrap_or(0))
}
