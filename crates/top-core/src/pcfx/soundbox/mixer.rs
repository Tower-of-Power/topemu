// SPDX-License-Identifier: MPL-2.0
//! PC-FX output integrator and DC block, ADR-0037 section 7 (mixer revision 1).
//!
//! The held Q8 stereo sum of [`super::SoundBox::levels`] is integrated over
//! each 48 kHz interval `[B(i), B(i + 1))` of the reference grid, divided once
//! by `256 * B(1)` with truncation toward zero, DC blocked and saturated.
//! History starts at zero on power-on and survives a guest reset, so the board
//! never resets a [`Mixer`].

/// Revision of the integrator and DC block, part of the machine identity.
pub const REVISION: u16 = 1;
/// File chunk tag of [`Mixer`].
pub const CHUNK: [u8; 4] = *b"FXMX";
/// File chunk path of [`Mixer`].
pub const PATH: [u8; 4] = *b"MIX0";
/// Layout version of [`CHUNK`].
pub const VERSION: u16 = 2;

/// Grid ticks per 48 kHz output pair.
pub const PAIR_TICKS: u64 = 551_250;
/// Area divisor: `256 * PAIR_TICKS`.
const DIVISOR: i64 = 256 * 551_250;
/// DC block feedback in Q16.
const DC_FEEDBACK: i64 = 64768;
/// Largest held magnitude: PSG, two ADPCM channels and the line, in Q8.
const MAX_HELD: i32 = (32768 + 2 * 16384 + 16384) * 256;

/// Integrator state: the `FXMX` chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mixer {
    pub(super) index: u64,
    pub(super) at: u64,
    pub(super) area: [i64; 2],
    pub(super) held: [i32; 2],
    pub(super) previous_in: [i64; 2],
    pub(super) previous_out: [i64; 2],
}

impl Default for Mixer {
    fn default() -> Self {
        Self::POWER_ON
    }
}

top_state::pod_struct!(Mixer {
    1 => index: u64,
    2 => at: u64,
    3 => area: [i64; 2],
    4 => held: [i32; 2],
    5 => previous_in: [i64; 2],
    6 => previous_out: [i64; 2],
});

impl Mixer {
    /// The integrator is our output stage, not a console part. ADR-0037
    /// section 7 fixes these values.
    const POWER_ON: Self = Self {
        // Pair 0 starts at grid tick 0 with nothing integrated.
        index: 0,
        at: 0,
        area: [0; 2],
        // Silence until the board publishes the first level.
        held: [0; 2],
        // DC block history starts at zero.
        previous_in: [0; 2],
        previous_out: [0; 2],
    };

    /// Index of the next pair to be published.
    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    /// Tick through which the held level has been integrated.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    /// The current Q8 stereo level.
    #[must_use]
    pub const fn held(&self) -> [i32; 2] {
        self.held
    }

    /// Grid tick at which the next pair completes.
    #[must_use]
    pub fn next_due(&self) -> u64 {
        (self.index + 1) * PAIR_TICKS
    }

    /// Integrate the held level up to grid tick `to`, publishing every pair
    /// that completes at or before it. An earlier `to` changes nothing.
    pub fn advance(&mut self, to: u64, mut emit: impl FnMut(u64, [i16; 2])) {
        while to >= self.next_due() {
            let end = self.next_due();
            self.integrate(end);
            let pair = core::array::from_fn(|side| {
                let x = self.area[side] / DIVISOR;
                let y = x - self.previous_in[side] + DC_FEEDBACK * self.previous_out[side] / 65536;
                self.previous_in[side] = x;
                self.previous_out[side] = y;
                let clamped = y.clamp(i64::from(i16::MIN), i64::from(i16::MAX));
                // Clamped to the i16 range.
                #[allow(clippy::cast_possible_truncation)]
                let sample = clamped as i16;
                sample
            });
            emit(self.index, pair);
            self.area = [0; 2];
            self.index += 1;
        }
        if to > self.at {
            self.integrate(to);
        }
    }

    /// Hold a new Q8 level from the tick last advanced to.
    pub fn set_level(&mut self, level: [i32; 2]) {
        debug_assert!(level.iter().all(|v| v.unsigned_abs() <= MAX_HELD as u32));
        self.held = level;
    }

    fn integrate(&mut self, to: u64) {
        // At most one pair interval: below 2^45 with the MAX_HELD bound.
        let span = i64::try_from(to - self.at).unwrap_or(0);
        for (area, held) in self.area.iter_mut().zip(self.held) {
            *area += i64::from(held) * span;
        }
        self.at = to;
    }

    /// Check a loaded state.
    ///
    /// # Errors
    /// Returns [`top_state::StateError::InvalidScalar`] when the position, area
    /// or history cannot have been produced by [`Mixer::advance`].
    pub fn validate(&self) -> Result<(), top_state::StateError> {
        let start = self.index.checked_mul(PAIR_TICKS);
        let within = start
            .and_then(|s| self.at.checked_sub(s))
            .filter(|&d| d < PAIR_TICKS);
        let bound = i64::from(MAX_HELD);
        let history = 1i64 << 32;
        let ok = within.is_some_and(|d| {
            let limit = bound * i64::try_from(d).unwrap_or(0);
            self.area.iter().all(|a| (-limit..=limit).contains(a))
        }) && self.held.iter().all(|v| (-MAX_HELD..=MAX_HELD).contains(v))
            && self
                .previous_in
                .iter()
                .all(|v| (-bound / 256..=bound / 256).contains(v))
            && self
                .previous_out
                .iter()
                .all(|v| (-history..=history).contains(v));
        ok.then_some(()).ok_or(top_state::StateError::InvalidScalar)
    }
}
