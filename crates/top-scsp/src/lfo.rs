// SPDX-License-Identifier: MPL-2.0
//! One periodic oscillator per slot. See rule 4 of the chip header for
//! the divider, the two sampling instants and the shared noise source.

use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lfo {
    /// Position in the 256-step cycle.
    pub phase: u8,
    /// Sample periods to the next step, including the current period.
    pub remaining: u16,
}

pod_struct!(Lfo {
    1 => phase: u8,
    2 => remaining: u16 => 1..1021,
});

const fn interval(control: u16) -> u16 {
    let frequency = (control >> 10) & 31;
    let group = frequency >> 2;
    let position = frequency & 3;
    ((8 - position) << (7 - group)) - 4
}

fn triangle(phase: u8) -> u8 {
    2 * phase.min(!phase)
}

impl Lfo {
    pub const POWER_ON: Self = Self {
        phase: 0,
        remaining: 1,
    };

    pub(crate) fn valid(&self) -> bool {
        // A live frequency write can leave a longer interval in progress.
        (1..=interval(0)).contains(&self.remaining)
    }

    pub(crate) fn advance(&mut self, control: u16) {
        if self.remaining == 1 {
            self.remaining = interval(control);
            self.phase = self.phase.wrapping_add(1);
        } else {
            self.remaining -= 1;
        }
        if control & 0x8000 != 0 {
            self.phase = 0;
        }
    }

    pub(crate) fn pitch(self, control: u16, noise: u8) -> i32 {
        let depth = control >> 5 & 7;
        if depth == 0 {
            return 0;
        }
        let signed = |byte: u8| i32::from(i8::from_be_bytes([byte & 0xFE]));
        let value = match control >> 8 & 3 {
            0 => signed(self.phase),
            1 if self.phase < 128 => 126,
            1 => -128,
            2 => i32::from(triangle(self.phase.wrapping_add(64))) - 128,
            _ => signed(noise),
        };
        value >> (7 - depth)
    }

    pub(crate) fn amplitude(self, control: u16, noise: u8) -> u16 {
        let depth = control & 7;
        if depth == 0 {
            return 0;
        }
        let value = match control >> 3 & 3 {
            0 => self.phase & 0xFE,
            1 if self.phase < 128 => 0,
            1 => 254,
            2 => triangle(self.phase),
            _ => noise & 0xFE,
        };
        u16::from(value) >> (7 - depth)
    }
}

#[cfg(test)]
#[path = "lfo_tests.rs"]
mod tests;
