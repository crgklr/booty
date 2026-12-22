//! Values as the judge writes them. Whole numbers travel as text where they
//! may be larger than JSON readers agree on.

use booty_rom::settings::json::{Int, Json};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

pub fn hex(bytes: &[u8]) -> Value {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>().into()
}

/// Bytes in full when short, as length and hash when long.
pub fn bytes(bytes: &[u8]) -> Value {
    if bytes.len() <= 2048 {
        return hex(bytes);
    }
    json!([bytes.len(), hex(&Sha1::digest(bytes))])
}

pub fn unhex(text: &str) -> Vec<u8> {
    text.as_bytes().chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap()).collect()
}

pub struct Args<'a>(pub &'a Value);

impl<'a> Args<'a> {
    pub fn get(&self, key: &str) -> &'a Value {
        &self.0[key]
    }

    pub fn text(&self, key: &str) -> &'a str {
        self.get(key).as_str().unwrap_or_else(|| panic!("{key} is missing: {}", self.0))
    }

    pub fn flag(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or(false)
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        self.get(key).as_i64()
    }

    pub fn bytes(&self, key: &str) -> Vec<u8> {
        self.get(key).as_str().map(unhex).unwrap_or_default()
    }

    pub fn list(&self, key: &str) -> &'a [Value] {
        self.get(key).as_array().map_or(&[], Vec::as_slice)
    }

    pub fn texts(&self, key: &str) -> Vec<String> {
        texts(self.get(key))
    }
}

pub fn texts(list: &Value) -> Vec<String> {
    list.as_array().map(|list| list.iter().map(|v| v.as_str().unwrap().to_owned()).collect()).unwrap_or_default()
}

pub fn from_json(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(truth) => (*truth).into(),
        Json::Int(value) => json!({ "i": value.to_string() }),
        Json::Float(value) => json!({ "f": format!("{value:?}") }),
        Json::Text(text) => text.as_str().into(),
        Json::List(items) => items.iter().map(from_json).collect(),
        Json::Object(entries) => {
            let entries: Vec<Value> = entries.iter().map(|(key, value)| json!([key, from_json(value)])).collect();
            json!({ "o": entries })
        }
    }
}

pub fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Bool(truth) => Json::Bool(*truth),
        Value::String(text) => Json::Text(text.clone()),
        Value::Array(items) => Json::List(items.iter().map(to_json).collect()),
        Value::Object(tagged) => {
            let (tag, inner) = tagged.iter().next().unwrap();
            match tag.as_str() {
                "i" => Json::Int(inner.as_str().unwrap().parse().unwrap()),
                "f" => Json::Float(inner.as_str().unwrap().parse().unwrap()),
                _ => Json::Object(
                    inner
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|entry| (entry[0].as_str().unwrap().to_owned(), to_json(&entry[1])))
                        .collect(),
                ),
            }
        }
        Value::Number(_) => panic!("a bare number: {value}"),
    }
}

pub fn from_int(int: Int) -> Value {
    from_json(&int.into())
}

pub fn to_int(value: &Value) -> Int {
    match to_json(value) {
        Json::Int(value) => value.into(),
        Json::Bool(truth) => Int { value: truth.into(), truth: true },
        other => panic!("not a whole number: {other:?}"),
    }
}
