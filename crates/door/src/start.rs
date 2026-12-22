//! Writes down how the start goes, one line for each step, so that a slow one can be found from the log alone.
//!
//! Each line says how long ago the program was started, how much of that its threads were working, and how much the
//! card had to give. Much waiting with little work means the card, or the hardware, was the slow one.

use std::{fs, sync::OnceLock, time::Duration};

/// Linux counts a program's times in these.
const TICKS: u64 = 100;

/// Says that a step of the start is done. Reads only what the kernel keeps in memory.
pub fn reached(step: &str) {
    match so_far() {
        Some((since, worked, read)) => log::info!(
            "start: {step}, {:.2} s after the program began ({:.2} s of work, {:.1} MB from the card)",
            since.as_secs_f32(),
            worked.as_secs_f32(),
            read as f32 / 1e6
        ),
        None => log::info!("start: {step}"),
    }
}

/// The same, for a step that may come again later and is only of interest once.
pub fn reached_once(done: &OnceLock<()>, step: &str) {
    if done.set(()).is_ok() {
        reached(step);
    }
}

fn so_far() -> Option<(Duration, Duration, u64)> {
    let (began, worked) = times(&fs::read_to_string("/proc/self/stat").ok()?)?;
    let up: f64 = fs::read_to_string("/proc/uptime").ok()?.split(' ').next()?.parse().ok()?;
    let up = Duration::try_from_secs_f64(up).ok()?;
    let read = fs::read_to_string("/proc/self/io").ok()?;
    let read = read.lines().find_map(|line| line.strip_prefix("read_bytes: ")?.parse().ok())?;
    Some((up.saturating_sub(began), worked, read))
}

/// When the program began, counted from when the computer did, and how long its threads have worked.
fn times(stat: &str) -> Option<(Duration, Duration)> {
    // The program's name comes first, in brackets, and may hold anything.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let ticks = |n: usize| Some(Duration::from_millis(fields.get(n)?.parse::<u64>().ok()?.checked_mul(1000 / TICKS)?));
    Some((ticks(19)?, ticks(11)? + ticks(12)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_numbers_are_read_right() {
        let stat = "812 (a (b) c) S 1 812 812 0 -1 4194560 9 0 7 0 412 33 0 0 20 0 9 0 1258 300 4 184 1 1 0";
        assert_eq!(times(stat), Some((Duration::from_millis(12580), Duration::from_millis(4450))));
        assert_eq!(times("nonsense"), None);
        let (since, _, _) = so_far().unwrap();
        assert!(since < Duration::from_secs(3600));
    }
}
