//! Ported from `netdimm/netdimm.py` in DragonMinded's public domain netboot tools (commit 7283a49).

/// NetDIMM firmware versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Version {
    Unknown,
    V1_02,
    V2_03,
    V2_06,
    V2_13,
    V2_17,
    V3_01,
    V3_03,
    V3_12,
    V3_17,
    V4_01,
    V4_02,
}

impl Version {
    pub const ALL: [Version; 12] = [
        Version::Unknown,
        Version::V1_02,
        Version::V2_03,
        Version::V2_06,
        Version::V2_13,
        Version::V2_17,
        Version::V3_01,
        Version::V3_03,
        Version::V3_12,
        Version::V3_17,
        Version::V4_01,
        Version::V4_02,
    ];

    pub fn value(self) -> &'static str {
        match self {
            Version::Unknown => "UNKNOWN",
            Version::V1_02 => "1.02",
            Version::V2_03 => "2.03",
            Version::V2_06 => "2.06",
            Version::V2_13 => "2.13",
            Version::V2_17 => "2.17",
            Version::V3_01 => "3.01",
            Version::V3_03 => "3.03",
            Version::V3_12 => "3.12",
            Version::V3_17 => "3.17",
            Version::V4_01 => "4.01",
            Version::V4_02 => "4.02",
        }
    }

    pub fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|version| version.value() == value)
    }

    /// From the number the firmware reports: 0x0317 is 3.17.
    pub(crate) fn from_wire(version: u16) -> Self {
        Self::from_value(&format!("{:x}.{:02x}", version >> 8, version & 0xFF)).unwrap_or(Version::Unknown)
    }
}

/// The kind of system the NetDIMM is plugged into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Unknown,
    Chihiro,
    Naomi,
    Triforce,
}

impl Target {
    pub const ALL: [Target; 4] = [Target::Unknown, Target::Chihiro, Target::Naomi, Target::Triforce];

    pub fn value(self) -> &'static str {
        match self {
            Target::Unknown => "unknown",
            Target::Chihiro => "chihiro",
            Target::Naomi => "naomi",
            Target::Triforce => "triforce",
        }
    }

    pub fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|target| target.value() == value)
    }

    /// Seconds to wait for an answer. Users of the original found 10 too short on some computers, and
    /// Chihiro much slower than the rest. Its author never timed a Triforce and guessed the same.
    pub fn default_timeout(self) -> i64 {
        match self {
            Target::Unknown | Target::Naomi => 15,
            Target::Chihiro | Target::Triforce => 40,
        }
    }
}

/// What the NetDIMM says about the game in its memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrcStatus {
    Checking = 1,
    Valid = 2,
    Invalid = 3,
    BadMemory = 4,
    Disabled = 5,
}

/// The size of a value to read or write in the cabinet's own memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeekPoke {
    Byte = 1,
    Short = 2,
    Long = 3,
}

/// The part of [`Info`] that does not depend on the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub firmware_version: Version,
    /// In megabytes, as the firmware reports it.
    pub memory_size: u16,
    /// In bytes.
    pub available_game_memory: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub current_game_crc: u32,
    pub current_game_size: u32,
    pub game_crc_status: CrcStatus,
    /// In megabytes, as the firmware reports it.
    pub memory_size: u16,
    pub firmware_version: Version,
    /// In bytes.
    pub available_game_memory: u64,
    pub control_address: u32,
}

/// One packet, either direction. On the wire: length (2 bytes, little-endian), flags, kind, then the data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet {
    pub kind: u8,
    /// The bottom bit marks the last packet of a run. What the top bit means is not known.
    pub flags: u8,
    pub data: Vec<u8>,
}

impl Packet {
    pub fn new(kind: u8, flags: u8, data: &[u8]) -> Self {
        Packet { kind, flags, data: data.to_vec() }
    }

    pub fn length(&self) -> usize {
        self.data.len()
    }

    pub fn to_wire(&self) -> Vec<u8> {
        // The length field has 16 bits. Nothing here sends more than 32 KB and a short header.
        let header = u32::from(self.kind) << 24 | u32::from(self.flags) << 16 | (self.length() as u32 & 0xFFFF);
        let mut wire = Vec::with_capacity(4 + self.length());
        wire.extend(header.to_le_bytes());
        wire.extend(&self.data);
        wire
    }
}
