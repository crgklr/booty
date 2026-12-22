//! Telling a running Linux about the sections of a card, without it reading the partition table again.

use crate::SECTOR;
use std::{
    ffi::{c_int, c_ulong, c_void},
    fs::File,
    io,
    os::fd::AsRawFd,
};

// From linux/blkpg.h
const BLKPG: c_ulong = 0x1269;
const ADD: c_int = 1;
const RESIZE: c_int = 3;

#[repr(C)]
struct Request {
    job: c_int,
    flags: c_int,
    length: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct Section {
    start: i64,
    length: i64,
    number: c_int,
    names: [u8; 128],
}

unsafe extern "C" {
    fn ioctl(file: c_int, request: c_ulong, ...) -> c_int;
}

/// Makes the sectors from `start` appear as section `number` of this disk. Nothing is written to the card.
pub fn add(disk: &File, number: i32, start: u64, sectors: u64) -> io::Result<()> {
    ask(disk, ADD, number, start, sectors)
}

/// Corrects the length Linux has for a section already there.
pub fn resize(disk: &File, number: i32, start: u64, sectors: u64) -> io::Result<()> {
    ask(disk, RESIZE, number, start, sectors)
}

fn ask(disk: &File, job: c_int, number: i32, start: u64, sectors: u64) -> io::Result<()> {
    let bytes = |sectors: u64| {
        sectors.checked_mul(SECTOR).and_then(|n| i64::try_from(n).ok()).ok_or(io::Error::other("too far"))
    };
    let mut section = Section { start: bytes(start)?, length: bytes(sectors)?, number, names: [0; 128] };
    let mut request = Request { job, flags: 0, length: size_of::<Section>() as c_int, data: (&raw mut section).cast() };
    // SAFETY: both structures are laid out as the kernel declares them and outlive the call, which keeps nothing.
    if unsafe { ioctl(disk.as_raw_fd(), BLKPG, &raw mut request) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
