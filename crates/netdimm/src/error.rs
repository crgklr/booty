//! Everything that can go wrong. Where the original has words for a problem, the words here are the same.

use std::io;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Could not connect to NetDimm")]
    Connect(#[source] io::Error),
    #[error("Not connected to NetDimm")]
    NotConnected,
    #[error("Could not send data to NetDimm")]
    Send(#[source] io::Error),
    #[error("Could not receive data from NetDimm")]
    Receive(#[source] io::Error),
    #[error("Unexpected data returned from {0} packet!")]
    UnexpectedReply(&'static str),
    #[error("Unexpected data length returned from {0} packet!")]
    UnexpectedLength(&'static str),
    #[error("Unexpected CRC status value returned from download packet!")]
    UnexpectedCrcStatus(u32),
    #[error("Cannot have misaligned address for peek/poke and {0} data type!")]
    Misaligned(&'static str),
    #[error("Key code must by 8 bytes in length")]
    KeyLength,

    /// A system register came back with a size other than four bytes.
    #[error("a register of {0} bytes instead of 4")]
    RegisterSize(usize),
    /// An address or length past what the protocol's 32 bits can say.
    #[error("address or length does not fit in 32 bits")]
    OutOfRange,
    /// Encrypting works on whole blocks of 8 bytes, and the data does not end on one.
    #[error("data to encrypt is not a multiple of 8 bytes")]
    Unaligned,

    #[error("Packet is too long to send!")]
    PacketTooLong,
    /// The program on the cabinet broke the packet protocol.
    #[error("Logic error!")]
    Logic,
    #[error("Cannot read packetlib config register!")]
    NoConfig,
    #[error("Host is not running message protocol!")]
    NoMessageProtocol,
    #[error("Cannot send message!")]
    CannotSendMessage,
    #[error("Got dud packet from target!")]
    DudPacket,
    #[error("Decompress error!")]
    Decompress,
    /// The compressed data itself is damaged.
    #[error("damaged compressed message")]
    Zlib,

    // From here on: cases where the original hangs, eats all memory, or has no counterpart.
    /// The progress callback asked to stop.
    #[error("canceled")]
    Canceled,
    /// The data to send could not be read.
    #[error("could not read the data to send")]
    Source(#[source] io::Error),
    /// Received data could not be passed on.
    #[error("could not write the received data")]
    Sink(#[source] io::Error),
    /// The other side keeps answering without getting anywhere.
    #[error("the cabinet keeps answering but nothing moves")]
    Stuck,
    /// The other side sends without end.
    #[error("the cabinet sent more than was asked for")]
    TooMuchData,
}
