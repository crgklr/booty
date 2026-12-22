//! The frame counter, there when BOOTY_FPS is set: a line on the screen once a second, and one in the log for each
//! move and each stay on a screen, with its slowest frames and what was going on in them.
//!
//! Times come in threes: for half of the frames, for 95 of 100, and the worst.

use std::time::{Duration, Instant};

/// A stay on one screen is written down this often while it lasts.
const LONG: Duration = Duration::from_secs(10);
/// How many of the slowest frames are described.
const SLOWEST: usize = 3;
/// A frame is worth describing from here on: three times as long as the screen takes to show one.
const SLOW: Duration = Duration::from_millis(50);

pub struct Meter {
    /// What is on screen, and whether it is moving. Frames are counted together for as long as this stays the same.
    scene: (String, bool),
    all: Count,
    second: Count,
    /// The end of the frame before this one, if this one was due right after it.
    last: Option<Instant>,
    began: Instant,
    /// What the door did for the frame to come, besides drawing it.
    notes: Vec<String>,
    worked: Duration,
    touched: Option<Instant>,
}

struct Count {
    since: Instant,
    frames: Vec<Duration>,
    drawing: Vec<Duration>,
    clip: u32,
    slowest: Vec<Slow>,
    answer: Option<Duration>,
}

struct Slow {
    time: Duration,
    text: String,
}

/// What there is to say after a frame.
#[derive(Default)]
pub struct Report {
    pub screen: Option<String>,
    pub log: Option<String>,
}

impl Meter {
    pub fn from_environment() -> Option<Self> {
        std::env::var_os("BOOTY_FPS").map(|_| Self::new(Instant::now()))
    }

    fn new(now: Instant) -> Self {
        Self {
            scene: Default::default(),
            all: Count::new(now),
            second: Count::new(now),
            last: None,
            began: now,
            notes: Vec::new(),
            worked: Duration::ZERO,
            touched: None,
        }
    }

    /// Something that may make the coming frame slow.
    pub fn note(&mut self, what: String) {
        self.notes.push(what);
    }

    /// Time the door's own code took for the coming frame.
    pub fn worked(&mut self, time: Duration) {
        self.worked += time;
    }

    pub fn clip_frame(&mut self) {
        self.all.clip += 1;
        self.second.clip += 1;
    }

    /// A finger did something. The next frame is the answer to it.
    pub fn touched(&mut self, now: Instant) {
        self.touched.get_or_insert(now);
    }

    pub fn before(&mut self, now: Instant) {
        self.began = now;
    }

    /// Notes that a frame of this scene is drawn. `more` says that another is due at once.
    pub fn after(&mut self, now: Instant, scene: (&str, bool), more: bool) -> Report {
        let mut report = Report::default();
        if (self.scene.0.as_str(), self.scene.1) != scene || now - self.all.since > LONG {
            report.log = self.all.told(&self.scene, now);
            self.all = Count::new(self.last.unwrap_or(self.began));
            self.scene = (scene.0.to_owned(), scene.1);
        }
        let draw = now - self.began;
        let (notes, worked) = (std::mem::take(&mut self.notes), std::mem::take(&mut self.worked));
        // The first frame after a rest is timed from its own work: what came before was waiting for something to do.
        let time = self.last.map_or(draw + worked, |last| now - last);
        // A touch that changed nothing was not waiting for a frame.
        let answer = self.touched.take().map(|at| now - at).filter(|wait| *wait < Duration::from_secs(1));
        for count in [&mut self.all, &mut self.second] {
            count.frames.push(time);
            count.drawing.push(draw);
            count.answer = count.answer.max(answer);
        }
        if time >= SLOW {
            self.all.slow(time, || {
                let what = if notes.is_empty() { String::new() } else { format!(": {}", notes.join(", ")) };
                format!("{} ms (door {}, draw {}{what})", ms(time), ms(worked), ms(draw))
            });
        }
        self.last = more.then_some(now);
        if now - self.second.since >= Duration::from_secs(1) {
            report.screen = Some(self.second.numbers(now));
            self.second = Count::new(now);
        }
        report
    }
}

impl Count {
    fn new(since: Instant) -> Self {
        Self { since, frames: Vec::new(), drawing: Vec::new(), clip: 0, slowest: Vec::new(), answer: None }
    }

    fn slow(&mut self, time: Duration, text: impl FnOnce() -> String) {
        if self.slowest.len() < SLOWEST || self.slowest.iter().any(|s| s.time < time) {
            self.slowest.push(Slow { time, text: text() });
            self.slowest.sort_by_key(|s| std::cmp::Reverse(s.time));
            self.slowest.truncate(SLOWEST);
        }
    }

    fn numbers(&mut self, now: Instant) -> String {
        let seconds = (now - self.since).as_secs_f32().max(0.001);
        format!(
            "{:.0} frames, gap {}, draw {}, clip {:.0}",
            self.frames.len() as f32 / seconds,
            thirds(&mut self.frames),
            thirds(&mut self.drawing),
            self.clip as f32 / seconds,
        )
    }

    /// `None` for a glimpse with nothing slow in it.
    fn told(&mut self, scene: &(String, bool), now: Instant) -> Option<String> {
        if self.frames.is_empty() || self.frames.len() < 5 && self.slowest.is_empty() {
            return None;
        }
        let seconds = (now - self.since).as_secs_f32();
        let (screen, moving) = (&scene.0, if scene.1 { "moving" } else { "still" });
        let mut text = format!("frames: {screen} {moving} for {seconds:.1} s, {} a second", self.numbers(now));
        if let Some(answer) = self.answer {
            text += &format!(", touch drawn within {} ms", ms(answer));
        }
        if !self.slowest.is_empty() {
            let slowest: Vec<&str> = self.slowest.iter().map(|s| s.text.as_str()).collect();
            text += &format!("; slowest {}", slowest.join(", "));
        }
        Some(text)
    }
}

fn thirds(times: &mut [Duration]) -> String {
    times.sort();
    let part = |share: f32| times.get(((times.len() as f32 * share) as usize).min(times.len().saturating_sub(1)));
    let [half, most, worst] = [0.5, 0.95, 1.0].map(|share| ms(part(share).copied().unwrap_or_default()));
    format!("{half} / {most} / {worst} ms")
}

fn ms(time: Duration) -> u128 {
    (time.as_micros() + 500) / 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(20);

    /// Draws frames one after another and gives back what went to the log.
    fn draw(meter: &mut Meter, now: &mut Instant, frames: usize, scene: (&str, bool)) -> Vec<String> {
        let mut logged = Vec::new();
        for _ in 0..frames {
            meter.before(*now + FRAME / 2);
            *now += FRAME;
            logged.extend(meter.after(*now, scene, true).log);
        }
        logged
    }

    #[test]
    fn a_move_is_one_line_with_its_slowest_frame() {
        let mut now = Instant::now();
        let mut meter = Meter::new(now);
        assert!(draw(&mut meter, &mut now, 30, ("Shelf", true)).is_empty());
        meter.touched(now);
        meter.note("2 pictures".into());
        meter.worked(Duration::from_millis(7));
        now += Duration::from_millis(100);
        draw(&mut meter, &mut now, 10, ("Shelf", true));
        let logged = draw(&mut meter, &mut now, 1, ("Shelf", false));
        assert_eq!(logged.len(), 1);
        let line = &logged[0];
        assert!(line.starts_with("frames: Shelf moving for 0.9 s"), "{line}");
        assert!(line.contains("gap 20 / 20 / 120 ms"), "{line}");
        assert!(line.contains("touch drawn within 120 ms"), "{line}");
        assert!(line.ends_with("slowest 120 ms (door 7, draw 10: 2 pictures)"), "{line}");
    }

    #[test]
    fn a_long_stay_is_written_down_now_and_then_and_a_rest_is_not_a_slow_frame() {
        let mut now = Instant::now();
        let mut meter = Meter::new(now);
        assert_eq!(draw(&mut meter, &mut now, 1200, ("Page", false)).len(), 2);
        meter.after(now, ("Page", false), false);
        now += Duration::from_secs(3);
        meter.before(now);
        meter.after(now + FRAME, ("Page", false), true);
        assert!(meter.all.slowest.is_empty());
    }
}
