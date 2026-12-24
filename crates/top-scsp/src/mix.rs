// SPDX-License-Identifier: MPL-2.0
//! The mixer in front of the D/A converter. The rules are in the crate header,
//! quirk 13.

use crate::ScspState;

/// Fraction bits of a volume. The lowest one, 84 dB below full, is exact.
const VOLUME_BITS: u32 = 15;

/// Full volume less `steps` steps of 3 dB. Two steps are one half, and an odd
/// one is three quarters.
const fn lowered(steps: u32) -> i32 {
    let (full, half) = (1 << VOLUME_BITS, steps.div_ceil(2));
    if steps % 2 == 0 {
        full >> half
    } else {
        full * 3 / 2 >> half
    }
}

/// The left and right volumes of a send level (3 bits) and a pan (5 bits).
const fn volumes(level: u16, pan: u16) -> [i32; 2] {
    if level == 0 {
        return [0; 2];
    }
    let level = 2 * (7 - level as u32);
    let steps = (pan & 0xF) as u32;
    let near = lowered(level);
    let far = if steps == 0xF {
        0
    } else {
        lowered(level + steps)
    };
    if pan & 0x10 == 0 {
        [far, near]
    } else {
        [near, far]
    }
}

impl ScspState {
    /// The two sides of this sample period.
    pub(crate) fn mix(&self) -> [i16; 2] {
        let mut sum = [0; 2];
        let mut send = |sample: i16, volumes: [i32; 2]| {
            for (sum, volume) in sum.iter_mut().zip(volumes) {
                *sum += i32::from(sample) * volume >> VOLUME_BITS;
            }
        };
        let effects = self.efreg.iter().chain(&self.exts).copied();
        let effects = effects.chain(core::iter::repeat(0));
        for ((slot, registers), effect) in self.playback.iter().zip(&self.slots).zip(effects) {
            let (direct, pan, effect_level, effect_pan) = registers.sends();
            send(slot.output, volumes(direct, pan));
            send(effect, volumes(effect_level, effect_pan));
        }
        let master = match self.master_volume() {
            0 => 0,
            volume => lowered(15 - u32::from(volume)),
        };
        // 64 sends of 16 bits fit in 22 bits, which leaves room for 9 of the
        // 15 bits of the volume.
        sum.map(|side| {
            let side = side * (master >> 7) >> (VOLUME_BITS - 7);
            side.clamp(i16::MIN.into(), i16::MAX.into()) as i16
        })
    }
}
