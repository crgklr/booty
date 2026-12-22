//! Reads game files with `crates/rom`.

use crate::reader::{Damage, Inside, ReadInside, ReadProblem};
use booty_proto::System;
use booty_rom::header::{Header, Version};
use std::{fs::File, path::Path};

pub struct RomReader;

impl ReadInside for RomReader {
    fn read(&self, path: &Path) -> Result<Inside, ReadProblem> {
        let file = booty_rom::identify(&mut File::open(path)?)?;
        if file.size < Header::LENGTH as u64 {
            return Err(Damage::CutShort.into());
        }
        let mut inside = Inside::default();
        if let Some(label) = file.naomi {
            inside.system = Some(match label.version {
                Version::Naomi1 => System::Naomi,
                Version::Naomi2 => System::Naomi2,
            });
            inside.titles = label.titles.into_iter().filter(|title| !title.is_empty()).collect();
            inside.titles.dedup();
            let serial = String::from_utf8_lossy(&label.serial);
            inside.serial = Some(serial.trim_matches([' ', '\0']).to_owned()).filter(|serial| !serial.is_empty());
        }
        if let Some(original) = file.atomiswave {
            inside.system = Some(System::Atomiswave);
            inside.titles.extend(original.title);
        }
        Ok(inside)
    }
}
