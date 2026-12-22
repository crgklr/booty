//! What the two key pads type: a cabinet's address and its name.

use std::net::Ipv4Addr;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Address {
    pub parts: [String; 4],
    pub part: usize,
}

impl Address {
    pub fn new(address: &str) -> Self {
        let mut parts = address.split('.').map(str::to_owned);
        let parts = [(); 4].map(|()| parts.next().unwrap_or_default());
        // A full address is most often wrong at its end.
        let part = parts.iter().position(String::is_empty).unwrap_or(3);
        Self { parts, part }
    }

    /// Goes on to the next part by itself when nothing more fits in this one.
    pub fn digit(&mut self, digit: &str) {
        let part = &mut self.parts[self.part];
        let longer = if part == "0" { digit.to_owned() } else { format!("{part}{digit}") };
        if longer.parse::<u8>().is_ok() {
            let full = longer.len() == 3 || longer.parse::<u16>().is_ok_and(|n| n > 25);
            *part = longer;
            if full {
                self.next();
            }
        } else if self.part < 3 && self.parts[self.part + 1].is_empty() {
            self.part += 1;
            self.parts[self.part] = digit.to_owned();
        }
    }

    pub fn next(&mut self) {
        self.part = (self.part + 1).min(3);
    }

    pub fn pick(&mut self, part: usize) {
        self.part = part.min(3);
    }

    pub fn erase(&mut self) {
        if self.parts[self.part].pop().is_none() && self.part > 0 {
            self.part -= 1;
            self.parts[self.part].pop();
        }
    }

    pub fn finished(&self) -> Option<String> {
        let address: Ipv4Addr = self.parts.join(".").parse().ok()?;
        (!address.is_unspecified()).then(|| address.to_string())
    }
}

const LONGEST_NAME: usize = 24;

/// Names are typed and shown in capitals, and kept with small letters for sentences.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Name(pub String);

impl Name {
    pub fn new(name: &str) -> Self {
        Self(name.to_uppercase())
    }

    pub fn key(&mut self, key: &str) {
        let doubled = key == " " && (self.0.is_empty() || self.0.ends_with(' '));
        if !doubled && self.0.chars().count() < LONGEST_NAME {
            self.0.push_str(key);
        }
    }

    pub fn erase(&mut self) {
        self.0.pop();
    }

    pub fn finished(&self) -> Option<String> {
        let mut letters = self.0.trim().chars();
        let first = letters.next()?;
        Some(first.to_string() + &letters.as_str().to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(start: &str, digits: &str) -> Address {
        let mut address = Address::new(start);
        digits.chars().for_each(|d| address.digit(&d.to_string()));
        address
    }

    #[test]
    fn an_address_can_be_typed_without_next() {
        let mut address = typed("", "1921681");
        address.next();
        address.digit("5");
        address.digit("0");
        assert_eq!(address.finished().as_deref(), Some("192.168.1.50"));
    }

    #[test]
    fn a_part_never_passes_255() {
        let address = typed("", "256");
        assert_eq!((address.parts[0].as_str(), address.parts[1].as_str()), ("25", "6"));
        let address = typed("10.0.0.99", "9");
        assert_eq!(address.parts[3], "99");
        assert_eq!(typed("", "007").parts[0], "7");
    }

    #[test]
    fn erase_goes_back_through_the_parts() {
        let mut address = Address::new("10.0.0.5");
        (0..3).for_each(|_| address.erase());
        assert_eq!((address.part, address.parts[2].as_str()), (1, ""));
        (0..20).for_each(|_| address.erase());
        assert_eq!(address.finished(), None);
    }

    #[test]
    fn nonsense_is_not_an_address() {
        assert_eq!(Address::new("0.0.0.0").finished(), None);
        assert_eq!(Address::new("300.1.1.1").finished(), None);
        assert_eq!(Address::new("a.b.c.d.e").finished(), None);
    }

    #[test]
    fn a_name_is_kept_as_a_name() {
        let mut name = Name::new("Main");
        [" ", " ", "C", "A", "B"].iter().for_each(|k| name.key(k));
        assert_eq!(name.0, "MAIN CAB");
        assert_eq!(name.finished().as_deref(), Some("Main cab"));
        assert_eq!(Name::new("  ").finished(), None);
        (0..99).for_each(|_| name.key("X"));
        assert_eq!(name.0.len(), LONGEST_NAME);
    }
}
