//! Writes an image to an open drive and reads it all back. Knows nothing of whose drive it is: that is checked before.
//!
//! The first 4 MiB, which hold the table of sections, are emptied first and written last, after everything else has been
//! checked. So whatever happens on the way, the SD card is either finished or plainly empty, never half of each.

use crate::{
    Problem, Sha256, Stage,
    grow::{Change, apply},
};
use sha2::Digest;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
};

/// Drives are written past the system's memory, which wants whole blocks from whole-block addresses.
const BLOCK: usize = 4096;
const CHUNK: usize = 4 << 20;

pub(crate) trait Disk: Read + Write + Seek {
    /// Everything written so far is on the drive when this returns.
    fn sync(&mut self) -> io::Result<()>;
}

impl Disk for File {
    fn sync(&mut self) -> io::Result<()> {
        match self.sync_all() {
            // A Mac has no such call for a drive opened this way, and holds nothing back there.
            Err(e) if cfg!(target_os = "macos") && e.raw_os_error() == Some(25) => Ok(()),
            done => done,
        }
    }
}

/// What to write, uncompressed.
pub(crate) struct Image<'a> {
    pub from: &'a mut dyn Read,
    pub size: u64,
    /// Of `from` as it comes, before the changes.
    pub sha256: Sha256,
    /// Made on the way, so what is read back must have them.
    pub changes: &'a [Change],
}

pub(crate) enum Failure {
    /// The drive's. What it means depends on whether the SD card is still there.
    Drive(io::Error),
    Other(Problem),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Drive(error)
    }
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self::Other(problem)
    }
}

/// `room` is the size of the drive.
pub(crate) fn write(
    disk: &mut impl Disk,
    room: u64,
    image: Image,
    report: &mut dyn FnMut(Stage, u64, u64) -> Result<(), Problem>,
) -> Result<(), Failure> {
    let size = image.size;
    if room < size.next_multiple_of(CHUNK as u64) {
        return Err(Problem::TooSmall { need: size, have: room }.into());
    }
    report(Stage::Writing, 0, size)?;
    let mut buffer = Buffer::new();
    put(disk, 0, buffer.chunk())?;
    let marks = marks(size, room);
    for &at in &marks {
        buffer.chunk()[..BLOCK].copy_from_slice(&mark(at));
        put(disk, at, &buffer.chunk()[..BLOCK])?;
    }
    disk.sync()?;

    let (mut whole, mut rest) = (sha2::Sha256::new(), sha2::Sha256::new());
    let mut first = fill(image.from, buffer.chunk(), size)?.to_vec();
    whole.update(&first);
    apply(image.changes, 0, &mut first);
    let mut done = first.len() as u64;
    while done < size {
        let chunk = fill(image.from, buffer.chunk(), size - done)?;
        whole.update(&*chunk);
        apply(image.changes, done, chunk);
        rest.update(&*chunk);
        let length = chunk.len();
        put(disk, done, buffer.blocks(length))?;
        done += length as u64;
        report(Stage::Writing, done, size)?;
    }
    if Sha256(whole.finalize().into()) != image.sha256 {
        return Err(Problem::FileDamaged.into());
    }
    disk.sync()?;

    let mut back = sha2::Sha256::new();
    let mut done = first.len() as u64;
    report(Stage::CheckingCard, 0, size)?;
    while done < size {
        let length = (size - done).min(CHUNK as u64) as usize;
        get(disk, done, buffer.blocks(length))?;
        back.update(&buffer.chunk()[..length]);
        done += length as u64;
        // The first part is still to come.
        report(Stage::CheckingCard, done - first.len() as u64, size)?;
    }
    let mut good = back.finalize() == rest.finalize();
    for &at in &marks {
        get(disk, at, &mut buffer.chunk()[..BLOCK])?;
        good &= buffer.chunk()[..BLOCK] == mark(at);
    }
    if !good {
        return Err(Problem::BadCard.into());
    }

    buffer.chunk()[..first.len()].copy_from_slice(&first);
    put(disk, 0, buffer.blocks(first.len()))?;
    disk.sync()?;
    get(disk, 0, buffer.blocks(first.len()))?;
    if buffer.chunk()[..first.len()] != first {
        // It must not look finished.
        buffer.chunk().fill(0);
        put(disk, 0, buffer.chunk())?;
        disk.sync()?;
        return Err(Problem::BadCard.into());
    }
    report(Stage::CheckingCard, size, size)?;
    Ok(())
}

/// Places beyond the image, up to the very end, that are written before it and must still be right after it. An SD card
/// sold as bigger than it is drops the top digits of an address, so the ones at a half, a quarter and so on land in the
/// image's second chunk, which is written over them.
fn marks(size: u64, room: u64) -> Vec<u64> {
    let (block, chunk) = (BLOCK as u64, CHUNK as u64);
    let halves = (1..64).map(|half| (room >> half).next_multiple_of(block) + chunk);
    let mut marks: Vec<_> = halves.chain([(room / block - 1) * block]).collect();
    marks.retain(|&at| at >= size.next_multiple_of(chunk) && at + block <= room);
    marks
}

fn mark(at: u64) -> [u8; BLOCK] {
    let mut block = [0; BLOCK];
    let text = format!("Booty checked that this SD card is as big as it says: byte {at}\n");
    for part in block.chunks_mut(text.len()) {
        part.copy_from_slice(&text.as_bytes()[..part.len()]);
    }
    block
}

fn put(disk: &mut impl Disk, at: u64, bytes: &[u8]) -> io::Result<()> {
    disk.seek(SeekFrom::Start(at))?;
    disk.write_all(bytes)
}

fn get(disk: &mut impl Disk, at: u64, bytes: &mut [u8]) -> io::Result<()> {
    disk.seek(SeekFrom::Start(at))?;
    disk.read_exact(bytes)
}

/// The next chunk of the image, which has `left` bytes to go.
fn fill<'b>(from: &mut dyn Read, chunk: &'b mut [u8], left: u64) -> Result<&'b mut [u8], Problem> {
    let chunk = &mut chunk[..left.min(CHUNK as u64) as usize];
    from.read_exact(chunk).map_err(|e| Problem::FileUnreadable(e.to_string()))?;
    Ok(chunk)
}

/// One chunk of memory that begins where a block may begin.
struct Buffer {
    memory: Vec<u8>,
    start: usize,
}

impl Buffer {
    fn new() -> Self {
        let memory = vec![0; CHUNK + BLOCK];
        let start = memory.as_ptr().align_offset(BLOCK);
        Self { memory, start }
    }

    fn chunk(&mut self) -> &mut [u8] {
        &mut self.memory[self.start..self.start + CHUNK]
    }

    /// The first `length` bytes, and zeros up to a whole block.
    fn blocks(&mut self, length: usize) -> &mut [u8] {
        let end = length.next_multiple_of(BLOCK);
        let chunk = self.chunk();
        chunk[length..end].fill(0);
        &mut chunk[..end]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A drive that dies after some calls, or is smaller than it says.
    struct Test {
        disk: Cursor<Vec<u8>>,
        calls_left: usize,
        really: u64,
        flip: Option<usize>,
    }

    impl Test {
        fn new(size: usize) -> Self {
            // What was on it before.
            Self { disk: Cursor::new(vec![0xAA; size]), calls_left: usize::MAX, really: size as u64, flip: None }
        }

        fn call(&mut self) -> io::Result<()> {
            self.calls_left = self.calls_left.checked_sub(1).ok_or_else(|| io::Error::other("pulled out"))?;
            let at = self.disk.position() % self.really;
            self.disk.set_position(at);
            Ok(())
        }
    }

    impl Read for Test {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            assert_eq!((bytes.len() % BLOCK, bytes.as_ptr() as usize % BLOCK), (0, 0));
            self.call()?;
            self.disk.read(bytes)
        }
    }

    impl Write for Test {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert_eq!((bytes.len() % BLOCK, bytes.as_ptr() as usize % BLOCK), (0, 0));
            self.call()?;
            let at = self.disk.position() as usize;
            let length = self.disk.write(bytes)?;
            if let Some(flip) = self.flip.filter(|flip| (at..at + length).contains(flip)) {
                self.disk.get_mut()[flip] ^= 1;
            }
            Ok(length)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Seek for Test {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.disk.seek(to)
        }
    }

    impl Disk for Test {
        fn sync(&mut self) -> io::Result<()> {
            self.call()
        }
    }

    const ROOM: usize = 64 << 20;

    fn image() -> Vec<u8> {
        // Not a whole number of blocks.
        (0..(13 << 20) + 700u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8 | 1).collect()
    }

    /// One in what is written last, one in the rest.
    fn changes() -> [Change; 2] {
        [5 * 512, 6 << 20].map(|at| Change { at, bytes: vec![0xCC; 512] })
    }

    /// The image with its changes.
    fn changed(mut image: Vec<u8>) -> Vec<u8> {
        apply(&changes(), 0, &mut image);
        image
    }

    fn run(disk: &mut Test, image: &[u8]) -> Result<(), Failure> {
        let room = disk.disk.get_ref().len() as u64;
        let sha256 = Sha256(sha2::Sha256::digest(image).into());
        let whole = Image { from: &mut &image[..], size: image.len() as u64, sha256, changes: &changes() };
        write(disk, room, whole, &mut |_, _, _| Ok(()))
    }

    #[test]
    fn a_finished_drive_holds_the_image() {
        let (mut disk, image) = (Test::new(ROOM), image());
        assert!(run(&mut disk, &image).is_ok());
        assert_eq!(disk.disk.get_ref()[..image.len()], changed(image));
    }

    #[test]
    fn pulled_out_at_any_moment_it_is_empty_or_finished() {
        let image = image();
        let expected = changed(image.clone());
        let mut finished = 0;
        for calls in 0.. {
            let mut disk = Test::new(ROOM);
            disk.calls_left = calls;
            let end = run(&mut disk, &image);
            let start = &disk.disk.get_ref()[..CHUNK];
            let untouched = start.iter().all(|&b| b == 0xAA);
            let empty = start.iter().all(|&b| b == 0);
            let whole = disk.disk.get_ref()[..image.len()] == expected;
            assert!(untouched && calls == 0 || empty || whole, "after {calls} calls");
            finished += usize::from(whole);
            match end {
                Ok(()) => break,
                Err(failure) => assert!(matches!(failure, Failure::Drive(_))),
            }
        }
        assert!(finished > 1);
    }

    #[test]
    fn a_bad_drive_is_found_and_left_empty() {
        let image = image();
        for flip in [5, CHUNK + 1, image.len() - 1, ROOM - 1] {
            let mut disk = Test::new(ROOM);
            disk.flip = Some(flip);
            assert!(matches!(run(&mut disk, &image), Err(Failure::Other(Problem::BadCard))), "{flip}");
            // Its own fault aside.
            assert!(disk.disk.get_ref()[..CHUNK].iter().filter(|&&b| b != 0).count() <= 1);
        }
        for really in [16 << 20, 32 << 20] {
            let mut disk = Test::new(ROOM);
            disk.really = really;
            assert!(matches!(run(&mut disk, &image), Err(Failure::Other(Problem::BadCard))), "really {really}");
        }
    }

    #[test]
    fn a_file_that_changed_or_ends_early_never_makes_a_finished_drive() {
        let image = image();
        let size = image.len() as u64;
        for (bytes, sha256) in [(&image[..], Sha256([0; 32])), (&image[..9 << 20], Sha256([0; 32]))] {
            let mut disk = Test::new(ROOM);
            let whole = Image { from: &mut { bytes }, size, sha256, changes: &[] };
            let end = write(&mut disk, ROOM as u64, whole, &mut |_, _, _| Ok(()));
            assert!(matches!(end, Err(Failure::Other(_))));
            assert!(disk.disk.get_ref()[..CHUNK].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn too_small_is_said_before_anything_is_written() {
        let mut disk = Test::new(12 << 20);
        assert!(matches!(run(&mut disk, &image()), Err(Failure::Other(Problem::TooSmall { .. }))));
        assert!(disk.disk.get_ref().iter().all(|&b| b == 0xAA));
    }

    #[test]
    fn canceling_leaves_it_empty() {
        let image = image();
        for stop in [Stage::Writing, Stage::CheckingCard] {
            let mut disk = Test::new(ROOM);
            let sha256 = Sha256(sha2::Sha256::digest(&image).into());
            let whole = Image { from: &mut &image[..], size: image.len() as u64, sha256, changes: &[] };
            let end = write(&mut disk, ROOM as u64, whole, &mut |stage, done, _| {
                if stage == stop && done > 0 { Err(Problem::Canceled) } else { Ok(()) }
            });
            assert!(matches!(end, Err(Failure::Other(Problem::Canceled))));
            assert!(disk.disk.get_ref()[..CHUNK].iter().all(|&b| b == 0));
        }
    }
}
