// SPDX-License-Identifier: MPL-2.0
//! Atari 2600 TIA audio on the canonical 48 kHz grid.
//!
//! The TIA closes one mono level about 31.4 kHz (twice per scanline, see
//! `top-tia` §10) and holds it until the next closure. This projection takes
//! the time-weighted mean of that held level over each output interval, in
//! integers, and repeats the result on both lanes. It does no filtering and
//! no DC removal. The level is unipolar. The canonical stream keeps that
//! offset and a host removes it (ADR-0020, Output and pacing).
//!
//! # Projection
//!
//! - Frame `i` ends on the grid edge `floor(i × H / 48,000)` in reference
//!   ticks (H is the board's ticks per second) and averages the held level
//!   over the ticks since the previous edge. Frame zero ends at power-on and
//!   has no preceding signal, so it is zero.
//! - The mean is the integer quotient `area / interval`, where `area` is
//!   the sum of level × ticks. The level never exceeds 32,767, so the mean
//!   fits a signed 16-bit sample without saturating.
//! - A level change takes effect at the start of the colour clock that
//!   closed the interval. A frame whose edge ties a change keeps the level
//!   held before it.
//! - An advance to a cut emits the frames whose edge is **strictly before**
//!   the cut. A frame whose edge is the cut waits for the next advance and
//!   keeps its partial area across the cut, so any split of a run emits the
//!   same indexed frames.
//!
//! References: ADR-0005 §4, ADR-0020 (Output and pacing), `top-tia` §10.

use top_state::pod_struct;

use crate::grid_tick;

/// Time-weighted integration of the held TIA level between PCM edges.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TiaMixer {
    at: u64,
    index: u64,
    area: u64,
    level: u16,
}

pod_struct!(TiaMixer { 1 => at: u64, 2 => index: u64, 3 => area: u64, 4 => level: u16 });

impl TiaMixer {
    pub const SILENT: Self = Self {
        at: 0,
        index: 0,
        area: 0,
        level: 0,
    };

    /// The tick up to which the level is accounted.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    /// Index of the next frame to emit.
    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub const fn level(&self) -> u16 {
        self.level
    }

    /// Integrated level × ticks since the last PCM edge.
    #[must_use]
    pub const fn partial_area(&self) -> u64 {
        self.area
    }

    #[must_use]
    pub fn next_tick(&self, hz: u64) -> u64 {
        grid_tick(self.index, hz)
    }

    /// Replace the held level from the current tick on.
    pub const fn set_level(&mut self, level: u16) {
        self.level = level;
    }

    fn hold(&mut self, to: u64) {
        debug_assert!(to >= self.at);
        self.area += u64::from(self.level) * (to - self.at);
        self.at = to;
    }

    /// Hold the level through `to` and emit each frame whose edge is before
    /// `to`, or at it when `through` is set. `emit` receives the frame index
    /// and the stereo pair.
    ///
    /// # Panics
    /// If `to` is before the tick already accounted.
    pub fn advance(
        &mut self,
        to: u64,
        hz: u64,
        through: bool,
        mut emit: impl FnMut(u64, [i16; 2]),
    ) {
        assert!(to >= self.at, "TIA mixer moved backwards");
        loop {
            let edge = self.next_tick(hz);
            if edge > to || (edge == to && !through) {
                break;
            }
            self.hold(edge);
            let start = self.index.checked_sub(1).map_or(0, |i| grid_tick(i, hz));
            let interval = (edge - start).max(1);
            let mean = i16::try_from(self.area / interval).unwrap_or(i16::MAX);
            emit(self.index, [mean; 2]);
            self.area = 0;
            self.index += 1;
        }
        self.hold(to);
    }

    /// Check mixer state against the board's tick rate.
    #[must_use]
    pub fn valid(&self, hz: u64) -> bool {
        if self.level > 32_767 {
            return false;
        }
        let Some(last) = self.index.checked_sub(1) else {
            return self.at == 0 && self.area == 0;
        };
        let start = grid_tick(last, hz);
        self.at >= start && self.at <= self.next_tick(hz) && self.area <= (self.at - start) * 32_767
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use alloc::vec::Vec;

    use super::*;

    const HZ: u64 = 161_079_525;

    fn run(mixer: &mut TiaMixer, to: u64, through: bool) -> Vec<(u64, [i16; 2])> {
        let mut frames = Vec::new();
        mixer.advance(to, HZ, through, |i, f| frames.push((i, f)));
        frames
    }

    #[test]
    fn tia_mixer_frame_zero_is_silent_and_edges_follow_the_grid() {
        let mut mixer = TiaMixer::SILENT;
        assert!(mixer.valid(HZ));
        mixer.set_level(32_767);
        assert_eq!(run(&mut mixer, 1, false), [(0, [0, 0])]);
        // Frame 1 ends at floor(HZ / 48000) = 3355. The level was held
        // from tick 0, so its mean is exactly the level.
        assert_eq!(mixer.next_tick(HZ), 3355);
        assert_eq!(run(&mut mixer, 3355, false), []);
        assert_eq!(run(&mut mixer, 3355, true), [(1, [32_767, 32_767])]);
        assert!(mixer.valid(HZ));
    }

    #[test]
    fn tia_mixer_averages_a_level_change_inside_the_interval() {
        let mut mixer = TiaMixer::SILENT;
        run(&mut mixer, 1, false);
        run(&mut mixer, 1000, false);
        mixer.set_level(20_000);
        assert!(mixer.valid(HZ));
        let frames = run(&mut mixer, 3356, false);
        // 2355 ticks of 20,000 over 3355 ticks, truncated.
        assert_eq!(frames, [(1, [14_038; 2])]);
        assert_eq!(2355 * 20_000 / 3355, 14_038);
        assert_eq!(mixer.partial_area(), 20_000);
    }

    #[test]
    fn tia_mixer_a_change_at_an_edge_keeps_the_earlier_level_for_that_frame() {
        let mut mixer = TiaMixer::SILENT;
        mixer.set_level(1000);
        run(&mut mixer, 1, false);
        let edge = mixer.next_tick(HZ);
        // The closure is dated at the edge. Advancing through it emits the
        // frame under the old level, then the new level applies.
        let frames = run(&mut mixer, edge, true);
        assert_eq!(frames, [(1, [1000; 2])]);
        mixer.set_level(0);
        let next = mixer.next_tick(HZ);
        let frames = run(&mut mixer, next, true);
        assert_eq!(frames, [(2, [0; 2])]);
    }

    #[test]
    fn tia_mixer_any_split_emits_the_same_frames() {
        let changes = [
            (700, 12_345),
            (3355, 777),
            (4000, 32_767),
            (9000, 99),
            (20_000, 5),
        ];
        let total = 40_000;
        let drive = |cuts: &[u64]| {
            // A cut sorts before a level change at the same tick.
            let mut steps: Vec<(u64, u8, u16)> = changes.iter().map(|&(t, l)| (t, 1, l)).collect();
            steps.extend(cuts.iter().map(|&t| (t, 0, 0)));
            steps.sort_unstable();
            let mut mixer = TiaMixer::SILENT;
            let mut frames = Vec::new();
            for (t, change, level) in steps {
                mixer.advance(t, HZ, change == 1, |i, f| frames.push((i, f)));
                if change == 1 {
                    mixer.set_level(level);
                }
            }
            mixer.advance(total, HZ, false, |i, f| frames.push((i, f)));
            (frames, mixer)
        };
        let whole = drive(&[]);
        assert!(whole.0.len() > 10);
        for cuts in [&[3355_u64][..], &[1, 3354, 3355, 3356, 6710, 30_000][..]] {
            assert_eq!(drive(cuts), whole, "{cuts:?}");
        }
    }

    #[test]
    fn tia_mixer_refuses_impossible_state() {
        let mut mixer = TiaMixer::SILENT;
        mixer.at = 5;
        assert!(!mixer.valid(HZ));
        mixer = TiaMixer {
            index: 2,
            at: 3356,
            area: 40_000 * 3356,
            ..TiaMixer::SILENT
        };
        assert!(!mixer.valid(HZ));
        mixer.area = 1;
        assert!(mixer.valid(HZ));
        mixer.at = 6711 + 1;
        assert!(!mixer.valid(HZ));
    }
}
