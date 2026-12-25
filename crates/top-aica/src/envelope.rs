// SPDX-License-Identifier: MPL-2.0
//! # Amplitude and filter envelopes of a slot
//!
//! ## Overview
//!
//! [`Amplitude`] is the attenuation of a slot over time, [`Filter`] the cutoff
//! value of its low-pass filter. Both have an attack, two decays and a
//! release, each with a rate of its own. The filter itself does not exist yet.
//!
//! ## Rates
//!
//! The effective rate goes from 0 to 63:
//!
//! `(key rate scaling + octave) × 2 + bit 9 of the frequency number + rate × 2`
//!
//! Key rate scaling `F` leaves only `rate × 2`. (official \[5] §8.1.1.3 and
//! §8.4.5, confidence high)
//!
//! | Effective rate | Attack | Decays and release | Filter, `0008` to `1FF8` |
//! |---|---|---|---|
//! | 0, 1 | never | never | never |
//! | 32 | 47 ms | 690 ms | 2760 ms |
//! | 62, 63 | 0 | 3.6 ms, 3.1 ms | 14 ms, 12 ms |
//!
//! A decay takes the time from 0 dB to -96 dB. Four steps of the rate double
//! the speed; the three between them are 5/4, 6/4 and 7/4 of it. (official \[5]
//! tables 8-5 and 8-14, confidence high for the times; the rule is read out of
//! them)
//!
//! ## Behaviour and quirks
//!
//! 1. **Level.** The amplitude level is an attenuation of ten bits; 64 steps
//!    are 6 dB. (inferred from the total level, whose 16 steps are 6 dB and
//!    which has two bits less, confidence medium)
//! 2. **Decay and release** add to the level at a constant speed. The speed
//!    here is the documented time as an average, without the pattern of the
//!    steps. (U-5252)
//! 3. **Attack** takes a sixteenth of the level away in each step, so that it
//!    slows down, and steps as often as a decay of the same rate. That gives
//!    the documented times within a twentieth. (inferred from the SCSP,
//!    confidence medium, U-5252)
//! 4. **Decay 1 ends** when the upper five bits of the level reach the decay
//!    level. (official \[5], confidence high)
//! 5. **Loop start link.** The attack goes over to decay 1 when the slot
//!    passes its loop start, and does not end by itself. (official \[5] for the
//!    first half; the second is inferred, U-5252)
//! 6. **The filter envelope** goes in a straight line from level 0 to 1 in the
//!    attack, to 2 and to 3 in the decays, and to 4 in the release. (official
//!    \[5] §8.4.5, confidence high; the straight line is inferred)
//!
//! ## Known unknowns
//!
//! U-5252.
//!
//! References are those of the crate header.

use top_state::pod_struct;

use crate::slot::SlotRegs;

/// Attack, by the number that the monitor register shows.
pub const ATTACK: u8 = 0;
/// Decay 1.
pub const DECAY_1: u8 = 1;
/// Decay 2.
pub const DECAY_2: u8 = 2;
/// Release.
pub const RELEASE: u8 = 3;

/// The highest attenuation.
const SILENCE: u16 = 0x3FF;
/// Bits of the amplitude level below one step.
const AMPLITUDE_FRACTION: u32 = 22;
/// Bits of the filter level below one step.
const FILTER_FRACTION: u32 = 19;
/// 1024 steps in 690 ms at rate 32: 2^22 × 1024 / (0.69 × 44100) / 64.
const AMPLITUDE_SPEED: u32 = 2205;
/// 8176 steps in 2760 ms at rate 32: 2^19 × 8176 / (2.76 × 44100) / 64.
const FILTER_SPEED: u32 = 550;
/// From this effective rate on the attack takes no time.
const INSTANT: u32 = 62;

/// The effective rate of a five-bit rate field.
#[must_use]
pub fn effective_rate(regs: &SlotRegs, rate: u16) -> u32 {
    let mut sum = i32::from(rate) * 2;
    let scaling = i32::from(regs.key_rate_scaling());
    if scaling != 0xF {
        // The octave is a four-bit two's complement number.
        let octave = (i32::from(regs.octave()) ^ 8) - 8;
        sum += (scaling + octave) * 2 + i32::from(regs.frequency_number() >> 9);
    }
    sum.clamp(0, 63).unsigned_abs()
}

/// What an envelope moves in one output sample, as a multiple of its speed at
/// the lowest rate.
fn speed(base: u32, rate: u32) -> u32 {
    if rate < 2 {
        0
    } else {
        ((base * (4 + rate % 4)) << (rate / 4)) >> 4
    }
}

/// The stages both envelopes go through, by the four rates of one of them.
fn rate_of(stage: u8, rates: [u16; 4]) -> u16 {
    rates[usize::from(stage & 3)]
}

/// The amplitude envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Amplitude {
    /// The attenuation in fixed point.
    level: u32,
    /// Part of an attack step already waited for.
    wait: u32,
    stage: u8,
}

pod_struct!(Amplitude {
    1 => level: u32,
    2 => wait: u32 => 0..(1 << AMPLITUDE_FRACTION),
    3 => stage: u8 => 0..4,
});

impl Amplitude {
    /// A slot that has been released to silence.
    pub const SILENT: Self = Self {
        level: (SILENCE as u32) << AMPLITUDE_FRACTION,
        wait: 0,
        stage: RELEASE,
    };

    /// Key on.
    pub const fn key_on(&mut self) {
        *self = Self {
            stage: ATTACK,
            ..Self::SILENT
        };
    }

    /// Key off.
    pub const fn key_off(&mut self) {
        self.stage = RELEASE;
    }

    /// The attenuation, 0 to `3FF`.
    #[must_use]
    pub fn level(&self) -> u16 {
        u16::try_from(self.level >> AMPLITUDE_FRACTION).unwrap_or(SILENCE)
    }

    /// The stage, 0 to 3.
    #[must_use]
    pub const fn stage(&self) -> u8 {
        self.stage
    }

    /// Whether the release has reached silence.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.stage == RELEASE && self.level() == SILENCE
    }

    /// One output sample. `at_loop_start` says that the slot has reached its
    /// loop start.
    pub fn step(&mut self, regs: &SlotRegs, at_loop_start: bool) {
        let rates = [
            regs.attack_rate(),
            regs.decay1_rate(),
            regs.decay2_rate(),
            regs.release_rate(),
        ];
        let rate = effective_rate(regs, rate_of(self.stage, rates));
        let change = speed(AMPLITUDE_SPEED, rate);
        if self.stage == ATTACK {
            self.attack(rate, change);
            let done = if regs.loop_start_link() {
                at_loop_start
            } else {
                self.level == 0
            };
            if done {
                self.stage = DECAY_1;
            }
        } else {
            let limit = u32::from(SILENCE) << AMPLITUDE_FRACTION;
            self.level = self.level.saturating_add(change).min(limit);
        }
        if self.stage == DECAY_1 && self.level() >> 5 >= regs.decay_level() {
            self.stage = DECAY_2;
        }
    }

    fn attack(&mut self, rate: u32, change: u32) {
        if rate >= INSTANT {
            self.level = 0;
            return;
        }
        self.wait += change;
        let mut level = self.level();
        while self.wait >> AMPLITUDE_FRACTION != 0 {
            self.wait -= 1 << AMPLITUDE_FRACTION;
            // At least one step, down to zero.
            level = level.saturating_sub(level / 16 + 1);
        }
        self.level = u32::from(level) << AMPLITUDE_FRACTION;
    }
}

/// The filter envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Filter {
    /// The cutoff value in fixed point.
    level: u32,
    stage: u8,
}

pod_struct!(Filter {
    1 => level: u32,
    2 => stage: u8 => 0..4,
});

impl Filter {
    /// Before the first key on.
    pub const RESET: Self = Self {
        level: 0,
        stage: RELEASE,
    };

    /// Key on: starts from filter level 0.
    pub fn key_on(&mut self, regs: &SlotRegs) {
        *self = Self {
            level: u32::from(regs.filter_level(0)) << FILTER_FRACTION,
            stage: ATTACK,
        };
    }

    /// Key off.
    pub const fn key_off(&mut self) {
        self.stage = RELEASE;
    }

    /// The cutoff value, 0 to `1FFF`.
    #[must_use]
    pub fn level(&self) -> u16 {
        u16::try_from(self.level >> FILTER_FRACTION).unwrap_or_default()
    }

    /// The stage, 0 to 3.
    #[must_use]
    pub const fn stage(&self) -> u8 {
        self.stage
    }

    /// One output sample.
    pub fn step(&mut self, regs: &SlotRegs) {
        let rate = effective_rate(regs, rate_of(self.stage, regs.filter_rates()));
        let change = speed(FILTER_SPEED, rate);
        let target = u32::from(regs.filter_level(usize::from(self.stage) + 1)) << FILTER_FRACTION;
        self.level = if self.level < target {
            self.level.saturating_add(change).min(target)
        } else {
            self.level.saturating_sub(change).max(target)
        };
        if self.level == target && self.stage < DECAY_2 {
            self.stage += 1;
        }
    }
}
