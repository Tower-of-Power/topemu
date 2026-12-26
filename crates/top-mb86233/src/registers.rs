// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use crate::low_half;

pub(super) const ZERO: u8 = 2;
pub(super) const NEGATIVE: u8 = 8;

/// Architectural state visible without a bus access. Arithmetic values
/// are raw register bits. The newest return address is at index zero.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub pc: u16,
    pub returns: [u16; 4],
    pub sp: u16,
    pub base: [u16; 2],
    pub index: [u16; 2],
    pub step: [u16; 2],
    pub size: u8,
    pub count: [u8; 2],
    pub repeat: u8,
    pub repeat_arg: u8,
    pub shift: u8,
    pub mode: u16,
    pub mask: u16,
    pub a: u32,
    pub b: u32,
    pub d: u32,
    pub p: u32,
    pub(super) condition: u8,
    /// IEEE exception bits from the last ALU operation, in the encoding of
    /// [`top_softfloat::Flags::IEEE`]. Diagnostic only.
    pub exceptions: u16,
}

pod_struct!(Registers {
    1 => pc: u16,
    2 => returns: [u16; 4],
    3 => sp: u16,
    4 => base: [u16; 2],
    5 => index: [u16; 2],
    6 => step: [u16; 2],
    7 => size: u8 => 0..8,
    8 => count: [u8; 2],
    9 => repeat: u8,
    10 => repeat_arg: u8,
    11 => shift: u8,
    12 => mode: u16,
    13 => mask: u16,
    14 => a: u32,
    15 => b: u32,
    16 => d: u32,
    17 => p: u32,
    18 => condition: u8,
    19 => exceptions: u16 => 0..32,
});

impl Registers {
    pub(super) const RESET: Self = Self {
        pc: 0,
        returns: [0; 4],
        sp: 0,
        base: [0; 2],
        index: [0; 2],
        step: [0; 2],
        size: 0,
        count: [1; 2],
        repeat: 1,
        repeat_arg: 1,
        shift: 0,
        mode: 1,
        mask: 0,
        a: 0,
        b: 0,
        d: 0,
        p: 0,
        condition: ZERO,
        exceptions: 0,
    };

    pub(super) fn valid(&self) -> bool {
        self.size < 8 && matches!(self.condition, 0 | ZERO | NEGATIVE) && self.exceptions < 32
    }

    /// The D condition is latched by the ALU, even when a simultaneous
    /// transfer wins the D write. Counter flags reflect live counter values.
    #[must_use]
    pub fn status(&self) -> u32 {
        0x3800_0001
            | u32::from(self.condition)
            | (u32::from(self.count[0] == 1) << 30)
            | (u32::from(self.count[1] == 1) << 31)
    }

    pub(super) fn advance(&mut self) {
        if self.repeat == 1 {
            self.pc = self.pc.wrapping_add(1);
        } else {
            self.repeat = self.repeat.wrapping_sub(1);
        }
    }

    fn arithmetic(&self, selector: u8) -> Option<(u32, u8)> {
        Some(match selector {
            0x10..=0x12 => (self.a, selector - 0x10),
            0x13..=0x15 => (self.b, selector - 0x13),
            0x19..=0x1b => (self.d, selector - 0x19),
            0x1c..=0x1e => (self.p, selector - 0x1c),
            _ => return None,
        })
    }

    pub(super) fn read(&self, selector: u8) -> Option<u32> {
        let n = usize::from(selector & 1);
        Some(match selector {
            0..=1 => u32::from(self.base[n]),
            2..=3 => u32::from(self.index[n]),
            0x0c..=0x0d => u32::from(self.count[n]),
            0x1f => u32::from(self.shift),
            0x34 => u32::from(self.repeat_arg),
            _ => {
                let (bits, part) = self.arithmetic(selector)?;
                match part {
                    0 => bits,
                    1 => (bits >> 23) & 0xff,
                    _ => (bits & 0x007f_ffff) | (bits >> 31).wrapping_neg() << 23,
                }
            }
        })
    }

    pub(super) fn writable(&self, selector: u8) -> bool {
        matches!(selector, 0..=3 | 5..=6 | 8 | 0x0a | 0x0c..=0x0d | 0x0f | 0x1f | 0x34 | 0x3c)
            || self.arithmetic(selector).is_some()
    }

    pub(super) fn write(&mut self, selector: u8, value: u32) {
        let n = usize::from(selector & 1);
        let half = low_half(value);
        let byte = value.to_le_bytes()[0];
        match selector {
            0..=1 => self.base[n] = half,
            2..=3 => self.index[n] = half,
            5..=6 => self.step[usize::from(selector - 5)] = half,
            8 => self.sp = half,
            0x0a => self.size = byte & 7,
            0x0c..=0x0d => self.count[n] = byte,
            0x0f => {}
            0x1f => self.shift = byte,
            0x34 => self.repeat_arg = byte,
            0x3c => self.mask = half,
            _ => {
                let (old, part) = self
                    .arithmetic(selector)
                    .expect("decoded arithmetic destination");
                let bits = match part {
                    0 => value,
                    1 => (old & 0x807f_ffff) | (u32::from(byte) << 23),
                    _ => (old & 0x7f80_0000) | (value & 0x007f_ffff) | ((value & 0x0080_0000) << 8),
                };
                match selector - part {
                    0x10 => self.a = bits,
                    0x13 => self.b = bits,
                    0x19 => self.d = bits,
                    _ => self.p = bits,
                }
            }
        }
    }
}
