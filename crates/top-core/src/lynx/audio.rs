// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_bus::av::{AudioSink, PcmBatch};
use top_state::Pod;

pub(super) const MIXER_CHUNK: [u8; 4] = *b"LMXR";
pub(super) const MIXER_VERSION: u16 = 1;
/// Canonical Lynx 48 kHz integer mixer revision bound into machine identity.
pub const MIXER_REV: u32 = 1;

const SAMPLE_RATE: u32 = top_audio::RATE;
const MAX_EAR_LEVEL: u64 = 30_720;

const _: () = assert!(MIXER_REV == 1);

/// Closing master tick `B(n) = floor(n * 1_000 / 3)` on the 16 MHz / 48 kHz grid.
#[must_use]
pub fn boundary(n: u64) -> u64 {
    u64::try_from(u128::from(n) * 1_000 / 3).unwrap_or(u64::MAX)
}

/// Exact rational remainder `((index + 1) * 1_000) % 3` in `{0, 1, 2}`.
#[must_use]
pub(super) fn expected_phase_rem(index: u64) -> u16 {
    u16::try_from(((u128::from(index) + 1) * 1_000) % 3).expect("mod 3 fits in u16")
}

/// Exact rational 48 kHz integer mixer state (`LMXR` v1, mixer revision 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct LynxMixer {
    #[id(1)]
    index: u64,
    #[id(2)]
    at: u64,
    #[id(3)]
    phase_rem: u16,
    #[id(4)]
    partial_area: [i64; 2],
    #[id(5)]
    stems: [i8; 4],
    #[id(6)]
    weights: [[u8; 4]; 2],
}

impl LynxMixer {
    #[must_use]
    pub(super) const fn power_on(weights: [[u8; 4]; 2]) -> Self {
        Self {
            index: 0,
            at: 0,
            phase_rem: 1,
            partial_area: [0; 2],
            stems: [0; 4],
            weights,
        }
    }

    #[must_use]
    pub(super) const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub(super) const fn at(&self) -> u64 {
        self.at
    }

    #[must_use]
    pub(super) const fn phase_rem(&self) -> u16 {
        self.phase_rem
    }

    #[must_use]
    pub(super) const fn partial_area(&self) -> [i64; 2] {
        self.partial_area
    }

    #[must_use]
    pub(super) const fn stems(&self) -> [i8; 4] {
        self.stems
    }

    #[must_use]
    pub(super) const fn weights(&self) -> [[u8; 4]; 2] {
        self.weights
    }

    #[must_use]
    pub(super) fn next_edge(&self) -> u64 {
        boundary(self.index.saturating_add(1))
    }

    /// Instantaneous signed integer ear levels (`4 * sum_c(stem[c] * w_ear[c])`).
    #[must_use]
    pub(super) fn ear_levels(&self) -> [i64; 2] {
        core::array::from_fn(|ear| {
            let sum: i64 = self
                .stems
                .iter()
                .zip(self.weights[ear])
                .map(|(&stem, weight)| i64::from(stem) * i64::from(weight))
                .sum();
            sum * 4
        })
    }

    /// Replace held stems and active ear weights from the current tick onward.
    pub(super) const fn set_state(&mut self, stems: [i8; 4], weights: [[u8; 4]; 2]) {
        self.stems = stems;
        self.weights = weights;
    }

    /// Integrate held stems over `[self.at, to)`.
    fn integrate_to(&mut self, to: u64, powered: bool) {
        debug_assert!(to >= self.at);
        let ticks = to - self.at;
        if ticks != 0 && powered {
            let levels = self.ear_levels();
            let ticks_i64 = i64::try_from(ticks).expect("sub-sample tick span fits in i64");
            self.partial_area[0] += levels[0] * ticks_i64;
            self.partial_area[1] += levels[1] * ticks_i64;
        }
        self.at = to;
    }

    /// Integrate held stems over `[self.at, to)` using caller-cached ear levels.
    #[inline]
    pub(super) fn integrate_to_cached(&mut self, to: u64, powered: bool, levels: [i64; 2]) {
        debug_assert!(to >= self.at);
        let ticks = to - self.at;
        if ticks != 0 && powered {
            let ticks_i64 = i64::try_from(ticks).expect("sub-sample tick span fits in i64");
            self.partial_area[0] += levels[0] * ticks_i64;
            self.partial_area[1] += levels[1] * ticks_i64;
        }
        self.at = to;
    }

    /// Phase 1 lazy close: returns `None` immediately when `at != *next_edge`.
    #[inline]
    pub(super) fn close_due_cached(
        &mut self,
        at: u64,
        next_edge: &mut u64,
        powered: bool,
        levels: [i64; 2],
    ) -> Option<[i16; 2]> {
        if at != *next_edge {
            return None;
        }
        if self.at < at {
            self.integrate_to_cached(at, powered, levels);
        }
        let width: i64 = if self.phase_rem == 0 { 334 } else { 333 };
        let frame = [
            i16::try_from((self.partial_area[0] / width).clamp(-32_768, 32_767))
                .expect("clamped left sample fits in i16"),
            i16::try_from((self.partial_area[1] / width).clamp(-32_768, 32_767))
                .expect("clamped right sample fits in i16"),
        ];
        let step = u64::from(self.phase_rem + 1_000) / 3;
        *next_edge = next_edge.saturating_add(step);
        self.phase_rem = (self.phase_rem + 1_000) % 3;
        self.index += 1;
        self.partial_area = [0; 2];
        Some(frame)
    }

    /// Flush `[self.at, at)` and refresh cached ear levels when stems or weights change.
    #[inline]
    pub(super) fn sync_state(
        &mut self,
        at: u64,
        powered: bool,
        stems: [i8; 4],
        weights: [[u8; 4]; 2],
        levels: &mut [i64; 2],
    ) {
        if self.stems != stems || self.weights != weights {
            self.integrate_to_cached(at, powered, *levels);
            self.stems = stems;
            self.weights = weights;
            *levels = self.ear_levels();
        }
    }

    /// Phase 1: integrate up to `at` and close the due sample if `B(index + 1) == at`.
    pub(super) fn close_due(
        &mut self,
        at: u64,
        next_edge: &mut u64,
        powered: bool,
    ) -> Option<[i16; 2]> {
        if self.at < at {
            self.integrate_to(at, powered);
        }
        if at != *next_edge {
            return None;
        }
        let width: i64 = if self.phase_rem == 0 { 334 } else { 333 };
        let frame = [
            i16::try_from((self.partial_area[0] / width).clamp(-32_768, 32_767))
                .expect("clamped left sample fits in i16"),
            i16::try_from((self.partial_area[1] / width).clamp(-32_768, 32_767))
                .expect("clamped right sample fits in i16"),
        ];
        let step = u64::from(self.phase_rem + 1_000) / 3;
        *next_edge = next_edge.saturating_add(step);
        self.phase_rem = (self.phase_rem + 1_000) % 3;
        self.index += 1;
        self.partial_area = [0; 2];
        Some(frame)
    }

    /// End of tick `at`: latch post-tick stems/weights and integrate `[at, at + 1)`.
    pub(super) fn integrate_tick(
        &mut self,
        at: u64,
        stems: [i8; 4],
        weights: [[u8; 4]; 2],
        powered: bool,
    ) {
        self.stems = stems;
        self.weights = weights;
        if powered {
            let levels = self.ear_levels();
            self.partial_area[0] += levels[0];
            self.partial_area[1] += levels[1];
        }
        self.at = at + 1;
    }

    /// Validate mixer invariants against the audio chip's current stems and active weights.
    #[must_use]
    pub(super) fn valid(&self, stems: [i8; 4], weights: [[u8; 4]; 2]) -> bool {
        if self.phase_rem >= 3
            || self.phase_rem != expected_phase_rem(self.index)
            || self.stems != stems
            || self.weights != weights
            || self.weights.iter().flatten().any(|&w| w > 15)
        {
            return false;
        }
        let start = boundary(self.index);
        let end = boundary(self.index.saturating_add(1));
        if self.at < start || self.at > end {
            return false;
        }
        let max_area = (self.at - start) * MAX_EAR_LEVEL;
        self.partial_area
            .iter()
            .all(|&area| area.unsigned_abs() <= max_area)
    }

    #[must_use]
    pub(super) const fn valid_cut(&self, cut: u64) -> bool {
        self.at == cut
    }
}

/// Non-serialized staged PCM capture buffer and cached next-sample edge.
pub(super) struct PcmCapture {
    next_edge: u64,
    levels: [i64; 2],
    armed: bool,
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl PcmCapture {
    pub(super) fn new(mixer: &LynxMixer) -> Self {
        Self {
            next_edge: mixer.next_edge(),
            levels: mixer.ear_levels(),
            armed: false,
            first: 0,
            frames: Vec::new(),
        }
    }

    pub(super) fn sync_edge(&mut self, mixer: &LynxMixer) {
        self.next_edge = mixer.next_edge();
        self.levels = mixer.ear_levels();
        if self.armed {
            self.first = mixer.index();
            self.frames.clear();
        }
    }

    #[inline]
    pub(super) fn sync_levels(&mut self, mixer: &LynxMixer) {
        self.levels = mixer.ear_levels();
    }

    #[inline]
    pub(super) const fn next_edge(&self) -> u64 {
        self.next_edge
    }

    #[inline]
    pub(super) const fn levels(&self) -> [i64; 2] {
        self.levels
    }

    #[inline]
    pub(super) fn close_due_cached(&mut self, mixer: &mut LynxMixer, at: u64, powered: bool) {
        if let Some(frame) = mixer.close_due_cached(at, &mut self.next_edge, powered, self.levels)
            && self.armed
        {
            self.frames.push(frame);
        }
    }

    #[inline]
    pub(super) fn sync_mixer_state(
        &mut self,
        mixer: &mut LynxMixer,
        at: u64,
        powered: bool,
        stems: [i8; 4],
        weights: [[u8; 4]; 2],
    ) {
        mixer.sync_state(at, powered, stems, weights, &mut self.levels);
    }

    pub(super) fn arm(&mut self, first: u64) {
        self.armed = true;
        self.first = first;
        self.frames.clear();
    }

    pub(super) fn close_due(&mut self, mixer: &mut LynxMixer, at: u64, powered: bool) {
        if let Some(frame) = mixer.close_due(at, &mut self.next_edge, powered)
            && self.armed
        {
            self.frames.push(frame);
        }
    }

    pub(super) fn finish(&mut self, keep: bool, sink: &mut impl AudioSink) {
        self.armed = false;
        if keep && !self.frames.is_empty() {
            sink.push(PcmBatch {
                first: self.first,
                rate: SAMPLE_RATE,
                frames: &self.frames,
            });
        }
        self.frames.clear();
    }

    pub(super) fn steal(&mut self) -> (u64, Vec<[i16; 2]>) {
        self.armed = false;
        (self.first, core::mem::take(&mut self.frames))
    }

    pub(super) fn discard(&mut self) {
        self.armed = false;
        self.frames.clear();
    }

    pub(super) fn publish(first: u64, frames: &[[i16; 2]], sink: &mut dyn AudioSink) {
        if !frames.is_empty() {
            sink.push(PcmBatch {
                first,
                rate: SAMPLE_RATE,
                frames,
            });
        }
    }
}
