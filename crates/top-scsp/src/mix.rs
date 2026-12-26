// SPDX-License-Identifier: MPL-2.0
//! Stereo output for one sample period. See rules 13 and 14 in the crate
//! header. Routing is a projection of the slot outputs and return registers,
//! so there is no mixer history to save.

use crate::ScspState;

/// Left and right signed words at the SCSP's digital output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DacSample {
    /// Normal Saturn connection.
    Bits16([i16; 2]),
    /// DAC18B set. The model pads the least significant two bits with zeros.
    Bits18([i32; 2]),
}

/// Reduce by a number of 3 dB steps. Combine the exact halves with the
/// remaining three-quarter step before rounding towards negative infinity.
fn attenuate(value: i32, steps: u16) -> i32 {
    let halves = steps / 2;
    if steps & 1 == 0 {
        value >> halves
    } else {
        (3 * value) >> (halves + 2)
    }
}

fn send(sum: &mut [i32; 2], sample: i16, level: u16, pan: u16) {
    if level == 0 {
        return;
    }
    let sample = i32::from(sample);
    let steps = 2 * (7 - level);
    let side = usize::from(pan >> 4);
    let distance = pan & 15;
    sum[1 - side] += attenuate(sample, steps);
    if distance != 15 {
        sum[side] += attenuate(sample, steps + distance);
    }
}

impl ScspState {
    pub(crate) fn mix(&self) -> DacSample {
        // Even three times the sum of all 32 direct and 18 return words
        // fits in i32. No intermediate clipping, even with opposite signs.
        let mut sum = [0; 2];
        for (registers, slot) in self.slots.iter().zip(&self.playback) {
            let (level, pan, _, _) = registers.sends();
            send(&mut sum, slot.output, level, pan);
        }
        for (registers, &sample) in self.slots.iter().zip(self.efreg.iter().chain(&self.exts)) {
            let (_, _, level, pan) = registers.sends();
            send(&mut sum, sample, level, pan);
        }

        let master = self.master_volume();
        let words = sum.map(|side| {
            if master == 0 {
                return 0;
            }
            let value = attenuate(side, 15 - master);
            i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX })
        });
        if self.common[0] & 0x100 == 0 {
            DacSample::Bits16(words)
        } else {
            DacSample::Bits18(words.map(|word| i32::from(word) * 4))
        }
    }
}
