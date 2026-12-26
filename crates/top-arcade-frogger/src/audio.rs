// SPDX-License-Identifier: MPL-2.0
//! Sound board, references [1] pp. 86,89 and [2] in lib.rs.
//! The fixed-point mix is an approximation (U-5814).

use crate::Board;
use top_bus::CycleKind;
use top_state::Pod;

pub(super) fn timer(clocks: u64) -> u8 {
    let count = clocks % 2560;
    let tap = |bit: u32| u8::from(count & (1_u64 << bit) != 0);
    0x26 | (tap(8) << 4) | (tap(10) << 3) | (tap(11) << 6) | (u8::from(clocks % 5120 >= 2560) << 7)
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Filter {
    #[id(1)]
    switches: u8,
    #[id(2)]
    levels: [i32; 3],
    #[id(3)]
    dc: i32,
}

impl Filter {
    pub const RESET: Self = Self {
        switches: 0,
        levels: [0; 3],
        dc: 0,
    };

    pub fn valid(self) -> bool {
        self.switches < 64
            && self
                .levels
                .into_iter()
                .chain([self.dc])
                .all(|v| (0..=32767 * 256).contains(&v))
    }

    // Q8 levels. Backward Euler with R = 1k || 5.1k and selectable
    // shunts. Time step 1/48000 s. Approximate AC coupling at 20 Hz.
    fn sample(&mut self, channels: [u16; 3]) -> i16 {
        for (i, (level, dac)) in self.levels.iter_mut().zip(channels).enumerate() {
            let select = usize::from((self.switches >> (2 * i)) & 3);
            let nf = [0, 220, 47, 267][select];
            let diff = i32::from(dac) * 256 - *level;
            *level += diff * 100 / (100 + 4 * nf);
        }
        let avg = self.levels.iter().sum::<i32>() / 3;
        self.dc += (avg - self.dc) / 384;
        i16::try_from((avg - self.dc) / 256).unwrap_or_default()
    }
}

impl Board {
    pub(super) fn mix(&mut self) -> i16 {
        let sample = self.regs.filter.sample(self.ay.output().channels());
        if self.regs.sound.read(1, 0) & 16 == 0 {
            sample
        } else {
            0
        }
    }

    pub(super) fn sound_access(&mut self, kind: CycleKind, addr: usize, data: u8) -> u8 {
        let mem = addr & 0x7fff;
        match kind {
            CycleKind::Iack => self.regs.irq = false,
            CycleKind::IoRead if addr & 64 != 0 => {
                let command = self.regs.sound.read(0, 0xff);
                return self
                    .ay
                    .read_data_with_ports(command, timer(self.regs.clocks[1]))
                    .unwrap_or(0xff);
            }
            CycleKind::IoWrite if addr & 64 != 0 => self.ay.write_data(data),
            CycleKind::IoWrite if addr & 128 != 0 => self.ay.write_select(data),
            CycleKind::IoRead | CycleKind::IoWrite => {}
            CycleKind::Write => match mem {
                0x4000..=0x5fff => assert!(self.sound_ram.set(mem & 1023, data)),
                0x6000..=0x7fff => self.regs.filter.switches = (mem >> 6).to_le_bytes()[0] & 63,
                _ => {}
            },
            _ => match mem {
                0..=0x1fff => return self.regions.sound[mem],
                0x4000..=0x5fff => return self.sound_ram.bytes()[mem & 1023],
                _ => {}
            },
        }
        0xff
    }
}
