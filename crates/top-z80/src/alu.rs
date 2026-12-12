// SPDX-License-Identifier: MPL-2.0
use crate::{
    Silicon, Z80,
    operands::{hi, lo, pair},
};

pub(super) const C: u8 = 0x01;
pub(super) const N: u8 = 0x02;
pub(super) const PV: u8 = 0x04;
pub(super) const X: u8 = 0x08;
pub(super) const H: u8 = 0x10;
pub(super) const Y: u8 = 0x20;
pub(super) const Z: u8 = 0x40;
pub(super) const S: u8 = 0x80;
pub(super) const XY: u8 = X | Y;

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum ByteAlu {
    Add,
    Adc,
    Sub,
    Sbc,
    And,
    Xor,
    Or,
    Cp,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum WordAlu {
    Add,
    Adc,
    Sbc,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum Rotate {
    Rlc,
    Rrc,
    Rl,
    Rr,
    Sla,
    Sra,
    Sll,
    Srl,
}

// tablegen: selector
#[derive(Clone, Copy, Debug)]
pub(super) enum Cb {
    Rotate(Rotate),
    Bit,
    Res,
    Set,
}

pub(super) const fn flag(test: bool, mask: u8) -> u8 {
    if test { mask } else { 0 }
}

pub(super) const fn szxy(value: u8) -> u8 {
    (value & (S | XY)) | flag(value == 0, Z)
}

pub(super) const fn parity(value: u8) -> bool {
    value.count_ones() % 2 == 0
}

pub(super) const fn szp(value: u8) -> u8 {
    szxy(value) | flag(parity(value), PV)
}

fn arithmetic(left: u8, right: u8, carry: u8, sub: bool) -> (u8, u8) {
    let (first, c1) = if sub {
        left.overflowing_sub(right)
    } else {
        left.overflowing_add(right)
    };
    let (value, c2) = if sub {
        first.overflowing_sub(carry)
    } else {
        first.overflowing_add(carry)
    };
    let same_sign = (left ^ right) & S == 0;
    let overflow = same_sign != sub && (left ^ value) & S != 0;
    let flags = szxy(value)
        | ((left ^ right ^ value) & H)
        | flag(c1 || c2, C)
        | flag(overflow, PV)
        | flag(sub, N);
    (value, flags)
}

impl Z80 {
    pub(super) fn set_flags(&mut self, flags: u8) {
        self.st.regs.f = flags;
        self.st.regs.q = flags;
    }

    pub(super) fn alu_byte(&mut self, op: ByteAlu, right: u8) {
        let a = self.st.regs.a;
        let c = self.st.regs.f & C;
        let (value, flags) = match op {
            ByteAlu::Add => arithmetic(a, right, 0, false),
            ByteAlu::Adc => arithmetic(a, right, c, false),
            ByteAlu::Sub | ByteAlu::Cp => arithmetic(a, right, 0, true),
            ByteAlu::Sbc => arithmetic(a, right, c, true),
            ByteAlu::And => (a & right, szp(a & right) | H),
            ByteAlu::Xor => (a ^ right, szp(a ^ right)),
            ByteAlu::Or => (a | right, szp(a | right)),
        };
        if op.is_cp() {
            self.set_flags((flags & !XY) | (right & XY));
        } else {
            self.st.regs.a = value;
            self.set_flags(flags);
        }
    }

    pub(super) fn neg(&mut self) {
        let (value, flags) = arithmetic(0, self.st.regs.a, 0, true);
        self.st.regs.a = value;
        self.set_flags(flags);
    }

    pub(super) fn inc_dec_byte(&mut self, byte: u8, dec: bool) -> u8 {
        let (value, flags) = arithmetic(byte, 1, 0, dec);
        self.set_flags((self.st.regs.f & C) | (flags & !C));
        value
    }

    pub(super) fn word_low(&mut self, op: WordAlu) {
        let old = self.index_or_hl();
        let operand = self.reg_pair(self.pair_field(), false);
        let carry = flag(!op.is_add(), self.st.regs.f & C);
        let (low, flags) = arithmetic(lo(old), lo(operand), carry, op.is_sbc());
        self.st.word = pair(flags & C, low);
        self.st.regs.wz = old.wrapping_add(1);
    }

    pub(super) fn word_high(&mut self, op: WordAlu) {
        let old = self.index_or_hl();
        let operand = self.reg_pair(self.pair_field(), false);
        let (high, flags) = arithmetic(hi(old), hi(operand), hi(self.st.word), op.is_sbc());
        let value = pair(high, lo(self.st.word));
        self.set_index_or_hl(value);
        self.set_flags(if op.is_add() {
            (self.st.regs.f & (S | Z | PV)) | (flags & (H | XY | C))
        } else {
            (flags & !Z) | flag(value == 0, Z)
        });
    }

    pub(super) fn daa(&mut self) {
        let a = self.st.regs.a;
        let f = self.st.regs.f;
        // §3.8 selects both corrections from the original accumulator.
        let low = a & 0x0f;
        let carry = f & C != 0 || a > 0x99;
        let adjust = flag(f & H != 0 || low > 9, 0x06) | flag(carry, 0x60);
        let (value, half_carry) = if f & N == 0 {
            (a.wrapping_add(adjust), low > 9)
        } else {
            (a.wrapping_sub(adjust), f & H != 0 && low < 6)
        };
        self.st.regs.a = value;
        self.set_flags(szp(value) | (f & N) | flag(half_carry, H) | flag(carry, C));
    }

    pub(super) fn carry_flags(&mut self, complement: bool) {
        let r = &self.st.regs;
        let c = r.f & C;
        let xy = match self.cfg.silicon {
            Silicon::Nmos | Silicon::Cmos => ((r.q ^ r.f) | r.a) & XY,
            Silicon::NecNmos => r.a & XY,
        };
        self.set_flags((r.f & (S | Z | PV)) | xy | if complement { (c << 4) | (c ^ C) } else { C });
    }

    fn rotate_value(&self, op: Rotate, value: u8) -> (u8, u8) {
        let c = self.st.regs.f & C;
        match op {
            Rotate::Rlc => (value.rotate_left(1), value >> 7),
            Rotate::Rrc => (value.rotate_right(1), value & C),
            Rotate::Rl => ((value << 1) | c, value >> 7),
            Rotate::Rr => ((value >> 1) | (c << 7), value & C),
            Rotate::Sla => (value << 1, value >> 7),
            Rotate::Sra => ((value >> 1) | (value & S), value & C),
            Rotate::Sll => ((value << 1) | 1, value >> 7),
            Rotate::Srl => (value >> 1, value & C),
        }
    }

    pub(super) fn rotate_a(&mut self, op: Rotate) {
        let (value, carry) = self.rotate_value(op, self.st.regs.a);
        self.st.regs.a = value;
        self.set_flags((self.st.regs.f & (S | Z | PV)) | (value & XY) | carry);
    }

    pub(super) fn cb(&mut self, op: Cb, value: u8, memory: bool) -> u8 {
        let bit = 1 << self.y();
        match op {
            Cb::Rotate(rot) => {
                let (value, carry) = self.rotate_value(rot, value);
                self.set_flags(szp(value) | carry);
                value
            }
            Cb::Bit => {
                let xy = if memory { hi(self.st.regs.wz) } else { value } & XY;
                let checked = value & bit;
                self.set_flags(
                    (self.st.regs.f & C) | H | xy | (checked & S) | flag(checked == 0, Z | PV),
                );
                value
            }
            Cb::Res => value & !bit,
            Cb::Set => value | bit,
        }
    }

    pub(super) fn rotate_digits(&mut self, left: bool) {
        let a = self.st.regs.a;
        let memory = self.st.byte;
        let (a_low, replaced) = if left {
            (memory >> 4, (memory << 4) | (a & 15))
        } else {
            (memory & 15, ((a & 15) << 4) | (memory >> 4))
        };
        let value = (a & 0xf0) | a_low;
        self.st.regs.a = value;
        self.st.byte = replaced;
        self.st.regs.wz = self.st.regs.hl.wrapping_add(1);
        self.set_flags(szp(value) | (self.st.regs.f & C));
    }
}

impl ByteAlu {
    pub(crate) const fn is_cp(self) -> bool {
        match self {
            ByteAlu::Cp => true,
            ByteAlu::Add
            | ByteAlu::Adc
            | ByteAlu::Sub
            | ByteAlu::Sbc
            | ByteAlu::And
            | ByteAlu::Xor
            | ByteAlu::Or => false,
        }
    }
}

impl WordAlu {
    pub(crate) const fn is_add(self) -> bool {
        match self {
            WordAlu::Add => true,
            WordAlu::Adc | WordAlu::Sbc => false,
        }
    }

    pub(crate) const fn is_sbc(self) -> bool {
        match self {
            WordAlu::Sbc => true,
            WordAlu::Add | WordAlu::Adc => false,
        }
    }
}

impl Cb {
    pub(crate) const fn is_bit(self) -> bool {
        match self {
            Cb::Bit => true,
            Cb::Rotate(_) | Cb::Res | Cb::Set => false,
        }
    }
}
