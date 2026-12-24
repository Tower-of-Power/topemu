// SPDX-License-Identifier: MPL-2.0
//! # Low-frequency oscillator of a slot
//!
//! ## Overview
//!
//! An [`Lfo`] counts through 256 steps at one of 32 rates. The count gives two
//! waves: one attenuates the slot, the other bends its pitch.
//!
//! ## Rates
//!
//! A step lasts a whole number of output samples, 1020 at rate 0 and 1 at rate
//! 31. Rates 28 to 31 take 4, 3, 2 and 1; each group of four below doubles the
//! difference between its members. (read out of the 32 frequencies of
//! official \[5] §8.1.1.5, which it meets within 2.5 %, confidence high)
//!
//! ## Waves
//!
//! | Number | Attenuation, 0 to `FF` | Pitch, -80 to `7F` |
//! |---|---|---|
//! | 0 | rises | rises from 0, then from -80 to 0 |
//! | 1 | 0, then `FF` | `7F`, then -80 |
//! | 2 | up and down | up, down below 0, and back |
//! | 3 | noise | noise |
//!
//! The depth has three bits: 0 is no effect, 7 is the whole wave, and each
//! step below halves it. The whole attenuation is 24 dB, in steps of 6/64 dB.
//! The whole bend is 128/1024 of the pitch, which is 231 cents down and 202
//! up. (official \[5] tables 8-8 and 8-9, confidence high for the depths and
//! the kinds of wave, medium for the half in which each one starts)
//!
//! ## Behaviour and quirks
//!
//! 1. The reset bit holds the count at zero. (official \[5], confidence high)
//! 2. The noise wave has no effect here: its source is not documented. (U-5257)
//! 3. The count starts again at key on. (inferred, U-5257)
//! 4. The bend multiplies the pitch, so that it has the documented size in
//!    cents for every frequency number. (inferred, U-5257)
//!
//! References are those of the crate header.

use top_state::pod_struct;

use crate::slot::SlotRegs;

/// The low-frequency oscillator of one slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lfo {
    /// Output samples since the last step.
    wait: u16,
    /// The step, 0 to 255.
    phase: u8,
}

pod_struct!(Lfo {
    1 => wait: u16 => 0..1024,
    2 => phase: u8,
});

/// Output samples in one step at a five-bit rate.
#[must_use]
pub fn samples_per_step(rate: u16) -> u16 {
    let rate = rate & 31;
    // The difference inside the group, and the steps up to the next group.
    let unit = 128 >> (rate / 4);
    (unit - 1) * 4 + unit * (4 - rate % 4)
}

impl Lfo {
    /// The oscillator at key on. (inferred, U-5257)
    pub const START: Self = Self { wait: 0, phase: 0 };

    /// One output sample.
    pub fn step(&mut self, regs: &SlotRegs) {
        if regs.lfo_reset() {
            *self = Self::START;
            return;
        }
        self.wait += 1;
        if self.wait >= samples_per_step(regs.lfo_rate()) {
            self.wait = 0;
            self.phase = self.phase.wrapping_add(1);
        }
    }

    /// The attenuation in steps of 6/64 dB.
    #[must_use]
    pub fn attenuation(&self, regs: &SlotRegs) -> u32 {
        let phase = self.phase;
        let wave = match regs.lfo_amplitude_wave() {
            0 => phase,
            1 if phase < 128 => 0,
            1 => 255,
            2 if phase < 128 => phase * 2,
            2 => (255 - phase) * 2,
            _ => 0,
        };
        match regs.lfo_amplitude_depth() {
            0 => 0,
            depth => u32::from(wave) >> (7 - depth),
        }
    }

    /// The bend of the pitch, in parts of 1024.
    #[must_use]
    pub fn bend(&self, regs: &SlotRegs) -> i32 {
        let phase = i32::from(self.phase);
        let wave = match regs.lfo_pitch_wave() {
            0 if phase < 128 => phase,
            0 => phase - 256,
            1 if phase < 128 => 127,
            1 => -128,
            2 if phase < 64 => phase * 2,
            2 if phase < 192 => 255 - phase * 2,
            2 => (phase - 256) * 2,
            _ => 0,
        };
        match regs.lfo_pitch_depth() {
            0 => 0,
            depth => wave >> (7 - depth),
        }
    }
}
