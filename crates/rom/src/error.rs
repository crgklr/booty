//! Every way the ported code can refuse. Ported from DragonMinded's netboot
//! tools (public domain, commit 7283a49) and arcadeutils 0.1.11.
//!
//! The wording of an error is the source's own, so the two can be compared.

use std::io;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file's NAOMI header is missing, or refuses the value given.
    #[error("{0}")]
    Rom(String),
    #[error("{0}")]
    Eeprom(String),
    /// Settings or SRAM cannot be attached to this game.
    #[error("{0}")]
    Patcher(String),
    /// A patch does not fit this file.
    #[error("{0}")]
    Diff(String),
    /// No place for the generic free play or silence patch in this file.
    #[error("{0}")]
    Pattern(&'static str),
    /// A settings definition file is wrong.
    #[error("{message}")]
    SettingsParse { message: String, filename: String },
    /// The settings do not add up to something that can be written.
    #[error("{message}")]
    SettingsSave { message: String, filename: String },
    #[error("{message}")]
    Json { message: String, context: Vec<String> },
    /// Text or a number that cannot be read as what it should be.
    #[error("invalid value: {0}")]
    Value(String),
    #[error("text is not {0}")]
    Encoding(&'static str),
    #[error("invalid calendar date")]
    Date,
    /// A JSON value of the wrong type.
    #[error("wrong type: {0}")]
    Type(&'static str),
    #[error("a number does not fit the space it is stored in")]
    Struct,
    #[error("{0} is out of range")]
    Index(&'static str),
    #[error("no text given for {0}")]
    MissingName(crate::header::Region),
    /// A change that would alter the length of the image in place.
    #[error("Cannot resize FileBuffer!")]
    Resize,
    #[error("Not implemented!")]
    Unsupported,
    /// The source trips over its own empty loop here.
    #[error("nothing to assign")]
    EmptyAssignment,
    #[error("Another FileBytes instance representing the same file was written back!")]
    Stale,
    #[error("{0}")]
    Logic(String),
    /// The source would run out of memory or never finish here.
    #[error("too large: {0}")]
    Limit(&'static str),
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl Error {
    pub(crate) fn logic(message: &str) -> Self {
        Error::Logic(message.to_owned())
    }

    pub(crate) fn rom(message: impl Into<String>) -> Self {
        Error::Rom(message.into())
    }

    pub(crate) fn eeprom(message: impl Into<String>) -> Self {
        Error::Eeprom(message.into())
    }

    pub(crate) fn patcher(message: impl Into<String>) -> Self {
        Error::Patcher(message.into())
    }

    /// The errors Python calls a `ValueError`, which the source catches as one.
    pub(crate) fn is_value(&self) -> bool {
        matches!(self, Error::Value(_) | Error::Encoding(_) | Error::Date)
    }
}
