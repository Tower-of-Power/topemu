// SPDX-License-Identifier: MPL-2.0
//! YM2610 ADPCM-A, OPNB spec §§4 and 8.5.
use super::PcmBus;
use top_state::pod_struct;

const OFFSET_MASK: u32 = 0x0f_ffff;
const BANK_MASK: u32 = 0xf0_0000;
/// YM2610 ADPCM-A step sizes indexed by step index `0..=48` (OPNB spec §4.2).
pub const STEPS: [i16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
/// Step-index change selected by the low three bits of an ADPCM-A nibble.
pub const INDEX_CHANGE: [i8; 8] = [-1, -1, -1, -1, 2, 5, 7, 9];

/// Wrap an integer into the 12-bit signed range `-2048..=2047`.
#[must_use]
pub const fn wrap_i12(value: i32) -> i16 {
    let bytes = value.to_le_bytes();
    ((i16::from_le_bytes([bytes[0], bytes[1]])) << 4) >> 4
}

/// Decode one ADPCM-A nibble, returning the next `(predictor, step)`.
///
/// `step` is clamped to `0..=48`, only the low four bits of `nibble` are used,
/// and the predictor wraps modulo 4096 into `-2048..=2047`.
#[must_use]
pub fn decode_nibble(predictor: i16, step: i8, nibble: u8) -> (i16, i8) {
    let step = step.clamp(0, 48);
    let step_index = usize::from(step.to_ne_bytes()[0]);
    let delta = i32::from(2 * i16::from(nibble & 7) + 1) * i32::from(STEPS[step_index]) / 8;
    let raw = i32::from(predictor) + if nibble & 8 == 0 { delta } else { -delta };
    let next_step = (step + INDEX_CHANGE[usize::from(nibble & 7)]).clamp(0, 48);
    (wrap_i12(raw), next_step)
}

#[inline]
fn step_in_range(predictor: i16, step: i8, nibble: u8) -> (i16, i8) {
    let magnitude = usize::from(nibble & 7);
    let step_size = STEPS[usize::from(step.to_ne_bytes()[0])];
    let delta = (2 * i16::from(nibble & 7) + 1) * step_size / 8;
    let predictor = predictor + if nibble & 8 == 0 { delta } else { -delta };
    (
        (predictor << 4) >> 4,
        (step + INDEX_CHANGE[magnitude]).clamp(0, 48),
    )
}

#[derive(Clone, Copy)]
pub(super) struct Voice {
    start: u16,
    end: u16,
    level_pan: u8,
    active: bool,
    low_next: bool,
    byte: u8,
    address: u32,
    predictor: i16,
    step: i8,
}

pod_struct!(Voice {
    1 => start: u16, 2 => end: u16, 3 => level_pan: u8, 4 => active: bool,
    5 => low_next: bool, 6 => byte: u8, 7 => address: u32,
    8 => predictor: i16 => (-2048)..2048, 9 => step: i8 => 0..49,
});

impl Voice {
    const RESET: Self = Self {
        start: 0,
        end: 0,
        level_pan: 0xdf,
        active: false,
        low_next: false,
        byte: 0,
        address: 0,
        predictor: 0,
        step: 0,
    };

    fn start(&mut self) {
        self.active = true;
        self.low_next = false;
        self.byte = 0;
        self.address = u32::from(self.start) << 8;
        self.predictor = 0;
        self.step = 0;
    }

    fn clock<P: PcmBus + ?Sized>(&mut self, pcm: &P, banked: bool) -> bool {
        if !self.active {
            self.predictor = 0;
            return false;
        }
        let nibble = if self.low_next {
            let next = self.address.wrapping_add(1);
            self.address = if banked {
                (self.address & BANK_MASK) | (next & OFFSET_MASK)
            } else {
                next
            };
            self.byte & 15
        } else {
            if self.address & OFFSET_MASK == ((u32::from(self.end) + 1) << 8) & OFFSET_MASK {
                self.active = false;
                self.predictor = 0;
                return true;
            }
            // Cartridges drive all four bank pins. CD has one bounded RAM.
            self.byte = if banked || self.address <= OFFSET_MASK {
                pcm.read_a(self.address)
            } else {
                0
            };
            self.byte >> 4
        };
        self.low_next = !self.low_next;
        (self.predictor, self.step) = step_in_range(self.predictor, self.step, nibble);
        false
    }

    fn mix(self, master: u8, stereo: &mut [i32; 2]) {
        let attenuation = (63 - master) + (31 - (self.level_pan & 31));
        if attenuation < 63 {
            let gain = i32::from(15 - (attenuation & 7));
            let scaled = ((i32::from(self.predictor) * gain) >> (1 + (attenuation >> 3))) & !3;
            pan_add(self.level_pan, scaled, stereo);
        }
    }
}

pub(super) fn pan_add(pan: u8, level: i32, stereo: &mut [i32; 2]) {
    if pan & 0x80 != 0 {
        stereo[0] += level;
    }
    if pan & 0x40 != 0 {
        stereo[1] += level;
    }
}

#[derive(Clone, Copy)]
pub(super) struct Adpcm {
    voices: [Voice; 6],
    master: u8,
    flags: u8,
    mask: u8,
}

pod_struct!(Adpcm {
    1 => voices: [Voice; 6], 2 => master: u8 => 0..64,
    3 => flags: u8 => 0..64, 4 => mask: u8 => 0..64,
});

/// Names the fetching voice to the board's bus.
struct VoiceBus<'a, P: ?Sized> {
    pcm: &'a P,
    voice: u8,
}

impl<P: PcmBus + ?Sized> PcmBus for VoiceBus<'_, P> {
    #[inline]
    fn read_a(&self, address: u32) -> u8 {
        self.pcm.read_a_for(self.voice, address)
    }

    #[inline]
    fn read_b(&self, address: u32) -> u8 {
        self.pcm.read_b(address)
    }
}

impl Adpcm {
    pub(super) const RESET: Self = Self {
        voices: [Voice::RESET; 6],
        master: 0,
        flags: 0,
        mask: 0,
    };

    pub(super) fn write(&mut self, addr: u8, data: u8) {
        match addr {
            0 => {
                for (i, voice) in self.voices.iter_mut().enumerate() {
                    if data & (1 << i) != 0 {
                        if data & 0x80 == 0 {
                            voice.start();
                        } else {
                            voice.active = false;
                        }
                    }
                }
            }
            1 => self.master = data & 63,
            _ => {
                let Some(voice) = self.voices.get_mut(usize::from(addr & 7)) else {
                    return;
                };
                match addr & !7 {
                    0x08 => voice.level_pan = data,
                    0x10 => voice.start = u16::from_le_bytes([data, voice.start.to_le_bytes()[1]]),
                    0x18 => voice.start = u16::from_le_bytes([voice.start.to_le_bytes()[0], data]),
                    0x20 => voice.end = u16::from_le_bytes([data, voice.end.to_le_bytes()[1]]),
                    0x28 => voice.end = u16::from_le_bytes([voice.end.to_le_bytes()[0], data]),
                    _ => {}
                }
            }
        }
    }

    pub(super) const fn status(self) -> u8 {
        self.flags & !self.mask
    }

    pub(super) fn mask(&mut self, bits: u8) {
        self.mask = bits & 63;
        self.flags &= !self.mask;
    }

    pub(super) fn clock<P: PcmBus + ?Sized>(&mut self, pcm: &P, banked: bool) {
        for (i, voice) in (0_u8..).zip(&mut self.voices) {
            if voice.clock(&VoiceBus { pcm, voice: i }, banked) {
                self.flags |= 1 << i;
            }
        }
    }

    pub(super) fn mix(&self, stereo: &mut [i32; 2]) {
        self.mix_solo(stereo, None);
    }

    /// Add voices into `stereo` without clocking them. `None` adds all six
    /// voices, `Some(v)` adds only voice `v`, and an out-of-range `v` adds
    /// none.
    pub(super) fn mix_solo(&self, stereo: &mut [i32; 2], solo: Option<u8>) {
        for (i, voice) in self.voices.iter().enumerate() {
            if solo.is_none_or(|selected| usize::from(selected) == i) {
                voice.mix(self.master, stereo);
            }
        }
    }

    /// Add only the voices selected by `mask` into `stereo` without clocking them.
    pub(super) fn mix_masked(&self, stereo: &mut [i32; 2], mask: crate::StemMask) {
        for (i, voice) in self.voices.iter().enumerate() {
            if mask.adpcm_a(u8::try_from(i).unwrap_or(u8::MAX)) {
                voice.mix(self.master, stereo);
            }
        }
    }

    pub(super) fn inspect(&self) -> crate::inspect::AdpcmASnapshot {
        let voices = core::array::from_fn(|i| {
            let voice = &self.voices[i];
            let bit = 1u8 << i;
            crate::inspect::AdpcmAVoiceSnapshot {
                active: voice.active,
                level: voice.level_pan & 31,
                pan: [voice.level_pan & 0x80 != 0, voice.level_pan & 0x40 != 0],
                start_addr: u32::from(voice.start) << 8,
                end_addr: (u32::from(voice.end) << 8) | 0xff,
                current_addr: voice.address,
                predictor: voice.predictor,
                step_index: voice.step.to_ne_bytes()[0],
                end_flag: self.flags & bit != 0,
                masked: self.mask & bit != 0,
            }
        });
        crate::inspect::AdpcmASnapshot {
            master_level: self.master,
            end_flags: self.flags,
            end_mask: self.mask,
            voices,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predictor_wraps_in_both_directions_and_step_index_hits_both_rails() {
        let mut voice = Voice {
            active: true,
            predictor: 2040,
            step: 48,
            ..Voice::RESET
        };
        assert!(!voice.clock::<[u8]>(&[0x7f], false));
        assert_eq!((voice.predictor, voice.step), (854, 48));
        assert!(!voice.clock::<[u8]>(&[0], false));
        assert_eq!((voice.predictor, voice.step), (2040, 48));

        voice.start();
        voice.predictor = -2040;
        voice.step = 48;
        assert!(!voice.clock::<[u8]>(&[0xf7], false));
        assert_eq!((voice.predictor, voice.step), (-854, 48));
        assert!(!voice.clock::<[u8]>(&[0], false));
        assert_eq!((voice.predictor, voice.step), (-2040, 48));

        voice.start();
        assert!(!voice.clock::<[u8]>(&[0], false));
        assert_eq!((voice.predictor, voice.step), (2, 0));
    }

    #[test]
    fn live_end_and_rekey_use_separate_register_and_cursor_state() {
        let mut voice = Voice {
            end: 1,
            ..Voice::RESET
        };
        voice.start();
        for _ in 0..511 {
            assert!(!voice.clock::<[u8]>(&[0x11; 256], false));
        }
        voice.end = 0;
        assert!(!voice.clock::<[u8]>(&[], false)); // The second nibble was already latched.
        assert!(voice.clock::<[u8]>(&[], false));
        voice.start = 0x1000;
        voice.end = 0x1000;
        voice.start();
        assert!(!voice.clock::<[u8]>(&[0x77; 256], false));
        assert_eq!(voice.predictor, 2); // Out-of-range resolves to a zero byte.
        assert!(!voice.clock::<[u8]>(&[], false));
        voice.start = 0;
        voice.start();
        assert!(!voice.clock::<[u8]>(&[0x70], false));
        assert_eq!((voice.predictor, voice.step), (30, 9));
    }

    fn legacy_decode_nibble(predictor: i16, step: i8, nibble: u8) -> (i16, i8) {
        let step = step.clamp(0, 48);
        let step_index = usize::from(step.to_ne_bytes()[0]);
        let delta = i32::from(2 * i16::from(nibble & 7) + 1) * i32::from(STEPS[step_index]) / 8;
        let raw = i32::from(predictor) + if nibble & 8 == 0 { delta } else { -delta };
        let wrapped = raw.rem_euclid(4096);
        let signed = if wrapped >= 2048 {
            wrapped - 4096
        } else {
            wrapped
        };
        let next_predictor = i16::try_from(signed).unwrap_or(0);
        let next_step = (step + INDEX_CHANGE[usize::from(nibble & 7)]).clamp(0, 48);
        (next_predictor, next_step)
    }

    #[test]
    fn decode_nibble_matches_voice_clock_and_legacy_formula() {
        for predictor in [-2048_i16, -2047, -1000, -1, 0, 1, 1000, 2046, 2047] {
            for step in 0_i8..=48 {
                for nibble in 0_u8..16 {
                    let expected = legacy_decode_nibble(predictor, step, nibble);
                    assert_eq!(decode_nibble(predictor, step, nibble), expected);
                    let mut voice = Voice {
                        active: true,
                        end: 1,
                        predictor,
                        step,
                        ..Voice::RESET
                    };
                    assert!(!voice.clock::<[u8]>(&[nibble << 4], false));
                    assert_eq!((voice.predictor, voice.step), expected);
                }
            }
        }
        for (predictor, step, nibble) in [
            (i16::MIN, -10, 0xff),
            (i16::MAX, 49, 0x07),
            (-2000, 127, 0x0f),
            (2047, 48, 0x77),
        ] {
            assert_eq!(
                decode_nibble(predictor, step, nibble),
                legacy_decode_nibble(predictor, step, nibble)
            );
        }
        assert_eq!(wrap_i12(i32::MIN), 0);
        assert_eq!(wrap_i12(i32::MAX), -1);
        assert_eq!(wrap_i12(-2049), 2047);
        assert_eq!(wrap_i12(2048), -2048);

        let stream: [u8; 8] = [0x77, 0x77, 0xf7, 0x08, 0x5a, 0xc3, 0x00, 0x7f];
        let mut voice = Voice {
            end: 1,
            ..Voice::RESET
        };
        voice.start();
        let (mut predictor, mut step) = (0_i16, 0_i8);
        for byte in stream {
            for nibble in [byte >> 4, byte & 15] {
                let expected = legacy_decode_nibble(predictor, step, nibble);
                (predictor, step) = decode_nibble(predictor, step, nibble);
                assert_eq!((predictor, step), expected);
                assert!(!voice.clock::<[u8]>(&stream, false));
                assert_eq!((voice.predictor, voice.step), expected);
            }
        }
    }
}
