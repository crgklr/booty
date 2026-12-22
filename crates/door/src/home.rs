//! Home: Booty's column, and the owner's systems with one pulled out.

use crate::motion::{Clock, Feel, Spring};
use std::time::Duration;

/// Left edge of the systems, after Booty's own column.
pub const LEFT: f32 = 160.0;
const WIDTH: f32 = 1120.0;
/// Width of the pulled-out system: Craig's whole painting, 768 x 512.
pub const PULLED: f32 = 768.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub x: f32,
    pub width: f32,
    /// 0 closed, 1 pulled out.
    pub open: f32,
}

#[derive(Debug)]
pub struct Home {
    pulled: usize,
    edges: Vec<Spring>,
    /// 1 before Home slides in after the splash, 0 in place.
    arriving: Spring,
    clock: Clock,
    moving: bool,
}

impl Home {
    pub fn new(systems: usize) -> Self {
        let edges = edges(systems, 0).into_iter().map(Spring::resting).collect();
        Self { pulled: 0, edges, arriving: Spring::resting(0.0), clock: Clock::default(), moving: false }
    }

    /// Slides in over the splash.
    pub fn arrive(&mut self) {
        self.arriving = Spring { target: 0.0, ..Spring::resting(1.0) };
        self.moving = true;
    }

    pub fn arriving(&self) -> f32 {
        self.arriving.at.max(0.0)
    }

    pub fn pulled(&self) -> usize {
        self.pulled
    }

    pub fn pull(&mut self, system: usize) {
        let systems = self.edges.len().saturating_sub(1);
        if system < systems {
            self.pulled = system;
            for (edge, target) in self.edges.iter_mut().zip(edges(systems, system)) {
                edge.target = target;
            }
            self.moving = true;
        }
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    pub fn places(&self) -> impl Iterator<Item = Place> {
        let closed = closed_width(self.edges.len().saturating_sub(1));
        self.edges.windows(2).map(move |pair| {
            let width = pair[1].at - pair[0].at;
            Place { x: pair[0].at, width, open: ((width - closed) / (PULLED - closed)).clamp(0.0, 1.0) }
        })
    }

    pub fn frame(&mut self, frame: Duration) {
        for dt in self.clock.steps(frame) {
            self.arriving.step(dt, Feel { speed: 11.0, damping: 1.0 });
            for edge in &mut self.edges {
                edge.step(dt, Feel { speed: 26.0, damping: 0.74 });
            }
        }
        let mut still = self.arriving.settle(0.0005);
        for edge in &mut self.edges {
            still &= edge.settle(0.2);
        }
        self.moving = !still;
    }
}

/// Width of each system that is not pulled out.
pub fn closed_width(systems: usize) -> f32 {
    if systems < 2 { 0.0 } else { (WIDTH - PULLED) / (systems - 1) as f32 }
}

fn edges(systems: usize, pulled: usize) -> Vec<f32> {
    // A cabinet owner with one system has nothing to pull out, so it takes the whole width.
    if systems < 2 {
        return (0..=systems).map(|n| LEFT + n as f32 * WIDTH).collect();
    }
    let closed = closed_width(systems);
    let place = |n: usize| LEFT + n as f32 * closed + if n > pulled { PULLED - closed } else { 0.0 };
    (0..=systems).map(|n| place(n).round()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rest_share_what_the_painting_leaves() {
        assert_eq!(edges(5, 0), [160.0, 928.0, 1016.0, 1104.0, 1192.0, 1280.0]);
        assert_eq!(edges(5, 2), [160.0, 248.0, 336.0, 1104.0, 1192.0, 1280.0]);
        assert_eq!(edges(2, 1), [160.0, 512.0, 1280.0]);
        assert_eq!(edges(1, 0), [160.0, 1280.0]);
        assert_eq!(edges(0, 0), [160.0]);
        assert_eq!(edges(4, 1).last(), Some(&1280.0));
    }

    #[test]
    fn pulling_out_another_system_can_change_its_mind() {
        let mut home = Home::new(5);
        home.pull(3);
        (0..8).for_each(|_| home.frame(Duration::from_millis(16)));
        home.pull(1);
        (0..150).for_each(|_| home.frame(Duration::from_millis(16)));
        assert!(!home.moving());
        let open: Vec<f32> = home.places().map(|p| p.open).collect();
        assert_eq!(open, [0.0, 1.0, 0.0, 0.0, 0.0]);
        home.pull(9);
        assert_eq!(home.pulled(), 1, "there is no tenth system");
    }
}
