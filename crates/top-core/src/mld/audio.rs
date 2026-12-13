// SPDX-License-Identifier: MPL-2.0
//! Disc levels per overlay-audio §5. Keep the two signed areas separate
//! until both have closed the same power-on grid interval.
use super::Bridge;
use top_audio::PcmInput;
use top_state::pod_struct;

pub(crate) type Levels = [[i16; 2]; 2];

#[derive(Clone, Copy)]
pub(crate) struct Sound {
    attenuation: [u8; 2],
    mute: [bool; 2],
    pub inputs: [PcmInput; 2],
}
pod_struct!(Sound {1=>attenuation:[u8;2],2=>mute:[bool;2],3=>inputs:[PcmInput;2]});

impl Sound {
    pub(super) const COLD: Self = Self {
        attenuation: [0; 2],
        mute: [false; 2],
        inputs: [PcmInput::SILENT; 2],
    };

    pub(super) fn write(&mut self, control: u8, index: usize, byte: u8) {
        if control & 2 == 0 {
            return;
        }
        for i in 0..2 {
            if control & 4 == 0 || i == usize::from(control & 1) {
                if control & 8 == 0 {
                    self.attenuation[i] = byte;
                    self.mute[i] = false;
                } else if index == 0x1e {
                    self.mute[i] = true;
                }
            }
        }
    }
}

fn select(raw: [i16; 2], route: u8, i: usize) -> i32 {
    i32::from(
        raw[match route {
            1 => 0,
            2 => 1,
            _ => i,
        }],
    )
}

impl Bridge {
    pub(crate) fn levels(&self) -> Levels {
        let p = &self.transport;
        let mut out = [[0; 2]; 2];
        if !self.loaded() || p.mode >> 4 == 2 {
            return out;
        }
        let mode = self.input[1] >> 6;
        let d = self.input[0xd];
        let a = self.input[0xe];
        let gain = if mode == 0 || d >> 6 == 3 {
            255
        } else {
            i32::from(self.input[0xf])
        };
        if p.next_pair.is_some() && (mode != 1 || d & 16 == 0) && (mode == 0 || d >> 6 != 2) {
            let route = if mode == 0 && d & 3 == 3 { 1 } else { d & 3 };
            let divisor = if route == 3 { 510 } else { 255 };
            out[0] = core::array::from_fn(|i| {
                i16::try_from(select(p.digital_pair, route, i) * gain / divisor).unwrap()
            });
        }
        if (mode >= 2 || mode == 1 && d & 16 != 0) && a & 128 == 0 && a & 3 != 3 {
            out[1] = core::array::from_fn(|i| {
                if self.sound.mute[i] {
                    return 0;
                }
                let scale = 256 - i32::from(self.sound.attenuation[i]);
                i16::try_from(select(p.analog_pair, a & 3, i) * scale / 256).unwrap()
            });
        }
        out
    }
}
