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

/// Most level changes one line can hold: the start, three sync pulses and
/// four spots give at most fifteen stretches.
pub const MAX_EDGES: usize = 16;

/// Output level of the summer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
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
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct Edge {
    #[id(1)]
    pub offset: u64,
    #[id(2)]
    pub level: Level,
}

impl Edge {
    /// What an entry past the last edge holds.
    const UNUSED: Self = Self {
        offset: 0,
        level: Level::Background,
    };
}

/// One line of composite video as level changes. A console without power
/// sends nothing: the list is empty.
#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
pub struct LineVideo {
    #[id(1)]
    edges: [Edge; MAX_EDGES],
    #[id(2)]
    len: u8,
}

impl LineVideo {
    /// No card in the slot: no signal.
    pub const NO_SIGNAL: Self = Self {
        edges: [Edge::UNUSED; MAX_EDGES],
        len: 0,
    };

    /// The level changes of the line, in time order. The first one, when
    /// present, is at offset zero.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges[..usize::from(self.len).min(MAX_EDGES)]
    }

    /// Whether this is a line [`Self::compose`] can produce: it starts at
    /// offset zero, its edges are in order inside the line, each changes the
    /// level, and the unused entries are clear.
    #[must_use]
    pub fn is_valid(&self, line_ticks: u64) -> bool {
        let len = usize::from(self.len);
        if len == 0 || len > MAX_EDGES {
            return false;
        }
        let (used, unused) = self.edges.split_at(len);
        used[0].offset == 0
            && used[len - 1].offset < line_ticks
            && used
                .windows(2)
                .all(|pair| pair[0].offset < pair[1].offset && pair[0].level != pair[1].level)
            && unused.iter().all(|edge| *edge == Edge::UNUSED)
    }

    /// Mix the sync pulses and the lit segments that fall inside `line`.
    /// All windows are in absolute ticks. The sync pulses are the
    /// horizontal one, the vertical one of the current field and the
    /// vertical one of the next field, which can open inside this line.
    ///
    /// Sync wins over a spot, and the pulses merge: the summer has two sync
    /// inputs and nothing that cuts the vertical pulse at line rate, so a
    /// horizontal pulse inside it leaves no mark (U-4241).
    #[must_use]
    pub fn compose(line: Window, sync: &[Window; 3], spots: &[Window; 4]) -> Self {
        let mut video = Self::NO_SIGNAL;
        if line.is_empty() {
            return video;
        }

        // Every instant inside the line where the level may change.
        let mut points = [line.end; 14];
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
            let changed = video.edges().last().is_none_or(|edge| edge.level != level);
            if changed && usize::from(video.len) < MAX_EDGES {
                video.edges[usize::from(video.len)] = Edge {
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
    use super::{Edge, Level, LineVideo, MAX_EDGES};
    use crate::timing::Window;

    #[test]
    fn sync_then_background_then_merged_spots() {
        let line = Window::new(1_000, 2_000);
        let sync = [Window::new(1_000, 1_050), Window::EMPTY, Window::EMPTY];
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

    #[test]
    fn a_line_with_every_window_apart_fits_the_edge_list() {
        let line = Window::new(0, 1_000);
        let at = |n: u64| Window::new(n * 100 + 50, n * 100 + 90);
        let video = LineVideo::compose(line, &[at(0), at(1), at(2)], &[at(3), at(4), at(5), at(6)]);
        assert_eq!(video.edges().len(), 15);
        assert!(video.edges().len() < MAX_EDGES);
    }

    #[test]
    fn a_horizontal_pulse_inside_the_vertical_pulse_leaves_no_mark() {
        let line = Window::new(1_000, 2_000);
        let sync = [
            Window::new(1_000, 1_050),
            Window::new(0, 5_000),
            Window::EMPTY,
        ];
        let spots = [
            Window::new(1_300, 1_400),
            Window::EMPTY,
            Window::EMPTY,
            Window::EMPTY,
        ];
        let video = LineVideo::compose(line, &sync, &spots);
        assert_eq!(
            video.edges(),
            [Edge {
                offset: 0,
                level: Level::Sync
            }]
        );
    }
}
