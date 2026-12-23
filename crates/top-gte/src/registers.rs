// SPDX-License-Identifier: MPL-2.0
//! Register read and write forms, spec "Register / port map" and §7 to §9.

use crate::{Gte, flag};

/// Two 16-bit fields in one register word, the first in bits 15..0.
fn pack(low: i16, high: i16) -> u32 {
    u32::from(low as u16) | (u32::from(high as u16) << 16)
}

/// A 16-bit register read as a sign-extended word.
fn extend(value: i16) -> u32 {
    i32::from(value) as u32
}

/// Word 0 to 4 of a matrix: two elements per word in row-major order, the
/// ninth alone and sign-extended.
fn matrix_read(matrix: [[i16; 3]; 3], word: usize) -> u32 {
    let element = |index: usize| matrix[index / 3][index % 3];
    if word == 4 {
        extend(element(8))
    } else {
        pack(element(word * 2), element(word * 2 + 1))
    }
}

fn matrix_write(matrix: &mut [[i16; 3]; 3], word: usize, value: u32) {
    let first = word * 2;
    matrix[first / 3][first % 3] = value as i16;
    if word < 4 {
        let second = first + 1;
        matrix[second / 3][second % 3] = (value >> 16) as i16;
    }
}

impl Gte {
    /// IRGB and ORGB: IR1 to IR3 divided by `0x80` and saturated to five
    /// bits each, red in bits 4..0 (spec §8). No flag is set.
    fn colour_readback(&self) -> u32 {
        let mut word = 0;
        for axis in 0..3 {
            let field = (i32::from(self.s.ir[axis + 1]) >> 7).clamp(0, 0x1f);
            word |= (field as u32) << (5 * axis);
        }
        word
    }

    /// LZCR: the number of leading bits of LZCS equal to its sign bit,
    /// 1 to 32 (spec §9).
    const fn leading_count(&self) -> u32 {
        if self.s.lzcs < 0 {
            self.s.lzcs.leading_ones()
        } else {
            self.s.lzcs.leading_zeros()
        }
    }

    /// Reads data register `index & 31` (`MFC2`, `SWC2`).
    #[must_use]
    pub fn read_data(&self, index: u8) -> u32 {
        match index & 31 {
            n @ (0 | 2 | 4) => {
                let vector = self.s.v[usize::from(n / 2)];
                pack(vector[0], vector[1])
            }
            n @ (1 | 3 | 5) => extend(self.s.v[usize::from(n / 2)][2]),
            6 => self.s.rgbc,
            7 => u32::from(self.s.otz),
            n @ 8..=11 => extend(self.s.ir[usize::from(n - 8)]),
            n @ 12..=14 => {
                let point = self.s.sxy[usize::from(n - 12)];
                pack(point[0], point[1])
            }
            15 => pack(self.s.sxy[2][0], self.s.sxy[2][1]),
            n @ 16..=19 => u32::from(self.s.sz[usize::from(n - 16)]),
            n @ 20..=22 => self.s.rgb[usize::from(n - 20)],
            23 => self.s.res1,
            n @ 24..=27 => self.s.mac[usize::from(n - 24)] as u32,
            28 | 29 => self.colour_readback(),
            30 => self.s.lzcs as u32,
            _ => self.leading_count(),
        }
    }

    /// Writes data register `index & 31` (`MTC2`, `LWC2`). ORGB and LZCR
    /// are read-only and ignore the write.
    pub fn write_data(&mut self, index: u8, value: u32) {
        let low = value as i16;
        let high = (value >> 16) as i16;
        match index & 31 {
            n @ (0 | 2 | 4) => {
                let vector = &mut self.s.v[usize::from(n / 2)];
                vector[0] = low;
                vector[1] = high;
            }
            n @ (1 | 3 | 5) => self.s.v[usize::from(n / 2)][2] = low,
            6 => self.s.rgbc = value,
            7 => self.s.otz = value as u16,
            n @ 8..=11 => self.s.ir[usize::from(n - 8)] = low,
            n @ 12..=14 => self.s.sxy[usize::from(n - 12)] = [low, high],
            15 => self.s.sxy = [self.s.sxy[1], self.s.sxy[2], [low, high]],
            n @ 16..=19 => self.s.sz[usize::from(n - 16)] = value as u16,
            n @ 20..=22 => self.s.rgb[usize::from(n - 20)] = value,
            23 => self.s.res1 = value,
            n @ 24..=27 => self.s.mac[usize::from(n - 24)] = value as i32,
            28 => {
                for axis in 0..3 {
                    let field = (value >> (5 * axis)) & 0x1f;
                    self.s.ir[axis + 1] = (field * 0x80) as i16;
                }
            }
            30 => self.s.lzcs = value as i32,
            _ => {}
        }
    }

    /// Reads control register `index & 31` (`CFC2`).
    #[must_use]
    pub fn read_control(&self, index: u8) -> u32 {
        match index & 31 {
            n @ 0..=4 => matrix_read(self.s.rt, usize::from(n)),
            n @ 5..=7 => self.s.tr[usize::from(n - 5)] as u32,
            n @ 8..=12 => matrix_read(self.s.ll, usize::from(n - 8)),
            n @ 13..=15 => self.s.bk[usize::from(n - 13)] as u32,
            n @ 16..=20 => matrix_read(self.s.lc, usize::from(n - 16)),
            n @ 21..=23 => self.s.fc[usize::from(n - 21)] as u32,
            24 => self.s.ofx as u32,
            25 => self.s.ofy as u32,
            // H is unsigned in every calculation but reads back
            // sign-extended (spec §9).
            26 => extend(self.s.h as i16),
            27 => extend(self.s.dqa),
            28 => self.s.dqb as u32,
            29 => extend(self.s.zsf3),
            30 => extend(self.s.zsf4),
            _ => self.s.flag,
        }
    }

    /// Writes control register `index & 31` (`CTC2`).
    pub fn write_control(&mut self, index: u8, value: u32) {
        match index & 31 {
            n @ 0..=4 => matrix_write(&mut self.s.rt, usize::from(n), value),
            n @ 5..=7 => self.s.tr[usize::from(n - 5)] = value as i32,
            n @ 8..=12 => matrix_write(&mut self.s.ll, usize::from(n - 8), value),
            n @ 13..=15 => self.s.bk[usize::from(n - 13)] = value as i32,
            n @ 16..=20 => matrix_write(&mut self.s.lc, usize::from(n - 16), value),
            n @ 21..=23 => self.s.fc[usize::from(n - 21)] = value as i32,
            24 => self.s.ofx = value as i32,
            25 => self.s.ofy = value as i32,
            26 => self.s.h = value as u16,
            27 => self.s.dqa = value as i16,
            28 => self.s.dqb = value as i32,
            29 => self.s.zsf3 = value as i16,
            30 => self.s.zsf4 = value as i16,
            _ => self.s.flag = flag::with_error(value & flag::WRITABLE),
        }
    }
}
