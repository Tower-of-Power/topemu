// SPDX-License-Identifier: MPL-2.0
//! # OKI MSM5205 ADPCM speech synthesizer
//!
//! ## Used in
//!
//! Irem sound boards (Moon Patrol, 10-Yard Fight, Traverse USA and others)
//! use the whole chip. The PC Engine CD-ROM² interface uses only the
//! [`Decoder`]: its gate array makes the sample clock (`top-pce`, `cd/audio.rs`).
//!
//! ## Overview
//!
//! One voice without memory. The chip divides its oscillator, tells the board
//! with VCK that it wants a code of three or four bits, and adds the decoded
//! difference to a 12-bit signal. Ten bits of it reach the converter. The
//! board supplies each code in time. Single-source \[1].
//!
//! ## Register / port map
//!
//! Pins only, no registers. [`Msm5205::set_pins`] takes S1 in bit 0, S2 in
//! bit 1 and 4B/3B in bit 2. Single-source \[1].
//!
//! ```text
//! S1 S2   VCK period in clocks   rate at 384 kHz
//! 0  0    96                     4 kHz
//! 1  0    48                     8 kHz
//! 0  1    64                     6 kHz
//! 1  1    VCK is an input        set by the board
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **VCK.** It changes every half period. Selecting another divider starts
//!    a new half period and keeps the level. Single-source \[1].
//! 2. **Capture.** The chip takes the code six clocks after VCK falls
//!    (15.6 µs at 384 kHz), also when VCK is an input. Single-source \[1].
//! 3. **Reset.** The pin is looked at during a capture. While it is high the
//!    signal returns to zero and the step to the smallest. Single-source \[1].
//! 4. **Decoder.** With step `s`, the difference is `s/8`, plus `s`, `s/2` and
//!    `s/4` for code bits 2, 1 and 0. Each term is truncated by itself. Bit 3
//!    makes it negative. The step index then moves by −1 for magnitudes 0–3
//!    and by 2, 4, 6, 8 for 4–7, between 0 and 48. The 49 steps are
//!    `floor(16 × 1.1^index)`. Consensus \[1]\[2]\[3].
//! 5. **Limits.** Sources disagree on a signal that leaves twelve bits. It
//!    stays at the limit in \[1] and wraps in \[2]. Each board selects
//!    [`Overflow`] from its own evidence (U-6590).
//! 6. **3-bit codes.** They are moved up by one bit, so bit 0 of the code is
//!    zero. \[1] marks this as not known (U-6590).
//! 7. **Converter.** It drops the two low bits of the signal.
//!    Consensus \[1]\[2].
//!
//! ## Known unknowns
//!
//! - [U-6590](../../../docs/unknowns/U-6590-msm5205-accumulator.md) — overflow of the signal and the 3-bit mode.
//!
//! ## References
//!
//! - \[1] MAME `f34f02505e32c1993c6a782b6814232cbfc74e36`,
//!   `src/devices/sound/msm5205.cpp:84-401`.
//! - \[2] Mednafen, as cited by `crates/top-pce/src/cd.rs`, reference 9.
//! - \[3] Dialogic Corporation, *Dialogic ADPCM Algorithm* (1988), figure 2 and
//!   tables 1–2. <https://multimedia.cx/mirror/dialogic-adpcm.pdf>

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::Pod;

#[cfg(test)]
mod tests;

const STEPS: [i16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
const INDEX_DELTA: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
const LIMIT: i16 = 2048;
/// Clocks between the falling edge of VCK and the capture of a code.
const CAPTURE: u8 = 6;
const SLAVE: u8 = 3;
const FOUR_BIT: u8 = 4;

/// What happens to a signal that leaves twelve bits (quirk 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Overflow {
    Saturate,
    Wrap,
}

/// The signal, `-2048..=2047`, and the index of its step, `0..=48`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Decoder {
    #[id(1)]
    pub signal: i16,
    #[id(2)]
    pub step: u8,
}

impl Decoder {
    pub const RESET: Self = Self { signal: 0, step: 0 };

    #[must_use]
    pub fn valid(self) -> bool {
        (-LIMIT..LIMIT).contains(&self.signal) && usize::from(self.step) < STEPS.len()
    }

    /// Apply one 4-bit code.
    pub fn decode(&mut self, code: u8, overflow: Overflow) {
        let magnitude = code & 7;
        let step = STEPS[usize::from(self.step)];
        let bit = |n: u8| i16::from((magnitude >> n) & 1);
        let delta = step / 8 + step * bit(2) + step / 2 * bit(1) + step / 4 * bit(0);
        let next = self.signal + if code & 8 == 0 { delta } else { -delta };
        self.signal = match overflow {
            Overflow::Saturate => next.clamp(-LIMIT, LIMIT - 1),
            Overflow::Wrap => ((next + LIMIT) & 0x0fff) - LIMIT,
        };
        self.step = self
            .step
            .saturating_add_signed(INDEX_DELTA[usize::from(magnitude)])
            .min(48);
    }
}

/// The complete chip, with a signal that saturates. All of it is state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Msm5205 {
    #[id(1)]
    decoder: Decoder,
    #[id(2)]
    pins: u8,
    #[id(3)]
    reset: bool,
    #[id(4)]
    code: u8,
    #[id(5)]
    vck: bool,
    /// Clocks since VCK last changed.
    #[id(6)]
    phase: u8,
    /// Clocks left before the capture, zero when none is due.
    #[id(7)]
    capture: u8,
}

impl Msm5205 {
    /// Power up with the given mode pins and VCK low.
    #[must_use]
    pub const fn new(pins: u8) -> Self {
        Self {
            decoder: Decoder::RESET,
            pins: pins & 7,
            reset: false,
            code: 0,
            vck: false,
            phase: 0,
            capture: 0,
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.decoder.valid()
            && self.pins < 8
            && self.code < 16
            && self.capture <= CAPTURE
            && self.phase < self.half_period().unwrap_or(1)
    }

    const fn half_period(&self) -> Option<u8> {
        match self.pins & SLAVE {
            0 => Some(48),
            1 => Some(24),
            2 => Some(32),
            _ => None,
        }
    }

    /// Drive S1, S2 and 4B/3B.
    pub fn set_pins(&mut self, pins: u8) {
        if (self.pins ^ pins) & SLAVE != 0 {
            self.phase = 0;
        }
        self.pins = pins & 7;
    }

    pub fn set_reset(&mut self, high: bool) {
        self.reset = high;
    }

    /// Put a code on the data pins.
    pub fn write(&mut self, data: u8) {
        self.code = if self.pins & FOUR_BIT != 0 {
            data & 15
        } else {
            (data & 7) << 1
        };
    }

    #[must_use]
    pub const fn vck(&self) -> bool {
        self.vck
    }

    fn change(&mut self, level: bool) {
        if self.vck && !level {
            self.capture = CAPTURE;
        }
        self.vck = level;
    }

    /// Drive VCK. It has no effect unless the pins make it an input.
    pub fn set_vck(&mut self, level: bool) {
        if self.half_period().is_none() {
            self.change(level);
        }
    }

    /// Advance one oscillator clock. Returns the new level when VCK changes.
    pub fn clock(&mut self) -> Option<bool> {
        if self.capture != 0 {
            self.capture -= 1;
            if self.capture == 0 {
                if self.reset {
                    self.decoder = Decoder::RESET;
                } else {
                    self.decoder.decode(self.code, Overflow::Saturate);
                }
            }
        }
        let half = self.half_period()?;
        self.phase += 1;
        if self.phase < half {
            return None;
        }
        self.phase = 0;
        self.change(!self.vck);
        Some(self.vck)
    }

    /// Converter level, `-2048..=2044` in steps of four.
    #[must_use]
    pub const fn output(&self) -> i16 {
        self.decoder.signal & !3
    }
}
