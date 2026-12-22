//! Reading text the way the source's language does, so that every definition
//! file and patch file means the same thing here as it does there.

use crate::error::{Error, Result};

/// What the source counts as blank: Unicode white space plus four old
/// control characters.
pub(crate) fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

pub(crate) fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Splits on everything the source counts as the end of a line.
pub(crate) fn lines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let mut end = at + c.len_utf8();
        match c {
            '\r' => {
                if chars.next_if(|&(_, next)| next == '\n').is_some() {
                    end += 1;
                }
            }
            '\n' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {}
            _ => continue,
        }
        out.push(&text[start..at]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Where each script's digits begin, besides 0 to 9 (Unicode 15.1).
const ZEROS: [u32; 67] = [
    0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6, 0xe50, 0xed0, 0xf20,
    0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0,
    0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10, 0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0,
    0x11450, 0x114d0, 0x11650, 0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60,
    0x16ac0, 0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950, 0x1fbf0,
];

/// The value of a digit in base 36, in any script the source accepts.
fn digit(c: char) -> Option<u32> {
    if c.is_ascii() {
        return c.to_digit(36);
    }
    let code = c as u32;
    let zero = ZEROS[..ZEROS.partition_point(|&zero| zero <= code)].last()?;
    Some(code - zero).filter(|&value| value < 10)
}

/// Reads a whole number in base 10 or 16: a sign, a `0x` in base 16, and
/// single underscores between digits are all allowed.
pub(crate) fn int(text: &str, base: u32) -> Result<i128> {
    let bad = || Error::Value(format!("{text:?} is not a number in base {base}"));
    // Control characters count as blank here only in text that is not plain ASCII.
    let blank = |c: char| matches!(c, ' ' | '\t'..='\r') || (!c.is_ascii() && c.is_whitespace());
    let mut rest = text.trim_matches(blank);
    let negative = rest.starts_with('-');
    rest = rest.strip_prefix(['-', '+']).unwrap_or(rest);
    if base == 16 {
        let mut chars = rest.chars();
        if chars.next().and_then(digit) == Some(0) && matches!(chars.next(), Some('x' | 'X')) {
            rest = chars.as_str();
            rest = rest.strip_prefix('_').unwrap_or(rest);
        }
    }
    let mut value: i128 = 0;
    let mut too_big = false;
    let mut after_digit = false;
    for c in rest.chars() {
        if c == '_' && after_digit {
            after_digit = false;
            continue;
        }
        let digit = digit(c).filter(|&digit| digit < base).ok_or_else(bad)?;
        after_digit = true;
        match value.checked_mul(i128::from(base)).and_then(|value| value.checked_add(i128::from(digit))) {
            Some(next) => value = next,
            None => too_big = true,
        }
    }
    if !after_digit {
        return Err(bad());
    }
    if too_big {
        return Err(Error::Limit("number"));
    }
    Ok(if negative { -value } else { value })
}

/// The digits of `hex(value)` with its first two characters cut off, which is
/// how the source writes hexadecimal. A negative number comes out as `x5`.
pub(crate) fn hex(value: i128) -> String {
    if value < 0 { format!("x{:x}", value.unsigned_abs()) } else { format!("{value:x}") }
}

/// Python's quoted form of a string.
pub(crate) fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') { '"' } else { '\'' };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            c if printable(c) => out.push(c),
            c => {
                let code = c as u32;
                out.push_str(&match code {
                    0..=0xff => format!("\\x{code:02x}"),
                    0x100..=0xffff => format!("\\u{code:04x}"),
                    _ => format!("\\U{code:08x}"),
                });
            }
        }
    }
    out.push(quote);
    out
}

/// Whether a character shows as itself. The standard library keeps its table
/// private, but uses it to escape text.
fn printable(c: char) -> bool {
    // After a letter, a combining mark is left alone, as Python leaves it.
    !format!("{:?}", format!("a{c}")).contains('\\')
}

/// Python's form of a floating point number.
pub(crate) fn float(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    let scientific = format!("{value:e}");
    // `{:e}` always writes an exponent.
    let (digits, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..16).contains(&exponent) {
        let plain = format!("{value}");
        return if plain.contains('.') { plain } else { plain + ".0" };
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{digits}e{sign}{:02}", exponent.abs())
}

/// Decodes base 64, skipping characters that do not belong to it.
pub(crate) fn base64_decode(text: &str) -> Result<Vec<u8>> {
    let bad = || Error::Value("bad base 64".into());
    if !text.is_ascii() {
        return Err(Error::Encoding("ASCII"));
    }
    let mut out = Vec::new();
    let mut held: u32 = 0;
    let mut have = 0;
    let mut pads = 0;
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                if have >= 2 {
                    pads += 1;
                    if have + pads >= 4 {
                        // A full group: anything after it is ignored.
                        return Ok(out);
                    }
                }
                continue;
            }
            _ => continue,
        };
        pads = 0;
        held = (held << 6 | u32::from(value)) & 0xff_ffff;
        have += 1;
        match have {
            2 => out.push((held >> 4) as u8),
            3 => out.push((held >> 2) as u8),
            4 => {
                out.push(held as u8);
                have = 0;
            }
            _ => {}
        }
    }
    if have != 0 { Err(bad()) } else { Ok(out) }
}

pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let held = chunk.iter().fold(0u32, |held, &byte| held << 8 | u32::from(byte)) << (8 * (3 - chunk.len()));
        for place in 0..4 {
            if place <= chunk.len() {
                out.push(char::from(LETTERS[(held >> (18 - 6 * place)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}
