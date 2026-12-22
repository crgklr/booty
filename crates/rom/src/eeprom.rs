//! The 128 bytes in which a cabinet keeps its settings and a game's.
//! Ported from `naomi/eeprom.py` by DragonMinded (public domain, commit 7283a49).
//!
//! Both halves are stored twice, each copy with its own checksum:
//!
//! | Bytes | Holds |
//! |---|---|
//! | 0..18, 18..36 | checksum, 16 bytes of system settings |
//! | 36..40, 40..44 | checksum and length (written twice) of the game settings |
//! | 44.. | the game settings, twice |

use crate::data::RomData;
use crate::error::{Error, Result};
use crate::header::EepromDefaults;

pub const SIZE: usize = 128;

/// Where checksums live. Nothing may write these directly.
const CRC_BYTES: [i64; 8] = [0, 1, 18, 19, 36, 37, 40, 41];

const BLANK: u8 = 0xFF;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eeprom {
    data: [u8; SIZE],
    /// Whether it came from a file of its own. The source trips over writing
    /// nothing to one of those, and so does this.
    from_file: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Half {
    System,
    Game,
}

/// One half of the EEPROM, at the length it had when it was asked for.
/// Reads come from the first copy; writes go to both.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    half: Half,
    length: usize,
    copies: [usize; 2],
}

/// Checksum of a run of settings, as stored.
pub fn crc(data: &[u8]) -> [u8; 2] {
    let mut running: u32 = 0xDEBD_EB00;
    for &byte in data.iter().chain(&[0]) {
        running = (running & 0xFFFF_FF00) + u32::from(byte);
        for _ in 0..8 {
            let carry = running >= 0x8000_0000;
            running <<= 1;
            if carry {
                running = running.wrapping_add(0x1021_0000);
            }
        }
    }
    ((running >> 16) as u16).to_le_bytes()
}

fn cut(data: &[u8], start: usize, length: usize) -> &[u8] {
    let start = start.min(data.len());
    &data[start..(start + length).min(data.len())]
}

fn system_valid(data: &[u8; SIZE]) -> bool {
    data[0..2] == crc(&data[2..18]) && data[18..20] == crc(&data[20..36])
}

fn game_valid(data: &[u8; SIZE], blank_is_valid: bool) -> bool {
    let (first, second) = (data[38], data[42]);
    if first != data[39] || second != data[43] {
        return false;
    }
    if first == BLANK && second == BLANK && blank_is_valid {
        return true;
    }
    let (first, second) = (usize::from(first), usize::from(second));
    data[36..38] == crc(cut(data, 44, first)) && data[40..42] == crc(cut(data, 44 + first, second))
}

/// Whether `data` is a whole EEPROM with good checksums, for the game with
/// this serial if one is given. A game half never written to counts as good.
pub fn validate(data: &[u8], serial: Option<[u8; 4]>) -> bool {
    let Ok(data) = <&[u8; SIZE]>::try_from(data) else {
        return false;
    };
    serial.is_none_or(|serial| data[3..7] == serial) && system_valid(data) && game_valid(data, true)
}

/// Start and stop of a slice within `length` bytes. Only a stop past the end
/// is an error; a start past the end gives an empty slice.
fn bounds(
    start: Option<i64>,
    stop: Option<i64>,
    step: Option<i64>,
    length: usize,
    outside: &dyn Fn() -> String,
    stride: &dyn Fn() -> String,
) -> Result<(i64, i64)> {
    let negative = || Error::logic("Do not support negative indexing!");
    let start = start.unwrap_or(0);
    let length = length as i64;
    let stop = stop.unwrap_or(length);
    if start < 0 || stop < 0 {
        return Err(negative());
    }
    if stop > length {
        return Err(Error::Eeprom(outside()));
    }
    if step.is_some_and(|step| step != 1) {
        return Err(Error::Eeprom(stride()));
    }
    Ok((start, stop))
}

impl Eeprom {
    pub fn new(data: &[u8]) -> Result<Self> {
        let data: [u8; SIZE] = data.try_into().map_err(|_| Error::eeprom("Invalid EEPROM length!"))?;
        if !validate(&data, None) {
            return Err(Error::eeprom("Invalid EEPROM CRC!"));
        }
        Ok(Eeprom { data, from_file: false })
    }

    /// Reads an EEPROM kept in a file of its own. `store` puts it back.
    pub fn load(file: &impl RomData) -> Result<Self> {
        if file.size()? != SIZE as i64 {
            return Err(Error::eeprom("Invalid EEPROM length!"));
        }
        Ok(Eeprom { from_file: true, ..Eeprom::new(&file.part(0, SIZE as i64)?)? })
    }

    /// A copy of `file` holding this EEPROM.
    pub fn store<D: RomData>(&mut self, file: &D) -> Result<D> {
        let mut file = file.clone();
        file.overwrite(0, &self.data())?;
        Ok(file)
    }

    /// The EEPROM a cabinet would have after starting this game for the first
    /// time, given what the game's header and definition file ask for.
    pub fn default_for(
        serial: &[u8],
        system_defaults: Option<&EepromDefaults>,
        game_defaults: Option<&[u8]>,
    ) -> Result<Self> {
        if serial.len() != 4 {
            return Err(Error::eeprom("Invalid game serial!"));
        }
        let mut system = [0x10, 0, 0, 0, 0, 0x09, 0x10, 0x00, 0x01, 0x01, 0x01, 0x00, 0x11, 0x11, 0x11, 0x11];
        system[1..5].copy_from_slice(serial);
        if let Some(defaults) = system_defaults.filter(|defaults| defaults.apply_settings) {
            if defaults.force_vertical {
                system[0] = system[0] & 0xF0 | 0x01;
            }
            if defaults.force_silent {
                system[0] &= 0x0F;
            }
            if defaults.chute == "individual" {
                system[6] = system[6] & 0xF0 | 0x01;
            }
            if (1..=28).contains(&defaults.coin_setting) {
                system[7] = defaults.coin_setting - 1;
            }
            if defaults.coin_setting == 28 {
                system[8] = defaults.credit_rate;
                system[9] = defaults.coin_1_rate;
                system[10] = defaults.coin_2_rate;
                system[11] = defaults.bonus;
            }
            // The source leaves out the sequence texts too.
        }

        let mut data = Vec::with_capacity(SIZE);
        for _ in 0..2 {
            data.extend(crc(&system));
            data.extend(system);
        }
        if let Some(game) = game_defaults {
            let length = u8::try_from(game.len()).map_err(|_| Error::Struct)?;
            for _ in 0..2 {
                data.extend(crc(game));
                data.extend([length; 2]);
            }
            data.extend_from_slice(game);
            data.extend_from_slice(game);
        }
        if data.len() < SIZE {
            data.resize(SIZE, BLANK);
        }
        Eeprom::new(&data)
    }

    /// Corrects every checksum that can be.
    fn fix_crc(&mut self) {
        let d = &mut self.data;
        let system = [crc(&d[2..18]), crc(&d[20..36])];
        d[0..2].copy_from_slice(&system[0]);
        d[18..20].copy_from_slice(&system[1]);

        let (first, second) = (d[38], d[42]);
        if first != d[39] || second != d[43] {
            return;
        }
        let blank = [BLANK; 2];
        let mut game = [blank; 2];
        if first != BLANK {
            let first = usize::from(first);
            game[0] = crc(cut(d, 44, first));
            if second != BLANK {
                game[1] = crc(cut(d, 44 + first, second.into()));
            }
        }
        d[36..38].copy_from_slice(&game[0]);
        d[40..42].copy_from_slice(&game[1]);
    }

    /// All 128 bytes, with the checksums corrected first.
    pub fn data(&mut self) -> [u8; SIZE] {
        self.fix_crc();
        self.data
    }

    pub fn serial(&self) -> [u8; 4] {
        [self.data[3], self.data[4], self.data[5], self.data[6]]
    }

    pub fn system(&self) -> Part {
        Part { half: Half::System, length: 16, copies: [2, 20] }
    }

    pub fn set_system(&mut self, data: &[u8]) -> Result<()> {
        self.system().set_data(self, data)
    }

    /// How many bytes of game settings there are.
    pub fn length(&self) -> usize {
        if game_valid(&self.data, false) { self.data[38].into() } else { 0 }
    }

    /// Changes how many bytes of game settings there are. Zero blanks them.
    pub fn set_length(&mut self, length: i64) -> Result<()> {
        let length = match length {
            0 => BLANK,
            1..=42 => length as u8,
            _ => return Err(Error::eeprom("Game section length invalid!")),
        };
        self.data[38..40].fill(length);
        self.data[42..44].fill(length);
        self.fix_crc();
        Ok(())
    }

    pub fn game(&self) -> Part {
        let length = self.length();
        Part { half: Half::Game, length, copies: [44, 44 + length] }
    }

    pub fn set_game(&mut self, data: &[u8]) -> Result<()> {
        self.game().set_data(self, data)
    }

    /// What the source says when a write would not fit. That happens when
    /// the length byte claims more game settings than there is room for.
    fn outgrown(&self) -> Error {
        if self.from_file { Error::Resize } else { Error::logic("Logic error!") }
    }

    fn write_nothing(&self) -> Result<()> {
        if self.from_file { Err(Error::EmptyAssignment) } else { Ok(()) }
    }

    pub fn get(&self, index: i64) -> Result<u8> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.data.get(index).copied())
            .ok_or_else(|| Error::eeprom("Cannot get bytes outside of 128-byte EEPRom!"))
    }

    pub fn slice(&self, start: Option<i64>, stop: Option<i64>, step: Option<i64>) -> Result<Vec<u8>> {
        let (start, stop) =
            bounds(start, stop, step, SIZE, &|| "Cannot get bytes outside of 128-byte EEPRom!".into(), &|| {
                "Cannot get bytes with stride != 1 for 128-byte EEPROM!".into()
            })?;
        Ok(bytes(&self.data, start, stop))
    }

    pub fn set(&mut self, index: i64, value: u8) -> Result<()> {
        if CRC_BYTES.contains(&index) {
            return Err(Error::eeprom("Cannot manually set CRC bytes!"));
        }
        let byte = usize::try_from(index)
            .ok()
            .and_then(|index| self.data.get_mut(index))
            .ok_or_else(|| Error::eeprom("Cannot set bytes outside of 128-byte EEPRom!"))?;
        *byte = value;
        Ok(())
    }

    pub fn set_slice(&mut self, start: Option<i64>, stop: Option<i64>, step: Option<i64>, value: &[u8]) -> Result<()> {
        let (start, stop) =
            bounds(start, stop, step, SIZE, &|| "Cannot set bytes outside of 128-byte EEPRom!".into(), &|| {
                "Cannot set bytes with stride != 1 for 128-byte EEPRom!".into()
            })?;
        if value.len() as i64 != stop - start {
            return Err(Error::eeprom("Cannot change size of 128-byte EEPRom when assigning!"));
        }
        if CRC_BYTES.iter().any(|at| (start..stop).contains(at)) {
            return Err(Error::eeprom("Cannot manually set CRC bytes!"));
        }
        if value.is_empty() {
            return self.write_nothing();
        }
        self.data[start as usize..stop as usize].copy_from_slice(value);
        Ok(())
    }
}

/// The bytes from `start` up to `stop`, none when they are out of order.
/// Neither is negative.
fn bytes(data: &[u8; SIZE], start: i64, stop: i64) -> Vec<u8> {
    let stop = (stop as usize).min(SIZE);
    let start = usize::try_from(start).unwrap_or(SIZE).min(stop);
    data[start..stop].to_vec()
}

impl Part {
    pub fn name(&self) -> &'static str {
        match self.half {
            Half::System => "system",
            Half::Game => "game",
        }
    }

    /// Whether this half's checksums are good. Blank game settings are not.
    pub fn valid(&self, eeprom: &Eeprom) -> bool {
        match self.half {
            Half::System => system_valid(&eeprom.data),
            Half::Game => game_valid(&eeprom.data, false),
        }
    }

    pub fn data(&self, eeprom: &Eeprom) -> Vec<u8> {
        cut(&eeprom.data, self.copies[0], self.length).to_vec()
    }

    pub fn set_data(&self, eeprom: &mut Eeprom, data: &[u8]) -> Result<()> {
        self.set_slice(eeprom, None, None, None, data)
    }

    fn outside(&self, doing: &str) -> String {
        format!("Cannot {doing} bytes outside of {} EEPRom section!", self.name())
    }

    fn stride(&self, doing: &str) -> String {
        format!("Cannot {doing} bytes with stride != 1 for {} EEPRom section!", self.name())
    }

    fn index(&self, index: i64, doing: &str) -> Result<usize> {
        usize::try_from(index)
            .ok()
            .filter(|&index| index < self.length)
            .ok_or_else(|| Error::Eeprom(self.outside(doing)))
    }

    pub fn get(&self, eeprom: &Eeprom, index: i64) -> Result<u8> {
        let index = self.index(index, "get")? + self.copies[0];
        eeprom.data.get(index).copied().ok_or(Error::Index(if eeprom.from_file { "FileBytes index" } else { "index" }))
    }

    pub fn slice(&self, eeprom: &Eeprom, start: Option<i64>, stop: Option<i64>, step: Option<i64>) -> Result<Vec<u8>> {
        let (start, stop) = bounds(start, stop, step, self.length, &|| self.outside("get"), &|| self.stride("get"))?;
        let first = self.copies[0] as i64;
        Ok(bytes(&eeprom.data, first.saturating_add(start), first + stop))
    }

    pub fn set(&self, eeprom: &mut Eeprom, index: i64, value: u8) -> Result<()> {
        let index = self.index(index, "set")?;
        for copy in self.copies {
            let outgrown = eeprom.outgrown();
            *eeprom.data.get_mut(copy + index).ok_or(outgrown)? = value;
        }
        Ok(())
    }

    pub fn set_slice(
        &self,
        eeprom: &mut Eeprom,
        start: Option<i64>,
        stop: Option<i64>,
        step: Option<i64>,
        value: &[u8],
    ) -> Result<()> {
        let (start, stop) = bounds(start, stop, step, self.length, &|| self.outside("set"), &|| self.stride("set"))?;
        if value.len() as i64 != stop - start {
            return Err(Error::Eeprom(format!("Cannot change size of {} EEPRom section when assigning!", self.name())));
        }
        if value.is_empty() {
            return eeprom.write_nothing();
        }
        for copy in self.copies {
            let at = copy + start as usize;
            let outgrown = eeprom.outgrown();
            eeprom.data.get_mut(at..at + value.len()).ok_or(outgrown)?.copy_from_slice(value);
        }
        Ok(())
    }
}
