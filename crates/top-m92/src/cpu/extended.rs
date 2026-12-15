// SPDX-License-Identifier: MPL-2.0
use super::{AX, Bus, CF, CX, Cpu, DI, DS, ES, OF, Prefix, SI, ZF, linear, read, write};
use alloc::string::String;

impl Cpu {
    pub(super) fn extended(&mut self, bus: &mut impl Bus, p: Prefix) -> Result<u32, String> {
        let op = self.fetch(bus);
        Ok(match op {
            0x10..=0x1f => {
                let (rm, _) = self.modrm(bus, p);
                let wide = op & 1 != 0;
                let bit = if op & 8 == 0 {
                    self.reg(CX, false)
                } else {
                    u16::from(self.fetch(bus))
                };
                let select = 1 << (bit & if wide { 15 } else { 7 });
                let value = self.load(bus, rm, wide);
                match (op >> 1) & 3 {
                    0 => {
                        self.flags &= !(CF | OF);
                        self.flag(ZF, value & select == 0);
                    }
                    1 => self.store(bus, rm, wide, value & !select),
                    2 => self.store(bus, rm, wide, value | select),
                    _ => self.store(bus, rm, wide, value ^ select),
                }
                4 + rm.cost()
            }
            0x20 | 0x22 | 0x26 => self.decimal_string(bus, p, op),
            0x28 | 0x2a => {
                let (rm, _) = self.modrm(bus, p);
                let source = self.load(bus, rm, false);
                let al = self.reg(AX, false);
                let (acc, next) = if op == 0x28 {
                    (source >> 4, (source << 4) | (al & 15))
                } else {
                    (source & 15, (source >> 4) | (al << 4))
                };
                self.store(bus, rm, false, next);
                self.set_reg(AX, false, (al & 0xf0) | acc);
                8 + rm.cost()
            }
            0x31 | 0x33 | 0x39 | 0x3b => self.bit_field(bus, p, op),
            0xe0 | 0xf0 => return Err(String::from("extended address mode is unavailable")),
            _ => {
                self.ip = p.start;
                self.trap(bus, 0x7a);
                24
            }
        })
    }

    fn bit_field(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        let (rm, reg) = self.modrm(bus, p);
        let width = if op & 8 == 0 {
            self.reg(reg, false)
        } else {
            u16::from(self.fetch(bus))
        };
        let count = (width & 15) + 1;
        let offset = self.load(bus, rm, false) & 15;
        let end = offset + count;
        let insert = op & 2 == 0;
        let (segment, index) = if insert {
            (ES, DI)
        } else {
            (p.segment.unwrap_or(DS), SI)
        };
        let base = linear(self.seg[segment], self.regs[index]);
        let next = linear(self.seg[segment], self.regs[index].wrapping_add(2));
        let mut data = u32::from(read(bus, base, true));
        if end > 16 {
            data |= u32::from(read(bus, next, true)) << 16;
        }
        let bits = (1_u32 << count) - 1;
        if insert {
            data = (data & !(bits << offset)) | ((u32::from(self.regs[AX]) & bits) << offset);
            let [lo0, lo1, hi0, hi1] = data.to_le_bytes();
            write(bus, base, true, u16::from_le_bytes([lo0, lo1]));
            if end > 16 {
                write(bus, next, true, u16::from_le_bytes([hi0, hi1]));
            }
        } else {
            let [a, b, ..] = ((data >> offset) & bits).to_le_bytes();
            self.regs[AX] = u16::from_le_bytes([a, b]);
        }
        if end >= 16 {
            self.regs[index] = self.regs[index].wrapping_add(2);
        }
        self.store(bus, rm, false, end & 15);
        12 + rm.cost()
    }
}
