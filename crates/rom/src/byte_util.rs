//! Reordering the bytes of ROM chip dumps.
//! Ported from arcadeutils 0.1.11 `binary.py` by DragonMinded (public domain).

use crate::error::{Error, Result};

/// Turns every group of `size` bytes around.
fn swap(data: &[u8], size: usize) -> Result<Vec<u8>> {
    if !data.len().is_multiple_of(size) {
        return Err(Error::Index("list index"));
    }
    Ok(data.chunks(size).flat_map(|group| group.iter().rev().copied()).collect())
}

pub fn byteswap(data: &[u8]) -> Result<Vec<u8>> {
    swap(data, 2)
}

pub fn wordswap(data: &[u8]) -> Result<Vec<u8>> {
    swap(data, 4)
}

/// Two bytes from one, two from the other, for as long as `upper` lasts.
pub fn combine_16bit_halves(upper: &[u8], lower: &[u8]) -> Vec<u8> {
    let mut lower = lower.chunks(2);
    upper.chunks(2).flat_map(|upper| [upper, lower.next().unwrap_or_default()].concat()).collect()
}

pub fn split_16bit_halves(data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let half = |from: usize| data.chunks(4).flat_map(|group| group.iter().skip(from).take(2).copied()).collect();
    (half(0), half(2))
}

/// One byte from one, one from the other, for as long as `upper` lasts.
pub fn combine_8bit_halves(upper: &[u8], lower: &[u8]) -> Result<Vec<u8>> {
    if lower.len() < upper.len() {
        return Err(Error::Index("index"));
    }
    Ok(upper.iter().zip(lower).flat_map(|(&upper, &lower)| [upper, lower]).collect())
}

pub fn split_8bit_halves(data: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let half = |from: usize| data.iter().skip(from).step_by(2).copied().collect();
    (half(0), half(1))
}
