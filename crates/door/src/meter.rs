//! The frame counter, shown when BOOTY_FPS is set. Its times are for half of the frames, for 95 of 100, and the worst.

use std::time::{Duration, Instant};

/// A pause this long means nothing was moving, not that a frame was late.
const PAUSE: Duration = Duration::from_millis(250);

pub struct Meter {
    since: Instant,
    began: Instant,
    last: Option<Instant>,
    gaps: Vec<Duration>,
    drawing: Vec<Duration>,
    clip_frames: u32,
}

impl Meter {
    pub fn from_environment() -> Option<Self> {
        std::env::var_os("BOOTY_FPS")?;
        let now = Instant::now();
        Some(Self { since: now, began: now, last: None, gaps: Vec::new(), drawing: Vec::new(), clip_frames: 0 })
    }

    pub fn clip_frame(&mut self) {
        self.clip_frames += 1;
    }

    pub fn before(&mut self) {
        let now = Instant::now();
        if let Some(gap) = self.last.map(|last| now - last).filter(|gap| *gap < PAUSE) {
            self.gaps.push(gap);
        }
        self.last = Some(now);
        self.began = now;
    }

    /// Notes that a frame is drawn. Once a second, says how it is going.
    pub fn after(&mut self) -> Option<String> {
        self.drawing.push(self.began.elapsed());
        let time = self.since.elapsed();
        if time < Duration::from_secs(1) {
            return None;
        }
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        self.gaps.sort();
        self.drawing.sort();
        let part = |all: &[Duration], share: f32| {
            all.get(((all.len() as f32 * share) as usize).min(all.len().saturating_sub(1))).copied().unwrap_or_default()
        };
        let text = format!(
            "{:.0} frames, gap {:.0} / {:.0} / {:.0} ms, draw {:.1} / {:.1} / {:.1} ms, clip {:.0}",
            self.drawing.len() as f32 / time.as_secs_f32(),
            ms(part(&self.gaps, 0.5)),
            ms(part(&self.gaps, 0.95)),
            ms(part(&self.gaps, 1.0)),
            ms(part(&self.drawing, 0.5)),
            ms(part(&self.drawing, 0.95)),
            ms(part(&self.drawing, 1.0)),
            self.clip_frames as f32 / time.as_secs_f32(),
        );
        (self.since, self.clip_frames) = (Instant::now(), 0);
        self.gaps.clear();
        self.drawing.clear();
        Some(text)
    }
}
