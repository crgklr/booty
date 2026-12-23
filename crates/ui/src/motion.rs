//! How things move: springs that can be redirected at any moment without a jump.
//!
//! Everything keeps its speed when its target changes, so a new touch always takes over mid-flight.
//! Steps are a fixed length, so motion is the same at any frame rate and cannot blow up after a stall.

use std::time::Duration;

const STEP: f32 = 1.0 / 240.0;

/// Splits a frame into fixed steps. A long stall is cut short: better to slow down than to jump.
#[derive(Debug, Default)]
pub struct Clock {
    left: f32,
}

impl Clock {
    pub fn steps(&mut self, frame: Duration) -> impl Iterator<Item = f32> + use<> {
        self.left += frame.as_secs_f32().min(0.05);
        let steps = (self.left / STEP).floor();
        self.left -= steps * STEP;
        std::iter::repeat_n(STEP, steps as usize)
    }
}

/// How a spring feels. `speed` is how hard it pulls; `damping` is 1 for no overshoot, less for some.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feel {
    pub speed: f32,
    pub damping: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub at: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Spring {
    pub fn resting(at: f32) -> Self {
        Self { at, velocity: 0.0, target: at }
    }

    pub fn step(&mut self, dt: f32, feel: Feel) {
        let pull = feel.speed * feel.speed * (self.target - self.at);
        let drag = 2.0 * feel.damping * feel.speed * self.velocity;
        self.velocity += (pull - drag) * dt;
        self.at += self.velocity * dt;
    }

    /// Comes to rest exactly on the target once it is `near` enough and slow.
    pub fn settle(&mut self, near: f32) -> bool {
        let still = (self.target - self.at).abs() < near && self.velocity.abs() < near * 20.0;
        if still {
            *self = Self::resting(self.target);
        }
        still
    }
}

/// The speed of a finger, from its last few movements.
#[derive(Debug, Default)]
pub struct Finger {
    trail: Vec<(Duration, f32)>,
}

impl Finger {
    /// Only this much of the movement counts, so a finger that stops before lifting throws nothing.
    const MEMORY: Duration = Duration::from_millis(80);

    pub fn down(&mut self, now: Duration, x: f32) {
        self.trail.clear();
        self.trail.push((now, x));
    }

    pub fn moved(&mut self, now: Duration, x: f32) {
        self.trail.push((now, x));
        self.forget(now);
    }

    /// Pixels a second at the moment of lifting.
    pub fn up(&mut self, now: Duration) -> f32 {
        self.forget(now);
        let (Some(first), Some(last)) = (self.trail.first(), self.trail.last()) else { return 0.0 };
        let time = last.0.saturating_sub(first.0).as_secs_f32();
        if time < 0.004 { 0.0 } else { (last.1 - first.1) / time }
    }

    fn forget(&mut self, now: Duration) {
        self.trail.retain(|(at, _)| now.saturating_sub(*at) <= Self::MEMORY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_spring_arrives_and_rests() {
        let mut spring = Spring { target: 100.0, ..Spring::resting(0.0) };
        for _ in 0..480 {
            spring.step(STEP, Feel { speed: 26.0, damping: 0.75 });
        }
        assert!(spring.settle(0.1));
        assert_eq!(spring, Spring::resting(100.0));
    }

    #[test]
    fn changing_the_target_keeps_position_and_speed() {
        let mut spring = Spring { target: 100.0, ..Spring::resting(0.0) };
        (0..20).for_each(|_| spring.step(STEP, Feel { speed: 26.0, damping: 1.0 }));
        let before = spring;
        spring.target = -50.0;
        spring.step(STEP, Feel { speed: 26.0, damping: 1.0 });
        assert!((spring.at - before.at).abs() < before.velocity.abs() * STEP * 1.5);
    }

    #[test]
    fn motion_does_not_depend_on_the_frame_rate() {
        let run = |frame: Duration, frames: u32| {
            let (mut clock, mut spring) = (Clock::default(), Spring { target: 1.0, ..Spring::resting(0.0) });
            for _ in 0..frames {
                for dt in clock.steps(frame) {
                    spring.step(dt, Feel { speed: 12.0, damping: 1.0 });
                }
            }
            spring.at
        };
        assert!((run(MS(10), 12) - run(MS(40), 3)).abs() < 0.03);
    }

    #[test]
    fn a_stall_never_becomes_a_jump() {
        assert!(Clock::default().steps(Duration::from_secs(9)).count() <= 12);
    }

    #[test]
    fn a_flick_has_its_true_speed_and_a_pause_has_none() {
        let mut finger = Finger::default();
        finger.down(MS(0), 500.0);
        (1..=5).for_each(|n| finger.moved(MS(n * 10), 500.0 - 10.0 * n as f32));
        assert!((finger.up(MS(52)) + 1000.0).abs() < 1.0);
        finger.down(MS(100), 500.0);
        finger.moved(MS(120), 300.0);
        assert_eq!(finger.up(MS(400)), 0.0);
    }
}
