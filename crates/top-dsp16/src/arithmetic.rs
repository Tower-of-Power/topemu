// SPDX-License-Identifier: MPL-2.0
//! Fixed-point datapath. Every issue reads the previous multiplier result.

use top_state::pod_struct;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Arithmetic {
    pub acc: [i64; 2],
    pub product: i32,
    pub x: u16,
    y: i32,
    control: u16,
    flags: u16,
    counters: [i8; 3],
    sequence: u16,
}

pod_struct!(Arithmetic {
    1 => acc: [i64; 2],
    2 => product: i32,
    3 => x: u16,
    4 => y: i32,
    5 => control: u16 => 0..128,
    6 => flags: u16,
    7 => counters: [i8; 3],
    8 => sequence: u16 => 1..1024,
});

impl Default for Arithmetic {
    fn default() -> Self {
        Self {
            acc: [0; 2],
            product: 0,
            x: 0,
            y: 0,
            control: 0,
            flags: 0,
            counters: [0; 3],
            sequence: 1023,
        }
    }
}

pub(super) fn signed(word: u16) -> i16 {
    i16::from_ne_bytes(word.to_ne_bytes())
}

fn low(value: i64) -> u16 {
    let [a, b, ..] = value.to_le_bytes();
    u16::from_le_bytes([a, b])
}

fn wrap36(value: i64) -> i64 {
    (value << 28) >> 28
}

fn wrap32(value: i64) -> i64 {
    (value << 32) >> 32
}

impl Arithmetic {
    pub fn valid(&self) -> bool {
        self.acc.iter().all(|&a| a == wrap36(a))
            && self.control < 128
            && self.flags & !0xf210 == 0
            && (1..1024).contains(&self.sequence)
    }

    pub fn reset_sequence(&mut self) {
        self.sequence = 1023;
    }

    pub fn read(&self, reg: u16) -> u16 {
        match reg {
            16 => self.x,
            17 => self.y_part(true),
            18 => self.y_part(false),
            19 => self.control,
            20 => self.flags | (low(self.acc[0] >> 32) & 15) | ((low(self.acc[1] >> 32) & 15) << 5),
            _ => low(i64::from(self.counters[usize::from(reg - 21)])),
        }
    }

    pub fn write(&mut self, reg: u16, value: u16) {
        match reg {
            16 => self.x = value,
            17 | 18 => self.set_y(reg == 17, value),
            19 => self.control = value & 0x7f,
            20 => {
                self.flags = value & 0xf210;
                for (index, acc) in self.acc.iter_mut().enumerate() {
                    let guard = i64::from((value >> (index * 5)) & 15);
                    *acc = wrap36((guard << 32) | (*acc & 0xffff_ffff));
                }
            }
            _ => self.counters[usize::from(reg - 21)] = i8::from_le_bytes([value.to_le_bytes()[0]]),
        }
    }

    pub fn y_part(&self, high: bool) -> u16 {
        low(i64::from(self.y) >> if high { 16 } else { 0 })
    }

    pub fn set_y(&mut self, high: bool, word: u16) {
        if high {
            let tail = if self.control & 64 == 0 {
                0
            } else {
                self.y & 0xffff
            };
            self.y = (i32::from(signed(word)) << 16) | tail;
        } else {
            self.y = (self.y & !0xffff) | i32::from(word);
        }
    }

    pub fn extract(&self, index: usize, high: bool) -> u16 {
        let mut value = self.acc[index];
        if self.control & (4 << index) == 0 {
            value = value.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        }
        low(value >> if high { 16 } else { 0 })
    }

    pub fn transfer(&mut self, index: usize, high: bool, word: u16) {
        let acc = &mut self.acc[index];
        if high {
            let tail = if self.control & (16 << index) == 0 {
                0
            } else {
                *acc & 0xffff
            };
            *acc = (i64::from(signed(word)) << 16) | tail;
        } else {
            *acc = (*acc & !0xffff) | i64::from(word);
        }
    }

    fn aligned(&self) -> i64 {
        let product = i64::from(self.product);
        match self.control & 3 {
            1 => product >> 2,
            2 => product << 2,
            _ => product,
        }
    }

    fn commit(&mut self, op: u16, result: i64, write: bool) {
        let value = wrap36(result);
        self.flags = (self.flags & 0x210)
            | (u16::from(value < 0) << 15)
            | (u16::from(value == 0) << 14)
            | (u16::from(value != result) << 13)
            | (u16::from(wrap32(value) != value) << 12);
        if write {
            self.acc[usize::from((op >> 10) & 1)] = value;
        }
    }

    pub fn parallel(&mut self, op: u16) {
        let function = (op >> 5) & 15;
        let source = self.acc[usize::from((op >> 9) & 1)];
        let operand = if function < 8 {
            self.aligned()
        } else {
            i64::from(self.y)
        };
        if function < 4 {
            self.product = i32::from(signed(self.x)) * (self.y >> 16);
        }
        let result = match function {
            2 | 6 => return,
            0 | 4 | 12 => operand,
            1 | 5 | 13 => source + operand,
            8 => source | operand,
            9 => source ^ operand,
            10 | 14 => source & operand,
            _ => source - operand,
        };
        self.commit(op, result, !matches!(function, 10 | 11));
    }

    pub fn condition(&mut self, op: u16, count: bool) -> bool {
        let pair = (op & 31) >> 1;
        let positive = match pair {
            0..=3 => self.flags & (0x8000 >> pair) != 0,
            4 => {
                // U-5662. PI resets the deterministic ten-stage generator.
                let head = self.sequence & 512 != 0;
                let feedback = ((self.sequence >> 9) ^ (self.sequence >> 6)) & 1;
                self.sequence = ((self.sequence << 1) & 1023) | feedback;
                head
            }
            5 | 6 => {
                let counter = &mut self.counters[usize::from(pair - 5)];
                let nonnegative = *counter >= 0;
                if count {
                    *counter = counter.wrapping_add(1);
                }
                nonnegative
            }
            7 => true,
            _ => self.flags & 0xc000 == 0,
        };
        positive ^ (op & 1 != 0)
    }

    pub fn special(&mut self, op: u16) {
        let capture = op & 0x800 == 0;
        if capture {
            self.counters[1] = self.counters[1].wrapping_add(1);
        }
        if !self.condition(op, !capture) {
            return;
        }
        if capture {
            self.counters[2] = self.counters[1];
        }
        let source = self.acc[usize::from((op >> 9) & 1)];
        let function = (op >> 5) & 15;
        let result = match function {
            0..=7 => {
                let distance = [1, 4, 8, 16][usize::from(function / 2)];
                if function & 1 == 0 {
                    source >> distance
                } else {
                    wrap32(source << distance)
                }
            }
            8 => self.aligned(),
            9 => (source & !0xffff) + 0x1_0000,
            11 => wrap32((source + 0x8000 - i64::from(source < 0)) & !0xffff),
            12 => i64::from(self.y),
            13 => source + 1,
            14 => source,
            _ => -source,
        };
        self.commit(op, result, true);
    }
}
