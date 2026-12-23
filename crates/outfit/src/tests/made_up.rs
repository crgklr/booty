//! Games, pictures and clips that are nobody's.

use booty_rom::header::{Executable, Header, Region, Section};
use openh264::{
    encoder::Encoder,
    formats::{RgbSliceU8, YUVBuffer},
};
use std::io::Write;

pub fn sha1(data: &[u8]) -> String {
    let sum = booty_rom::sha1(&mut std::io::Cursor::new(data)).unwrap();
    sum.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A game file with this title inside. `seed` makes it differ from another with the same title.
pub fn game(title: &str, size: usize, seed: u8) -> Vec<u8> {
    let mut header = Header::default();
    let section = Section { offset: 0x1000, length: 0x1000, load_address: 0x0C02_1000 };
    header.set_main_executable(&Executable { entrypoint: 0x0C02_1000, sections: vec![section] }).unwrap();
    header.set_names(&Region::ALL.into_iter().map(|region| (region, title.to_owned())).collect()).unwrap();
    let mut data = header.data().to_vec();
    data.extend((data.len()..size).map(|n| (n as u8).wrapping_mul(31).wrapping_add((n >> 8) as u8) ^ seed));
    data
}

pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn stripes(width: usize, height: usize, seed: usize) -> Vec<u8> {
    let color = |n: usize| [(n * 3 + seed * 40) as u8 | 64, (n / width * 5) as u8 | 64, 160];
    (0..width * height).flat_map(color).collect()
}

pub fn jpeg(width: u16, height: u16, seed: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let rgb = stripes(width.into(), height.into(), seed);
    jpeg_encoder::Encoder::new(&mut out, 80).encode(&rgb, width, height, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

/// The start of a PNG, which is as much as anything here reads of one.
pub fn png(width: u32, height: u32, seed: u8) -> Vec<u8> {
    let sides = [width.to_be_bytes(), height.to_be_bytes()].concat();
    [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &sides, &[8, 2, 0, 0, 0], &[seed; 5000]].concat()
}

fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let inside = parts.concat();
    [&(inside.len() as u32 + 8).to_be_bytes()[..], name, &inside].concat()
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|n| n.to_be_bytes()).collect()
}

/// Two seconds of 64 by 48 in four pictures, each a key. `dark` makes them black.
pub fn clip(seed: usize, dark: bool) -> Vec<u8> {
    let (mut setup, mut pictures) = ([Vec::new(), Vec::new()], Vec::new());
    for n in 0..4 {
        let rgb = if dark { vec![0; 64 * 48 * 3] } else { stripes(64, 48, seed + n) };
        let mut encoder = Encoder::new().unwrap();
        let stream = encoder.encode(&YUVBuffer::from_rgb8_source(RgbSliceU8::new(&rgb, (64, 48)))).unwrap().to_vec();
        let mut picture = Vec::new();
        for piece in split(&stream) {
            match piece[0] & 0x1F {
                7 => setup[0] = piece,
                8 => setup[1] = piece,
                _ => picture.extend([&(piece.len() as u32).to_be_bytes()[..], &piece].concat()),
            }
        }
        pictures.push(picture);
    }
    let start = boxed(b"ftyp", &[b"isom\0\0\0\0isom"]);
    let set = |data: &[u8]| [&(data.len() as u16).to_be_bytes()[..], data].concat();
    let config = boxed(b"avcC", &[&[1, 66, 0, 40, 0xFF, 0xE1], &set(&setup[0]), &[1], &set(&setup[1])]);
    let mut entry = vec![0; 78];
    entry[25] = 64;
    entry[27] = 48;
    let sizes: Vec<u32> = pictures.iter().map(|p| p.len() as u32).collect();
    let table = boxed(
        b"stbl",
        &[
            &boxed(b"stsd", &[&words(&[0, 1]), &boxed(b"avc1", &[&entry, &config])]),
            &boxed(b"stts", &[&words(&[0, 1, 4, 500])]),
            &boxed(b"stsc", &[&words(&[0, 1, 1, 4, 1])]),
            &boxed(b"stsz", &[&words(&[0, 0, 4]), &words(&sizes)]),
            &boxed(b"stco", &[&words(&[0, 1, start.len() as u32 + 8])]),
        ],
    );
    let clock = words(&[0, 0, 0, 1000, 2000]);
    let media =
        boxed(b"mdia", &[&boxed(b"mdhd", &[&clock]), &boxed(b"hdlr", &[&[0; 8], b"vide"]), &boxed(b"minf", &[&table])]);
    let index = boxed(b"moov", &[&boxed(b"mvhd", &[&clock]), &boxed(b"trak", &[&media])]);
    [start, boxed(b"mdat", &[&pictures.concat()]), index].concat()
}

/// The pieces of a stream with start marks.
fn split(stream: &[u8]) -> Vec<Vec<u8>> {
    let marks: Vec<usize> =
        (0..stream.len().saturating_sub(3)).filter(|&n| stream[n..].starts_with(&[0, 0, 1])).collect();
    let ends =
        marks.iter().skip(1).map(|&next| if stream[next - 1] == 0 { next - 1 } else { next }).chain([stream.len()]);
    marks.iter().zip(ends).map(|(&from, to)| stream[from + 3..to].to_vec()).collect()
}
