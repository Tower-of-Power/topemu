// SPDX-License-Identifier: MPL-2.0
use super::{
    AX, BP, BX, Bus, CF, CS, CX, Cpu, DF, DS, DX, ES, FIXED, IF, OF, Operand, Prefix, SP, SS,
    WRITABLE, ZF, input, linear, output, read, signed_byte, write,
};
use alloc::{format, string::String};

impl Cpu {
    fn binary(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        let wide = op & 1 != 0;
        let kind = usize::from((op >> 3) & 7);
        let (target, lhs, rhs, cost) = if op & 4 == 0 {
            let (rm, reg) = self.modrm(bus, p);
            let reg_val = self.reg(reg, wide);
            let data = self.load(bus, rm, wide);
            if op & 2 == 0 {
                (
                    rm,
                    data,
                    reg_val,
                    2 + rm.cost() * if kind == 7 { 1 } else { 2 },
                )
            } else {
                let cycles = match rm {
                    Operand::Mem { addr, .. } if kind == 7 && wide => 6 + 2 * (addr & 1),
                    _ => 2 + rm.cost(),
                };
                (Operand::Reg(reg), reg_val, data, cycles)
            }
        } else {
            (
                Operand::Reg(AX),
                self.reg(AX, wide),
                self.immediate(bus, wide),
                2,
            )
        };
        let result = self.alu(kind, lhs, rhs, wide);
        if kind != 7 {
            self.store(bus, target, wide, result);
        }
        cost
    }

    fn arithmetic_group(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        let wide = op & 1 != 0;
        let (rm, kind) = self.modrm(bus, p);
        let rhs = if op == 0x83 {
            signed_byte(self.fetch(bus))
        } else {
            self.immediate(bus, wide)
        };
        let data = self.load(bus, rm, wide);
        let result = self.alu(kind, data, rhs, wide);
        if kind != 7 {
            self.store(bus, rm, wide, result);
        }
        3 + rm.cost() * if kind == 7 { 1 } else { 2 }
    }

    fn test_exchange_move(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        let wide = op & 1 != 0;
        let (rm, reg) = self.modrm(bus, p);
        let reg_val = self.reg(reg, wide);
        match op {
            0x84 | 0x85 => {
                let data = self.load(bus, rm, wide);
                self.alu(4, data, reg_val, wide);
            }
            0x86 | 0x87 => {
                let data = self.load(bus, rm, wide);
                self.store(bus, rm, wide, reg_val);
                self.set_reg(reg, wide, data);
            }
            0x88 | 0x89 => self.store(bus, rm, wide, reg_val),
            _ => {
                let data = self.load(bus, rm, wide);
                self.set_reg(reg, wide, data);
            }
        }
        2 + rm.cost()
    }

    fn group_three(&mut self, bus: &mut impl Bus, p: Prefix, wide: bool) -> u32 {
        let (rm, kind) = self.modrm(bus, p);
        let data = self.load(bus, rm, wide);
        rm.cost()
            + match kind {
                0 | 1 => {
                    let value = self.immediate(bus, wide);
                    self.alu(4, data, value, wide);
                    3
                }
                2 => {
                    self.store(bus, rm, wide, !data);
                    2
                }
                3 => {
                    let result = self.alu(5, 0, data, wide);
                    self.store(bus, rm, wide, result);
                    2
                }
                4 | 5 => {
                    self.multiply(data, wide, kind == 5);
                    12
                }
                _ => {
                    if !self.divide(data, wide, kind == 7) {
                        self.ip = p.start;
                        self.trap(bus, 0);
                    }
                    25
                }
            }
    }

    fn group_five(&mut self, bus: &mut impl Bus, p: Prefix, wide: bool) -> Result<u32, String> {
        let (rm, kind) = self.modrm(bus, p);
        let data = self.load(bus, rm, wide);
        Ok(rm.cost()
            + match kind {
                0 | 1 => {
                    let value = self.inc_dec(data, kind == 1, wide);
                    self.store(bus, rm, wide, value);
                    2
                }
                2..=5 if wide => {
                    let far = kind & 1 != 0;
                    let cs = if far {
                        read(bus, rm.address()? + 2, true)
                    } else {
                        self.seg[CS]
                    };
                    if kind < 4 {
                        if far {
                            self.push(bus, self.seg[CS]);
                        }
                        self.push(bus, self.ip);
                    }
                    self.ip = data;
                    self.seg[CS] = cs;
                    7
                }
                6 if wide => {
                    self.push(bus, data);
                    3
                }
                _ => return Err(format!("invalid group selector {kind}")),
            })
    }

    fn shifts(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> u32 {
        let wide = op & 1 != 0;
        let (rm, kind) = self.modrm(bus, p);
        let count = match op {
            0xc0 | 0xc1 => self.fetch(bus),
            0xd0 | 0xd1 => 1,
            _ => self.regs[CX].to_le_bytes()[0],
        };
        let value = self.load(bus, rm, wide);
        if count != 0 {
            let result = self.shift(kind, value, wide, count);
            self.store(bus, rm, wide, result);
        }
        2 + rm.cost() + u32::from(count)
    }

    fn enter(&mut self, bus: &mut impl Bus) -> u32 {
        let locals = self.word(bus);
        let nesting = self.fetch(bus) & 31;
        self.push(bus, self.regs[BP]);
        let frame = self.regs[SP];
        if nesting != 0 {
            for _ in 1..nesting {
                self.regs[BP] = self.regs[BP].wrapping_sub(2);
                let value = read(bus, linear(self.seg[SS], self.regs[BP]), true);
                self.push(bus, value);
            }
            self.push(bus, frame);
        }
        self.regs[BP] = frame;
        self.regs[SP] = self.regs[SP].wrapping_sub(locals);
        8 + u32::from(nesting) * 4
    }

    fn branch(&mut self, bus: &mut impl Bus, op: u8) -> u32 {
        let distance = signed_byte(self.fetch(bus));
        let take = match op {
            0xe0..=0xe2 => {
                self.regs[CX] = self.regs[CX].wrapping_sub(1);
                self.regs[CX] != 0 && (op == 0xe2 || (self.flags & ZF != 0) == (op == 0xe1))
            }
            0xe3 => self.regs[CX] == 0,
            0xeb => true,
            _ => self.condition(op),
        };
        if take {
            self.ip = self.ip.wrapping_add(distance);
            6
        } else {
            2
        }
    }

    fn port(&mut self, bus: &mut impl Bus, op: u8) -> u32 {
        let port = if op & 8 == 0 {
            u16::from(self.fetch(bus))
        } else {
            self.regs[DX]
        };
        let wide = op & 1 != 0;
        if op & 2 == 0 {
            self.set_reg(AX, wide, input(bus, port, wide));
        } else {
            output(bus, port, wide, self.reg(AX, wide));
        }
        6
    }

    fn load_flags(&mut self, image: u16) {
        self.flags = (image & WRITABLE) | FIXED;
        self.block_irq = true;
    }

    #[allow(clippy::too_many_lines)] // One opcode map, with operand groups split out above.
    pub(super) fn execute(&mut self, bus: &mut impl Bus, p: Prefix, op: u8) -> Result<u32, String> {
        let wide = op & 1 != 0;
        let index = usize::from(op & 7);
        let segment = usize::from((op >> 3) & 3);
        Ok(match op {
            0x00..=0x3d if op & 7 < 6 => self.binary(bus, p, op),
            0x06 | 0x0e | 0x16 | 0x1e => {
                self.push(bus, self.seg[segment]);
                3
            }
            0x07 | 0x17 | 0x1f => {
                self.seg[segment] = self.pop(bus);
                self.block_irq = true;
                5
            }
            0x0f => self.extended(bus, p)?,
            0x27 | 0x2f | 0x37 | 0x3f => {
                self.adjust(op);
                4
            }
            0x40..=0x4f => {
                self.regs[index] = self.inc_dec(self.regs[index], op & 8 != 0, true);
                2
            }
            0x50..=0x57 => {
                self.push(bus, self.regs[index]);
                3
            }
            0x58..=0x5f => {
                self.regs[index] = self.pop(bus);
                5
            }
            0x60 => {
                let cycles = 20 + 16 * u32::from(self.regs[SP] & 1);
                for value in self.regs {
                    self.push(bus, value);
                }
                cycles
            }
            0x61 => {
                let mut image = [0; 8];
                for value in image.iter_mut().rev() {
                    *value = self.pop(bus);
                }
                self.regs = image;
                22
            }
            0x62 => {
                let (rm, reg) = self.modrm(bus, p);
                let addr = rm.address()?;
                let signed = |v: u16| i16::from_le_bytes(v.to_le_bytes());
                let lo = signed(read(bus, addr, true));
                let hi = signed(read(bus, addr + 2, true));
                if !(lo..=hi).contains(&signed(self.regs[reg])) {
                    self.ip = p.start;
                    self.trap(bus, 5);
                }
                13
            }
            0x68 | 0x6a => {
                let v = if op == 0x68 {
                    self.word(bus)
                } else {
                    signed_byte(self.fetch(bus))
                };
                self.push(bus, v);
                5
            }
            0x69 | 0x6b => {
                let (rm, reg) = self.modrm(bus, p);
                let rhs = if op == 0x69 {
                    self.word(bus)
                } else {
                    signed_byte(self.fetch(bus))
                };
                let lhs = self.load(bus, rm, true);
                let [a, b, ..] = self.product(lhs, rhs, true, true).to_le_bytes();
                self.regs[reg] = u16::from_le_bytes([a, b]);
                12 + rm.cost()
            }
            0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf => self.string(bus, p, op),
            0x70..=0x7f | 0xe0..=0xe3 | 0xeb => self.branch(bus, op),
            0x80..=0x83 => self.arithmetic_group(bus, p, op),
            0x84..=0x8b => self.test_exchange_move(bus, p, op),
            0x8c..=0x8f => {
                let (rm, reg) = self.modrm(bus, p);
                match op {
                    0x8c if reg < 4 => self.store(bus, rm, true, self.seg[reg]),
                    0x8d => {
                        let Operand::Mem { offset, .. } = rm else {
                            return Err(String::from("LEA requires memory"));
                        };
                        self.regs[reg] = offset;
                    }
                    0x8e if reg < 4 => {
                        self.seg[reg] = self.load(bus, rm, true);
                        self.block_irq = true;
                    }
                    0x8f if reg == 0 => {
                        let data = self.pop(bus);
                        self.store(bus, rm, true, data);
                    }
                    _ => return Err(String::from("invalid segment or POP operand")),
                }
                3 + rm.cost()
            }
            0x90..=0x97 => {
                self.regs.swap(AX, index);
                2
            }
            0x98 => {
                self.regs[AX] = signed_byte(self.regs[AX].to_le_bytes()[0]);
                2
            }
            0x99 => {
                self.regs[DX] = if self.regs[AX] & 0x8000 != 0 {
                    0xffff
                } else {
                    0
                };
                2
            }
            0x9a | 0xea => {
                let offset = self.word(bus);
                let cs = self.word(bus);
                if op == 0x9a {
                    self.push(bus, self.seg[CS]);
                    self.push(bus, self.ip);
                }
                self.ip = offset;
                self.seg[CS] = cs;
                10
            }
            0x9b => 2,
            0x9c => {
                self.push(bus, self.flags);
                3
            }
            0x9d => {
                let image = self.pop(bus);
                self.load_flags(image);
                5
            }
            0x9e => {
                self.flags = (self.flags & 0xff00) | ((self.regs[AX] >> 8) & WRITABLE) | FIXED;
                3
            }
            0x9f => {
                self.set_reg(4, false, self.flags);
                3
            }
            0xa0..=0xa3 => {
                let addr = linear(self.seg[p.segment.unwrap_or(DS)], self.word(bus));
                if op & 2 == 0 {
                    self.set_reg(AX, wide, read(bus, addr, wide));
                } else {
                    write(bus, addr, wide, self.reg(AX, wide));
                }
                5
            }
            0xa8 | 0xa9 => {
                let imm = self.immediate(bus, wide);
                self.alu(4, self.reg(AX, wide), imm, wide);
                3
            }
            0xb0..=0xbf => {
                let word = op & 8 != 0;
                let value = self.immediate(bus, word);
                self.set_reg(index, word, value);
                2
            }
            0xc0 | 0xc1 | 0xd0..=0xd3 => self.shifts(bus, p, op),
            0xc2 | 0xc3 | 0xca | 0xcb => {
                let bytes = if wide { 0 } else { self.word(bus) };
                self.ip = self.pop(bus);
                if op & 8 != 0 {
                    self.seg[CS] = self.pop(bus);
                }
                self.regs[SP] = self.regs[SP].wrapping_add(bytes);
                8
            }
            0xc4 | 0xc5 => {
                let (rm, reg) = self.modrm(bus, p);
                let addr = rm.address()?;
                self.regs[reg] = read(bus, addr, true);
                self.seg[if wide { DS } else { ES }] = read(bus, addr + 2, true);
                8
            }
            0xc6 | 0xc7 => {
                let (rm, _) = self.modrm(bus, p);
                let v = self.immediate(bus, wide);
                self.store(bus, rm, wide, v);
                3 + rm.cost()
            }
            0xc8 => self.enter(bus),
            0xc9 => {
                self.regs[SP] = self.regs[BP];
                self.regs[BP] = self.pop(bus);
                5
            }
            0xcc..=0xce => {
                if op == 0xce && self.flags & OF == 0 {
                    return Ok(3);
                }
                let vector = match op {
                    0xcc => 3,
                    0xcd => self.fetch(bus),
                    _ => 4,
                };
                self.trap(bus, vector);
                24
            }
            0xcf => {
                self.ip = self.pop(bus);
                self.seg[CS] = self.pop(bus);
                let image = self.pop(bus);
                self.load_flags(image);
                15
            }
            0xd4 | 0xd5 => {
                let base = u16::from(self.fetch(bus));
                if op == 0xd4 && base == 0 {
                    self.ip = p.start;
                    self.trap(bus, 0);
                } else {
                    let al = self.reg(AX, false);
                    self.regs[AX] = if op == 0xd4 {
                        ((al / base) << 8) | (al % base)
                    } else {
                        (self.reg(4, false) * base + al) & 255
                    };
                    self.szp(self.regs[AX], false);
                }
                12
            }
            0xd6 => {
                self.set_reg(AX, false, (self.flags & CF).wrapping_neg());
                2
            }
            0xd7 => {
                let addr = linear(
                    self.seg[p.segment.unwrap_or(DS)],
                    self.regs[BX].wrapping_add(self.reg(AX, false)),
                );
                self.set_reg(AX, false, read(bus, addr, false));
                5
            }
            0xd8..=0xdf => {
                self.ip = p.start;
                self.trap(bus, 0x82);
                24
            }
            0xe4..=0xe7 | 0xec..=0xef => self.port(bus, op),
            0xe8 | 0xe9 => {
                let delta = self.word(bus);
                if op == 0xe8 {
                    self.push(bus, self.ip);
                }
                self.ip = self.ip.wrapping_add(delta);
                7
            }
            0xf4 => {
                self.halted = true;
                2
            }
            0xf5 => {
                self.flags ^= CF;
                2
            }
            0xf6 | 0xf7 => self.group_three(bus, p, wide),
            0xf8..=0xfd => {
                let flag = match op & 6 {
                    0 => CF,
                    2 => IF,
                    _ => DF,
                };
                self.flag(flag, wide);
                if op == 0xfb {
                    self.block_irq = true;
                }
                2
            }
            0xfe | 0xff => self.group_five(bus, p, wide)?,
            _ => {
                self.ip = p.start;
                self.trap(bus, 0x7a);
                24
            }
        })
    }
}
