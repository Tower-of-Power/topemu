// SPDX-License-Identifier: MPL-2.0
//! YM2610 ADPCM-A, OPNB spec §4.
use super::PcmBus;
use top_state::pod_struct;

const ADDRESS_MASK: u32 = 0x0f_ffff;
const STEPS: [i16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
const INDEX_CHANGE: [i8; 8] = [-1, -1, -1, -1, 2, 5, 7, 9];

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

    fn clock<P: PcmBus + ?Sized>(&mut self, pcm: &P) -> bool {
        if !self.active {
            self.predictor = 0;
            return false;
        }
        let nibble = if self.low_next {
            self.address = self.address.wrapping_add(1);
            self.byte & 15
        } else {
            if self.address & ADDRESS_MASK == ((u32::from(self.end) + 1) << 8) & ADDRESS_MASK {
                self.active = false;
                self.predictor = 0;
                return true;
            }
            self.byte = if self.address <= ADDRESS_MASK {
                pcm.read_a(self.address)
            } else {
                0
            };
            self.byte >> 4
        };
        self.low_next = !self.low_next;
        let magnitude = usize::from(nibble & 7);
        let step = STEPS[usize::from(self.step.to_ne_bytes()[0])];
        let delta = (2 * i16::from(nibble & 7) + 1) * step / 8;
        let predictor = self.predictor + if nibble & 8 == 0 { delta } else { -delta };
        self.predictor = (predictor << 4) >> 4;
        self.step = (self.step + INDEX_CHANGE[magnitude]).clamp(0, 48);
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

    pub(super) fn clock<P: PcmBus + ?Sized>(&mut self, pcm: &P) {
        for (i, voice) in self.voices.iter_mut().enumerate() {
            if voice.clock(pcm) {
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
        assert!(!voice.clock::<[u8]>(&[0x7f]));
        assert_eq!((voice.predictor, voice.step), (854, 48));
        assert!(!voice.clock::<[u8]>(&[0]));
        assert_eq!((voice.predictor, voice.step), (2040, 48));

        voice.start();
        voice.predictor = -2040;
        voice.step = 48;
        assert!(!voice.clock::<[u8]>(&[0xf7]));
        assert_eq!((voice.predictor, voice.step), (-854, 48));
        assert!(!voice.clock::<[u8]>(&[0]));
        assert_eq!((voice.predictor, voice.step), (-2040, 48));

        voice.start();
        assert!(!voice.clock::<[u8]>(&[0]));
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
            assert!(!voice.clock::<[u8]>(&[0x11; 256]));
        }
        voice.end = 0;
        assert!(!voice.clock::<[u8]>(&[])); // The second nibble was already latched.
        assert!(voice.clock::<[u8]>(&[]));
        voice.start = 0x1000;
        voice.end = 0x1000;
        voice.start();
        assert!(!voice.clock::<[u8]>(&[0x77; 256]));
        assert_eq!(voice.predictor, 2); // Out-of-range resolves to a zero byte.
        assert!(!voice.clock::<[u8]>(&[]));
        voice.start = 0;
        voice.start();
        assert!(!voice.clock::<[u8]>(&[0x70]));
        assert_eq!((voice.predictor, voice.step), (30, 9));
    }
}
