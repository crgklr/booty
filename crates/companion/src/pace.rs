//! How long the rest will take, from how it has gone so far. Says nothing until that is worth saying.

use std::time::Duration;

/// Before this much time has passed, any answer would be a guess.
const FIRST: Duration = Duration::from_secs(4);

#[derive(Debug, Default)]
pub struct Pace {
    start: Option<(Duration, u64)>,
    last: u64,
}

impl Pace {
    /// Takes in how much is done by now, and gives the time left.
    pub fn left(&mut self, now: Duration, done: u64, total: u64) -> Option<Duration> {
        if self.start.is_none() || done < self.last {
            self.start = Some((now, done));
        }
        self.last = done;
        let (began, before) = self.start?;
        let time = now.saturating_sub(began);
        let went = done - before;
        if time < FIRST || went == 0 || done >= total {
            return None;
        }
        Some(time.mul_f64((total - done) as f64 / went as f64))
    }
}

/// Whole minutes, or in the last minute seconds in fives, so the number does not flicker.
pub fn minutes_and_seconds(left: Option<Duration>) -> (i32, i32) {
    let seconds = left.map_or(0, |l| l.as_secs().max(1));
    if seconds > 55 { (seconds.div_ceil(60).min(999) as i32, 0) } else { (0, seconds.next_multiple_of(5) as i32) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn it_waits_before_it_says_anything() {
        let mut pace = Pace::default();
        assert_eq!(pace.left(S(10), 0, 100), None);
        assert_eq!(pace.left(S(12), 20, 100), None);
        assert_eq!(pace.left(S(20), 50, 100), Some(S(10)));
        assert_eq!(pace.left(S(30), 100, 100), None);
    }

    #[test]
    fn work_that_goes_on_from_the_middle_is_not_taken_for_fast() {
        let mut pace = Pace::default();
        pace.left(S(0), 900, 1000);
        assert_eq!(pace.left(S(10), 950, 1000), Some(S(10)));
    }

    #[test]
    fn a_new_part_of_the_work_starts_over() {
        let mut pace = Pace::default();
        pace.left(S(0), 0, 100);
        pace.left(S(10), 100, 100);
        assert_eq!(pace.left(S(11), 0, 100), None);
        assert_eq!(pace.left(S(16), 50, 100), Some(S(5)));
    }

    #[test]
    fn the_words_get_round_numbers() {
        assert_eq!(minutes_and_seconds(None), (0, 0));
        assert_eq!(minutes_and_seconds(Some(S(0))), (0, 5));
        assert_eq!(minutes_and_seconds(Some(S(52))), (0, 55));
        assert_eq!(minutes_and_seconds(Some(S(61))), (2, 0));
    }
}
