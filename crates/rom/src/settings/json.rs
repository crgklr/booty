//! JSON as the source sees it: whole numbers apart from fractions, and
//! objects in the order they were written.

use std::fmt;

use crate::error::{Error, Result};
use crate::text;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i128),
    Float(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

/// A whole number that remembers being written as `true` or `false`, which
/// the source accepts as 1 and 0 and writes back the way it came.
#[derive(Clone, Copy, Debug)]
pub struct Int {
    pub value: i128,
    pub truth: bool,
}

impl From<i128> for Int {
    fn from(value: i128) -> Self {
        Int { value, truth: false }
    }
}

impl PartialEq for Int {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&Json::from(*self).text())
    }
}

impl From<Int> for Json {
    fn from(int: Int) -> Self {
        if int.truth { Json::Bool(int.value != 0) } else { Json::Int(int.value) }
    }
}

impl From<&str> for Json {
    fn from(text: &str) -> Self {
        Json::Text(text.to_owned())
    }
}

impl Json {
    /// The value under `key`, or `Null` when there is none. Only objects can
    /// be asked.
    pub(crate) fn get(&self, key: &str) -> Result<&Json> {
        match self {
            Json::Object(entries) => {
                Ok(entries.iter().rev().find(|(name, _)| name == key).map_or(&Json::Null, |(_, value)| value))
            }
            _ => Err(Error::Type("expected an object")),
        }
    }

    /// A value that already is a whole number.
    pub(crate) fn as_int(&self) -> Option<Int> {
        match *self {
            Json::Int(value) => Some(value.into()),
            Json::Bool(truth) => Some(Int { value: truth.into(), truth: true }),
            _ => None,
        }
    }

    /// Converts to a whole number: fractions are cut off, text is read.
    pub(crate) fn to_int(&self) -> Result<i128> {
        match self {
            Json::Int(value) => Ok(*value),
            Json::Bool(truth) => Ok(i128::from(*truth)),
            Json::Text(text) => text::int(text, 10),
            Json::Float(value) if value.is_nan() => Err(Error::Value("not a number".to_owned())),
            Json::Float(value) if value.abs() >= 1.7e38 => Err(Error::Limit("number")),
            Json::Float(value) => Ok(*value as i128),
            Json::Null | Json::List(_) | Json::Object(_) => Err(Error::Type("expected a number")),
        }
    }

    /// The value as the source prints it in a message.
    pub fn text(&self) -> String {
        match self {
            Json::Text(text) => text.clone(),
            other => other.quoted(),
        }
    }

    fn quoted(&self) -> String {
        match self {
            Json::Null => "None".into(),
            Json::Bool(true) => "True".into(),
            Json::Bool(false) => "False".into(),
            Json::Int(value) => value.to_string(),
            Json::Float(value) => text::float(*value),
            Json::Text(text) => text::quoted(text),
            Json::List(items) => {
                let items: Vec<String> = items.iter().map(Json::quoted).collect();
                format!("[{}]", items.join(", "))
            }
            Json::Object(entries) => {
                let entries: Vec<String> =
                    entries.iter().map(|(key, value)| format!("{}: {}", text::quoted(key), value.quoted())).collect();
                format!("{{{}}}", entries.join(", "))
            }
        }
    }

    fn write(&self, depth: usize, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(truth) => out.push_str(if *truth { "true" } else { "false" }),
            Json::Int(value) => out.push_str(&value.to_string()),
            Json::Float(value) if value.is_nan() => out.push_str("NaN"),
            Json::Float(value) if value.is_infinite() => {
                out.push_str(if *value > 0.0 { "Infinity" } else { "-Infinity" });
            }
            Json::Float(value) => out.push_str(&text::float(*value)),
            Json::Text(text) => write_text(text, out),
            Json::List(items) => write_all(items, ('[', ']'), depth, out, |item, out| {
                item.write(depth + 1, out);
            }),
            Json::Object(entries) => {
                write_all(entries, ('{', '}'), depth, out, |(key, value), out| {
                    write_text(key, out);
                    out.push_str(": ");
                    value.write(depth + 1, out);
                });
            }
        }
    }
}

fn write_all<T>(
    items: &[T],
    (open, close): (char, char),
    depth: usize,
    out: &mut String,
    mut write: impl FnMut(&T, &mut String),
) {
    out.push(open);
    for (index, item) in items.iter().enumerate() {
        out.push_str(if index == 0 { "\n" } else { ",\n" });
        out.push_str(&"  ".repeat(depth + 1));
        write(item, out);
    }
    if !items.is_empty() {
        out.push('\n');
        out.push_str(&"  ".repeat(depth));
    }
    out.push(close);
}

fn write_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// Two-space indented JSON in plain ASCII.
impl fmt::Display for Json {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = String::new();
        self.write(0, &mut out);
        f.write_str(&out)
    }
}
