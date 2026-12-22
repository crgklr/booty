//! `json.loads`, as far as the exam uses it: whole numbers apart from fractions, the last of two equal keys counts
//! and keeps the first one's place, and NaN and Infinity are accepted.

use booty_rom::settings::json::Json;

pub struct Reader<'a> {
    rest: &'a str,
}

/// The value, or why the port's types cannot hold it.
pub fn loads(text: &str) -> Result<Json, &'static str> {
    let mut reader = Reader { rest: text };
    let value = reader.value()?;
    reader.blank();
    if reader.rest.is_empty() { Ok(value) } else { Err("not JSON") }
}

impl Reader<'_> {
    fn blank(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\n', '\r']);
    }

    fn eat(&mut self, word: &str) -> bool {
        match self.rest.strip_prefix(word) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn value(&mut self) -> Result<Json, &'static str> {
        self.blank();
        for (word, value) in [
            ("null", Json::Null),
            ("true", Json::Bool(true)),
            ("false", Json::Bool(false)),
            ("NaN", Json::Float(f64::NAN)),
            ("Infinity", Json::Float(f64::INFINITY)),
            ("-Infinity", Json::Float(f64::NEG_INFINITY)),
        ] {
            if self.eat(word) {
                return Ok(value);
            }
        }
        if self.rest.starts_with('"') {
            return self.text().map(Json::Text);
        }
        if self.eat("[") {
            let mut list = Vec::new();
            self.blank();
            if self.eat("]") {
                return Ok(Json::List(list));
            }
            loop {
                list.push(self.value()?);
                self.blank();
                if self.eat("]") {
                    return Ok(Json::List(list));
                }
                if !self.eat(",") {
                    return Err("not JSON");
                }
            }
        }
        if self.eat("{") {
            let mut entries: Vec<(String, Json)> = Vec::new();
            self.blank();
            if self.eat("}") {
                return Ok(Json::Object(entries));
            }
            loop {
                self.blank();
                let key = self.text()?;
                self.blank();
                if !self.eat(":") {
                    return Err("not JSON");
                }
                let value = self.value()?;
                match entries.iter_mut().find(|(known, _)| *known == key) {
                    Some(entry) => entry.1 = value,
                    None => entries.push((key, value)),
                }
                self.blank();
                if self.eat("}") {
                    return Ok(Json::Object(entries));
                }
                if !self.eat(",") {
                    return Err("not JSON");
                }
            }
        }
        let end = self.rest.find(|c: char| !matches!(c, '0'..='9' | '+' | '-' | '.' | 'e' | 'E')).unwrap_or(self.rest.len());
        let (number, rest) = self.rest.split_at(end);
        self.rest = rest;
        if number.contains(['.', 'e', 'E']) {
            return number.parse().map(Json::Float).map_err(|_| "not JSON");
        }
        if number.trim_start_matches('-').is_empty() {
            return Err("not JSON");
        }
        number.parse().map(Json::Int).map_err(|_| "a whole number past 128 bits")
    }

    fn text(&mut self) -> Result<String, &'static str> {
        let mut at = 1;
        let bytes = self.rest.as_bytes();
        while bytes.get(at).ok_or("not JSON")? != &b'"' {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        let (quoted, rest) = self.rest.split_at(at + 1);
        self.rest = rest;
        serde_json::from_str(quoted).map_err(|_| "half of a UTF-16 pair")
    }
}
