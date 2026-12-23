// SPDX-License-Identifier: MPL-2.0
//! Summer module 703496: the composite signal of one line.
//!
//! The summer joins, with diodes, the two sync pulses and the four spot
//! signals into one output of about 0.8 V (service manual 6500-1, 6500-8).
//! The picture is white spots on a dark grey background (6500-2).
//!
//! 1. Three levels are enough: sync, background and spot. The four spot
//!    inputs go through wire links of equal value, and a diode OR does not
//!    add, so overlapping spots are no brighter than one (U-4250).
//! 2. No blanking, equalising or serration pulses were found on the
//!    schematic. During the vertical sync pulse the line is at sync level
//!    (U-4241).
//! 3. While a sync pulse is active it wins over a spot. Which one wins on
//!    the real summer is not established (U-4241, U-4250).
//! 4. The output is a list of level changes at tick resolution, not
//!    pixels: the console has no dot clock (plan decision D6).

use crate::timing::Window;

/// Most level changes one line can hold: the start, two sync pulses and
/// four spots give at most thirteen stretches.
pub const MAX_EDGES: usize = 16;

/// Output level of the summer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Level {
    /// Sync tip.
    Sync = 0,
    /// The dark grey that lights a screen overlay.
    #[default]
    Background = 1,
    /// A lit spot.
    Spot = 2,
}

/// The level from `offset` ticks after the line start until the next edge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Edge {
    pub offset: u64,
    pub level: Level,
}

/// One line of composite video as level changes. A console without power
/// sends nothing: the list is empty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineVideo {
    edges: [Edge; MAX_EDGES],
    len: usize,
}

impl LineVideo {
    /// No card in the slot: no signal.
    pub const NO_SIGNAL: Self = Self {
        edges: [Edge {
            offset: 0,
            level: Level::Background,
        }; MAX_EDGES],
        len: 0,
    };

    /// The level changes of the line, in time order. The first one, when
    /// present, is at offset zero.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges[..self.len]
    }

    /// Mix the sync pulses and the lit segments that fall inside `line`.
    /// All windows are in absolute ticks.
    #[must_use]
    pub fn compose(line: Window, sync: &[Window; 2], spots: &[Window; 4]) -> Self {
        let mut video = Self::NO_SIGNAL;
        if line.is_empty() {
            return video;
        }

        // Every instant inside the line where the level may change.
        let mut points = [line.end; 12];
        let mut count = 0;
        for window in sync.iter().chain(spots.iter()) {
            for at in [window.start, window.end] {
                if !window.is_empty() && at > line.start && at < line.end {
                    points[count] = at;
                    count += 1;
                }
            }
        }
        points[..count].sort_unstable();

        let mut from = line.start;
        for to in points[..count].iter().copied().chain([line.end]) {
            if to == from {
                continue;
            }
            let level = if sync.iter().any(|window| window.contains(from)) {
                Level::Sync
            } else if spots.iter().any(|window| window.contains(from)) {
                Level::Spot
            } else {
                Level::Background
            };
            let changed = video.len == 0 || video.edges[video.len - 1].level != level;
            if changed && video.len < MAX_EDGES {
                video.edges[video.len] = Edge {
                    offset: from - line.start,
                    level,
                };
                video.len += 1;
            }
            from = to;
        }
        video
    }
}

#[cfg(test)]
mod tests {
    use super::{Edge, Level, LineVideo};
    use crate::timing::Window;

    #[test]
    fn sync_then_background_then_merged_spots() {
        let line = Window::new(1_000, 2_000);
        let sync = [Window::new(1_000, 1_050), Window::EMPTY];
        let mut spots = [Window::EMPTY; 4];
        spots[0] = Window::new(1_300, 1_400);
        spots[2] = Window::new(1_350, 1_500);
        let video = LineVideo::compose(line, &sync, &spots);
        let edge = |offset, level| Edge { offset, level };
        assert_eq!(
            video.edges(),
            [
                edge(0, Level::Sync),
                edge(50, Level::Background),
                edge(300, Level::Spot),
                edge(500, Level::Background),
            ]
        );
        assert!(LineVideo::NO_SIGNAL.edges().is_empty());
    }
}
