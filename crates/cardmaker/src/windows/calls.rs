//! The Windows calls that Rust's own library does not have, each made safe here.
#![allow(unsafe_code)]

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, INVALID_HANDLE_VALUE, MAX_PATH, WAIT_OBJECT_0},
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetVolumeInformationW,
        GetVolumePathNamesForVolumeNameW, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND,
    },
    System::{
        Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode},
        IO::DeviceIoControl,
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_NOWAIT, PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_TYPE_BYTE, PIPE_WAIT, SetNamedPipeHandleState,
        },
        SystemInformation::GetSystemWindowsDirectoryW,
        Threading::{GetProcessId, WaitForSingleObject},
    },
    UI::{
        Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_HIDE,
    },
};

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// The texts in a buffer, each ended by a zero.
fn texts(buffer: &[u16]) -> impl Iterator<Item = OsString> {
    buffer.split(|&c| c == 0).take_while(|text| !text.is_empty()).map(OsString::from_wide)
}

/// Asks a drive or volume something, or tells it to do something. Returns how much of `answer` was filled.
pub(super) fn control(device: &File, code: u32, question: &[u8], answer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    // SAFETY: the handle is open for as long as `device` is borrowed, and both buffers are given with their true
    // lengths. Without an OVERLAPPED the call is over when it returns.
    let done = unsafe {
        DeviceIoControl(
            device.as_raw_handle(),
            code,
            question.as_ptr().cast(),
            question.len() as u32,
            answer.as_mut_ptr().cast(),
            answer.len() as u32,
            &mut length,
            null_mut(),
        )
    };
    if done == 0 { Err(io::Error::last_os_error()) } else { Ok(length as usize) }
}

/// Every volume there is, as `\\?\Volume{...}\`.
pub(super) fn volumes() -> Vec<PathBuf> {
    let mut name = [0; MAX_PATH as usize];
    let mut all = Vec::new();
    // SAFETY: `name` is given with its true length, and the search is closed once, after its last use.
    unsafe {
        let search = FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32);
        if search == INVALID_HANDLE_VALUE {
            return all;
        }
        loop {
            all.extend(texts(&name).next().map(PathBuf::from));
            if FindNextVolumeW(search, name.as_mut_ptr(), name.len() as u32) == 0 {
                break;
            }
        }
        FindVolumeClose(search);
    }
    all
}

/// Where a volume is open: its drive letter, and folders it was put in.
pub(super) fn places(volume: &Path) -> Vec<PathBuf> {
    let (volume, mut names, mut length) = (wide(volume.as_os_str()), vec![0; 4096], 0);
    // SAFETY: `volume` ends with a zero, and `names` is given with its true length.
    let done = unsafe {
        GetVolumePathNamesForVolumeNameW(volume.as_ptr(), names.as_mut_ptr(), names.len() as u32, &mut length)
    };
    if done == 0 { Vec::new() } else { texts(&names).map(PathBuf::from).collect() }
}

pub(super) fn label(volume: &Path) -> String {
    let (volume, mut name) = (wide(volume.as_os_str()), [0; MAX_PATH as usize + 1]);
    // SAFETY: `volume` ends with a zero, `name` is given with its true length, and what is not wanted may be null.
    unsafe {
        // Or Windows itself puts up a box when the SD card has just been taken out.
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, null_mut());
        GetVolumeInformationW(
            volume.as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        );
    }
    texts(&name).next().unwrap_or_default().to_string_lossy().into_owned()
}

/// Such as `C:\Windows`.
pub(super) fn windows_folder() -> PathBuf {
    let mut name = [0; MAX_PATH as usize];
    // SAFETY: `name` is given with its true length.
    unsafe { GetSystemWindowsDirectoryW(name.as_mut_ptr(), name.len() as u32) };
    texts(&name).next().unwrap_or_default().into()
}

/// A program started with administrator rights.
pub(super) struct Helper {
    process: OwnedHandle,
}

impl Helper {
    /// Windows asks the person first. This waits for the answer.
    pub fn start(program: &Path, argument: &str) -> io::Result<Self> {
        let (verb, program) = (wide(OsStr::new("runas")), wide(program.as_os_str()));
        let argument = wide(OsStr::new(argument));
        let mut start = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: verb.as_ptr(),
            lpFile: program.as_ptr(),
            lpParameters: argument.as_ptr(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        // SAFETY: the texts end with a zero and outlive the call. The process handle is ours to close.
        unsafe {
            if ShellExecuteExW(&mut start) == 0 {
                return Err(io::Error::last_os_error());
            }
            if start.hProcess.is_null() {
                return Err(io::Error::other("no process"));
            }
            Ok(Self { process: OwnedHandle::from_raw_handle(start.hProcess) })
        }
    }

    /// Whether it has ended, after waiting this long for it.
    pub fn ended(&self, milliseconds: u32) -> bool {
        // SAFETY: the handle is open for as long as `self` is.
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), milliseconds) == WAIT_OBJECT_0 }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Way {
    ToHelper,
    FromHelper,
}

/// Our end of a pipe that nobody has opened the other end of yet.
pub(super) struct Pipe(File);

impl Pipe {
    pub fn new(name: &str, way: Way) -> io::Result<Self> {
        const ROOM: u32 = 1 << 20;
        let access = match way {
            Way::ToHelper => PIPE_ACCESS_OUTBOUND,
            Way::FromHelper => PIPE_ACCESS_INBOUND,
        };
        let name = wide(OsStr::new(name));
        // SAFETY: the name ends with a zero. The handle, once known to be good, is ours to close.
        unsafe {
            // Being the first with this name, and the only one, keeps another program from standing between.
            let pipe = CreateNamedPipeW(
                name.as_ptr(),
                access | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                ROOM,
                ROOM,
                0,
                null(),
            );
            if pipe == INVALID_HANDLE_VALUE {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self(File::from_raw_handle(pipe)))
            }
        }
    }

    /// Waits until the helper, and nobody else, has opened the other end.
    pub fn connect(self, helper: &Helper) -> io::Result<File> {
        let pipe = self.0.as_raw_handle();
        // SAFETY: both handles are open for all of this, and the numbers are written to variables of our own.
        unsafe {
            loop {
                // It only ever says so by failing.
                ConnectNamedPipe(pipe, null_mut());
                match io::Error::last_os_error() {
                    e if e.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) => break,
                    e if e.raw_os_error() != Some(ERROR_PIPE_LISTENING as i32) => return Err(e),
                    _ if helper.ended(50) => return Err(io::Error::other("it stopped at once")),
                    _ => {}
                }
            }
            let mut client = 0;
            let known = GetNamedPipeClientProcessId(pipe, &mut client) != 0;
            if !known || client != GetProcessId(helper.process.as_raw_handle()) {
                return Err(io::Error::other("another program answered"));
            }
            if SetNamedPipeHandleState(pipe, &PIPE_WAIT, null(), null()) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(self.0)
    }
}
