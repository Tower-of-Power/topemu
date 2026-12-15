// SPDX-License-Identifier: MPL-2.0
use super::{
    AX, Bus, CF, CX, Cpu, DF, DI, DS, DX, ES, Prefix, SI, ZF, input, linear, output, read, write,
};

impl Cpu {
    /// Complete one transfer before the next interrupt boundary. Replaying
    /// prefixes restores the source override if an interrupt intervenes.
    pub(super) fn string(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        if p.repeat.is_some() && self.regs[CX] == 0 {
            return 0;
        }
        let wide = op & 1 != 0;
        let src = linear(self.seg[p.segment.unwrap_or(DS)], self.regs[SI]);
        let dst = linear(self.seg[ES], self.regs[DI]);
        let dx = self.regs[DX];
        let count = if wide { 2_u16 } else { 1 };
        let delta = if self.flags & DF == 0 {
            count
        } else {
            count.wrapping_neg()
        };
        match op & 0xfe {
            0x6c => {
                let v = input(bus, dx, wide);
                write(bus, dst, wide, v);
            }
            0x6e => {
                let v = read(bus, src, wide);
                output(bus, dx, wide, v);
            }
            0xa4 => {
                let v = read(bus, src, wide);
                write(bus, dst, wide, v);
            }
            0xa6 => {
                let lhs = read(bus, src, wide);
                let rhs = read(bus, dst, wide);
                self.alu(7, lhs, rhs, wide);
            }
            0xaa => write(bus, dst, wide, self.reg(AX, wide)),
            0xac => self.set_reg(AX, wide, read(bus, src, wide)),
            _ => {
                self.alu(7, self.reg(AX, wide), read(bus, dst, wide), wide);
            }
        }
        if matches!(op, 0x6e..=0x6f | 0xa4..=0xa7 | 0xac..=0xad) {
            self.regs[SI] = self.regs[SI].wrapping_add(delta);
        }
        if !matches!(op, 0x6e..=0x6f | 0xac..=0xad) {
            self.regs[DI] = self.regs[DI].wrapping_add(delta);
        }
        if let Some(prefix) = p.repeat {
            self.regs[CX] -= 1;
            let again = match prefix {
                0x64 | 0x65 => self.flags & CF == u16::from(prefix & 1),
                _ if matches!(op, 0xa6 | 0xa7 | 0xae | 0xaf) => {
                    (self.flags & ZF != 0) == (prefix == 0xf3)
                }
                _ => true,
            };
            if again && self.regs[CX] != 0 {
                self.ip = p.start;
                self.repeating = true;
            }
        }
        let src_wait = 2 * (src & 1) * u32::from(wide);
        let dst_wait = 2 * (dst & 1) * u32::from(wide);
        match op & 0xfe {
            0xa4 => 4 + src_wait + dst_wait,
            0xa6 => 5 + src_wait + dst_wait,
            0xac | 0x6e => 3 + src_wait,
            _ => 3 + dst_wait,
        }
    }

    pub(super) fn decimal_string(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        let count = self.reg(CX, false).div_ceil(2);
        let mut carry = 0;
        let mut zero = true;
        let decimal = |b: u8| i16::from(b >> 4) * 10 + i16::from(b & 15);
        for i in 0..count {
            let from = linear(
                self.seg[p.segment.unwrap_or(DS)],
                self.regs[SI].wrapping_add(i),
            );
            let to = linear(self.seg[ES], self.regs[DI].wrapping_add(i));
            let rhs = decimal(bus.read(from)) + carry;
            let lhs = decimal(bus.read(to));
            let value = if op == 0x20 { lhs + rhs } else { lhs - rhs };
            carry = i16::from(!(0..100).contains(&value));
            let digits = value.rem_euclid(100).to_le_bytes()[0];
            zero &= digits == 0;
            if op != 0x26 {
                bus.write(to, ((digits / 10) << 4) | (digits % 10));
            }
        }
        self.flag(CF, carry != 0);
        self.flag(ZF, zero);
        7 + 7 * u32::from(count)
    }
}
