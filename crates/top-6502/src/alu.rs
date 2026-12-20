// SPDX-License-Identifier: MPL-2.0
use crate::{Registers, decode::Op};

pub(crate) const N: u8 = 0x80;
pub(crate) const V: u8 = 0x40;
pub(crate) const D: u8 = 0x08;
pub(crate) const I: u8 = 0x04;
pub(crate) const Z: u8 = 0x02;
pub(crate) const C: u8 = 0x01;
pub(crate) const LIVE: u8 = N | V | D | I | Z | C;

impl Registers {
    pub(crate) fn set(&mut self, flag: u8, value: bool) {
        self.p = (self.p & !flag) | (u8::from(value) * flag);
    }

    pub(crate) fn test(self, flag: u8) -> bool {
        self.p & flag != 0
    }

    fn nz(&mut self, value: u8) -> u8 {
        self.set(N, value & N != 0);
        self.set(Z, value == 0);
        value
    }

    fn compare(&mut self, left: u8, right: u8) -> u8 {
        self.set(C, left >= right);
        self.nz(left.wrapping_sub(right))
    }

    fn adc(&mut self, operand: u8, decimal: bool, cmos: bool) {
        let a = self.a;
        let carry = i16::from(self.test(C));
        let binary = i16::from(a) + i16::from(operand) + carry;
        let result = binary.to_le_bytes()[0];
        if decimal {
            let low = i16::from(a & 15) + i16::from(operand & 15) + carry;
            let high = i16::from(a >> 4) + i16::from(operand >> 4) + i16::from(low >= 10);
            let pre_n = high & 8 != 0;
            self.set(C, high >= 10);
            self.set(V, (a ^ operand) & N == 0 && (a & N != 0) != pre_n);
            let adjusted = (((high + 6 * i16::from(high >= 10)).to_le_bytes()[0]) << 4)
                | ((low + 6 * i16::from(low >= 10)).to_le_bytes()[0] & 15);
            if cmos {
                self.a = self.nz(adjusted);
            } else {
                self.set(Z, result == 0);
                self.set(N, pre_n);
                self.a = adjusted;
            }
        } else {
            self.nz(result);
            self.set(C, binary > 255);
            self.set(V, (!(a ^ operand) & (a ^ result) & N) != 0);
            self.a = result;
        }
    }

    fn sbc(&mut self, operand: u8, decimal: bool, cmos: bool) {
        let a = self.a;
        let borrow = i16::from(!self.test(C));
        let binary = i16::from(a) - i16::from(operand) - borrow;
        let result = binary.to_le_bytes()[0];
        self.set(C, binary >= 0);
        self.set(V, ((a ^ operand) & (a ^ result) & N) != 0);
        if decimal {
            let low = i16::from(a & 15) - i16::from(operand & 15) - borrow;
            if cmos {
                let adjusted = binary - 6 * i16::from(low < 0) - 0x60 * i16::from(binary < 0);
                self.a = self.nz(adjusted.to_le_bytes()[0]);
            } else {
                self.nz(result);
                let high = i16::from(a >> 4) - i16::from(operand >> 4) - i16::from(low < 0);
                self.a = (((high - 6 * i16::from(high < 0)).to_le_bytes()[0]) << 4)
                    | ((low - 6 * i16::from(low < 0)).to_le_bytes()[0] & 15);
            }
        } else {
            self.a = self.nz(result);
        }
    }

    fn arr(&mut self, operand: u8, decimal: bool) {
        let masked = self.a & operand;
        let result = self.nz((masked >> 1) | (u8::from(self.test(C)) << 7));
        self.set(V, (result ^ (result << 1)) & 0x40 != 0);
        if decimal {
            let low = masked & 15;
            let high = masked >> 4;
            let adjust_low = low + (low & 1) > 5;
            let adjust_high = high + (high & 1) > 5;
            self.set(C, adjust_high);
            self.a = (result & 0xf0).wrapping_add(0x60 * u8::from(adjust_high))
                | ((result.wrapping_add(6 * u8::from(adjust_low))) & 15);
        } else {
            self.set(C, result & 0x40 != 0);
            self.a = result;
        }
    }

    pub(crate) fn read(
        &mut self,
        op: Op,
        operand: u8,
        decimal_enabled: bool,
        cmos: bool,
        magic: u8,
    ) {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        let decimal = decimal_enabled && self.test(D);
        match op {
            Lda | Pla => self.a = self.nz(operand),
            Ldx | Plx => self.x = self.nz(operand),
            Ldy | Ply => self.y = self.nz(operand),
            And => self.a = self.nz(self.a & operand),
            Ora => self.a = self.nz(self.a | operand),
            Eor => self.a = self.nz(self.a ^ operand),
            Bit => {
                self.set(Z, self.a & operand == 0);
                self.p = (self.p & !(N | V)) | (operand & (N | V));
            }
            BitImm => self.set(Z, self.a & operand == 0),
            Cmp => {
                self.compare(self.a, operand);
            }
            Cpx => {
                self.compare(self.x, operand);
            }
            Cpy => {
                self.compare(self.y, operand);
            }
            Adc => self.adc(operand, decimal, cmos),
            Sbc => self.sbc(operand, decimal, cmos),
            Lax => {
                self.a = self.nz(operand);
                self.x = self.a;
            }
            Las => {
                self.a = self.nz(operand & self.s);
                self.x = self.a;
                self.s = self.a;
            }
            Anc => {
                self.a = self.nz(self.a & operand);
                self.set(C, self.test(N));
            }
            Alr => {
                let value = self.a & operand;
                self.set(C, value & C != 0);
                self.a = self.nz(value >> 1);
            }
            Arr => self.arr(operand, decimal),
            Axs => self.x = self.compare(self.a & self.x, operand),
            Ane => self.a = self.nz((self.a | magic) & self.x & operand),
            Lxa => {
                self.a = self.nz((self.a | magic) & operand);
                self.x = self.a;
            }
            Nop | Nop1 | Nop5c => {}
            _ => unreachable!("read operation"),
        }
    }

    pub(crate) fn implied(&mut self, op: Op) {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        match op {
            Tax => self.x = self.nz(self.a),
            Tay => self.y = self.nz(self.a),
            Txa => self.a = self.nz(self.x),
            Tya => self.a = self.nz(self.y),
            Tsx => self.x = self.nz(self.s),
            Txs => self.s = self.x,
            Inx => self.x = self.nz(self.x.wrapping_add(1)),
            Iny => self.y = self.nz(self.y.wrapping_add(1)),
            Dex => self.x = self.nz(self.x.wrapping_sub(1)),
            Dey => self.y = self.nz(self.y.wrapping_sub(1)),
            Clc => self.set(C, false),
            Sec => self.set(C, true),
            Cli => self.set(I, false),
            Sei => self.set(I, true),
            Cld => self.set(D, false),
            Sed => self.set(D, true),
            Clv => self.set(V, false),
            Nop => {}
            _ => unreachable!("implied operation"),
        }
    }

    pub(crate) fn branch(self, op: Op) -> bool {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        match op {
            Bpl => !self.test(N),
            Bmi => self.test(N),
            Bvc => !self.test(V),
            Bvs => self.test(V),
            Bcc => !self.test(C),
            Bcs => self.test(C),
            Bne => !self.test(Z),
            Beq => self.test(Z),
            Bra => true,
            _ => unreachable!("branch operation"),
        }
    }

    pub(crate) fn bit_branch(op: Op, value: u8) -> bool {
        let Some(mask) = op.bit_mask() else {
            unreachable!("bit branch operation");
        };
        if op.is_bit_branch_set() {
            value & mask != 0
        } else {
            value & mask == 0
        }
    }

    pub(crate) fn modified(self, op: Op, value: u8) -> u8 {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        let carry = u8::from(self.test(C));
        match op {
            Asl | Slo => value << 1,
            Rol | Rla => (value << 1) | carry,
            Lsr | Sre => value >> 1,
            Ror | Rra => (value >> 1) | (carry << 7),
            Inc | Isc => value.wrapping_add(1),
            Dec | Dcp => value.wrapping_sub(1),
            Tsb => value | self.a,
            Trb => value & !self.a,
            op if op.is_rmb() => value & !op.bit_mask().unwrap_or(0),
            op if op.is_smb() => value | op.bit_mask().unwrap_or(0),
            _ => unreachable!("modify operation"),
        }
    }

    pub(crate) fn modify(&mut self, op: Op, old: u8, new: u8, decimal_enabled: bool, cmos: bool) {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        match op {
            Asl | Slo | Rol | Rla => self.set(C, old & N != 0),
            Lsr | Sre | Ror | Rra => self.set(C, old & C != 0),
            _ => {}
        }
        let decimal = decimal_enabled && self.test(D);
        match op {
            Slo => self.a = self.nz(self.a | new),
            Rla => self.a = self.nz(self.a & new),
            Sre => self.a = self.nz(self.a ^ new),
            Rra => self.adc(new, decimal, cmos),
            Dcp => {
                self.compare(self.a, new);
            }
            Isc => self.sbc(new, decimal, cmos),
            Tsb | Trb => self.set(Z, self.a & old == 0),
            op if op.is_rmb() || op.is_smb() => {}
            _ => {
                self.nz(new);
            }
        }
    }
}
