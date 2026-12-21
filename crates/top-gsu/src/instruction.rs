// SPDX-License-Identifier: MPL-2.0

use super::{ALT1, ALT2, B, Bus, CY, GO, GsuScalars, IRQ, MULTIPLY, OV, S, STORE_HIGH, Z};
use core::fmt;

const BRANCH: [&str; 11] = [
    "BRA", "BGE", "BLT", "BNE", "BEQ", "BPL", "BMI", "BCC", "BCS", "BVC", "BVS",
];

pub(super) const fn operands(opcode: u8) -> u8 {
    match opcode {
        0x05..=0x0f | 0xa0..=0xaf => 1,
        0xf0..=0xff => 2,
        _ => 0,
    }
}

impl GsuScalars {
    // All primary opcodes dispatch here. Timing and shared ALU operations live in their own helpers.
    #[allow(clippy::too_many_lines)]
    pub(super) fn execute(&mut self, bus: &mut impl Bus) {
        let n = self.opcode & 15;
        let rn = self.r[usize::from(n)];
        let src = self.r[usize::from(self.sreg)];
        let alt1 = self.flag(ALT1);
        let alt2 = self.flag(ALT2);
        let alt3 = alt1 && alt2;
        let rhs = if alt2 { u16::from(n) } else { rn };
        let mut jumped = false;
        match self.opcode {
            0x00 => {
                self.sfr &= !GO;
                if self.cfgr & 0x80 == 0 {
                    self.sfr |= IRQ;
                }
                self.pipeline = 1;
                self.pipeline_pc = None;
            }
            0x01 => {}
            0x02 => {
                let base = self.r[15] & !15;
                if self.cbr != base {
                    self.cbr = base;
                    self.valid_lines = 0;
                }
            }
            0x03 | 0x04 | 0x96 | 0x97 => jumped = self.shift(src, alt1),
            0x05..=0x0f => {
                let s = self.flag(S);
                let ov = self.flag(OV);
                let take = match self.opcode {
                    0x05 => true,
                    0x06 => s == ov,
                    0x07 => s != ov,
                    0x08 => !self.flag(Z),
                    0x09 => self.flag(Z),
                    0x0a => !s,
                    0x0b => s,
                    0x0c => !self.flag(CY),
                    0x0d => self.flag(CY),
                    0x0e => !ov,
                    0x0f => ov,
                    _ => unreachable!("branch opcode"),
                };
                if take {
                    let rel = i16::from(i8::from_le_bytes([self.args[0]]));
                    self.r[15] = self.r[15].wrapping_add_signed(rel);
                }
                self.finish(take, true);
                return;
            }
            0x10..=0x1f if self.flag(B) => {
                self.write_reg(n, src);
                jumped = n == 15;
            }
            0x10..=0x1f => {
                self.dreg = n;
                self.finish(false, true);
                return;
            }
            0x20..=0x2f => {
                self.sreg = n;
                self.dreg = n;
                self.sfr |= B;
                self.finish(false, true);
                return;
            }
            0x3c => {
                self.r[12] = self.r[12].wrapping_sub(1);
                self.zs(self.r[12]);
                jumped = self.r[12] != 0;
                if jumped {
                    self.r[15] = self.r[13];
                }
            }
            0x3d..=0x3f => {
                self.sfr = (self.sfr & !B) | (u16::from(n & 3) << 8);
                self.finish(false, true);
                return;
            }
            0x4c => {
                self.start_pixel(alt1);
                return;
            }
            0x4d => jumped = self.result(src.swap_bytes()),
            0x4e if alt1 => self.por = src.to_le_bytes()[0] & 31,
            0x4e => self.load_color(src.to_le_bytes()[0]),
            0x4f => jumped = self.result(!src),
            0x50..=0x6f => {
                jumped = self.add_sub(src, if alt3 && self.opcode >= 0x60 { rn } else { rhs });
            }
            0x70 => {
                let val = (self.r[7] & 0xff00) | (self.r[8] >> 8);
                self.set(S, val & 0x8080 != 0);
                self.set(OV, val & 0xc0c0 != 0);
                self.set(CY, val & 0xe0e0 != 0);
                self.set(Z, val & 0xf0f0 != 0);
                jumped = self.destination(val);
            }
            0x71..=0x7f => jumped = self.result(src & if alt1 { !rhs } else { rhs }),
            0x80..=0x8f | 0x9f => {
                self.phase = MULTIPLY;
                self.clocks = self.multiply_clocks();
                return;
            }
            0x91..=0x94 => self.r[11] = self.r[15].wrapping_add(u16::from(n)),
            0x95 => jumped = self.result(sign_extend(src.to_le_bytes()[0])),
            0x98..=0x9d => {
                self.r[15] = if alt1 { src } else { rn };
                if alt1 {
                    self.pbr = rn.to_le_bytes()[0] & 127;
                    self.cbr = src & !15;
                    self.valid_lines = 0;
                }
                jumped = true;
            }
            0x9e | 0xc0 => {
                let [lo, hi] = src.to_le_bytes();
                let val = if self.opcode == 0x9e { lo } else { hi };
                self.set(Z, val == 0);
                self.set(S, val & 128 != 0);
                jumped = self.destination(u16::from(val));
            }
            0xb0..=0xbf if self.flag(B) => {
                self.set(OV, rn & 128 != 0);
                jumped = self.result(rn);
            }
            0xb0..=0xbf => {
                self.sreg = n;
                self.finish(false, true);
                return;
            }
            0xc1..=0xcf => jumped = self.result(if alt1 { src ^ rhs } else { src | rhs }),
            0xd0..=0xde | 0xe0..=0xee => {
                let val = if self.opcode < 0xe0 {
                    rn.wrapping_add(1)
                } else {
                    rn.wrapping_sub(1)
                };
                self.zs(val);
                self.write_reg(n, val);
            }
            0xdf if alt2 && !alt1 => self.rambr = src.to_le_bytes()[0] & 1,
            0xdf | 0xef => {
                if self.rom_left != 0 {
                    return;
                }
                if self.opcode == 0xef {
                    let [lo, hi] = src.to_le_bytes();
                    let val = match (alt1, alt2) {
                        (false, false) => u16::from(self.rom_value),
                        (true, false) => u16::from_le_bytes([lo, self.rom_value]),
                        (false, true) => u16::from_le_bytes([self.rom_value, hi]),
                        (true, true) => sign_extend(self.rom_value),
                    };
                    jumped = self.destination(val);
                } else if alt3 {
                    self.rombr = src.to_le_bytes()[0] & 127;
                } else {
                    self.load_color(self.rom_value);
                }
            }
            0x30..=0x3b | 0x40..=0x4b | 0x90 | 0xa0..=0xaf | 0xf0..=0xff => {
                self.memory_instruction(bus, n, rn, src);
                return;
            }
        }
        self.finish(jumped, false);
    }

    fn shift(&mut self, src: u16, alt1: bool) -> bool {
        let carry = u16::from(self.flag(CY));
        let (val, cy) = match self.opcode {
            0x03 => (src >> 1, src & 1),
            0x04 => ((src << 1) | carry, src >> 15),
            0x96 if alt1 && src == 0xffff => (0, 1),
            0x96 => ((src >> 1) | (src & 0x8000), src & 1),
            0x97 => ((src >> 1) | (carry << 15), src & 1),
            _ => unreachable!("shift opcode"),
        };
        self.set(CY, cy != 0);
        self.result(val)
    }

    fn add_sub(&mut self, src: u16, rhs: u16) -> bool {
        let alt1 = self.flag(ALT1);
        let subtract = self.opcode >= 0x60;
        let compare = subtract && alt1 && self.flag(ALT2);
        let carry = self.flag(CY);
        let left = i32::from(src);
        let right = i32::from(rhs);
        let signed_left = i32::from(i16::from_le_bytes(src.to_le_bytes()));
        let signed_right = i32::from(i16::from_le_bytes(rhs.to_le_bytes()));
        let (wide, signed) = if subtract {
            let borrow = i32::from(alt1 && !compare && !carry);
            (left - right - borrow, signed_left - signed_right - borrow)
        } else {
            let carry = i32::from(alt1 && carry);
            (left + right + carry, signed_left + signed_right + carry)
        };
        let [lo, hi, ..] = wide.to_le_bytes();
        let val = u16::from_le_bytes([lo, hi]);
        self.set(CY, if subtract { wide >= 0 } else { wide > 0xffff });
        self.set(OV, i16::try_from(signed).is_err());
        self.zs(val);
        !compare && self.destination(val)
    }

    pub(super) const fn multiply_clocks(&self) -> u8 {
        let fast = self.cfgr & 0x20 != 0;
        if self.opcode == 0x9f {
            (if fast { 3 } else { 7 }) * (2 - self.clsr)
        } else if fast {
            1
        } else {
            2
        }
    }

    pub(super) fn multiply(&mut self) {
        let src = self.r[usize::from(self.sreg)];
        let val = if self.opcode == 0x9f {
            let lhs = i32::from(i16::from_le_bytes(src.to_le_bytes()));
            let rhs = i32::from(i16::from_le_bytes(self.r[6].to_le_bytes()));
            let [a, b, c, d] = (lhs * rhs).to_le_bytes();
            if self.flag(ALT1) {
                self.r[4] = u16::from_le_bytes([a, b]);
            }
            self.set(CY, b & 128 != 0);
            u16::from_le_bytes([c, d])
        } else {
            let n = self.opcode & 15;
            let rhs = if self.flag(ALT2) {
                n
            } else {
                self.r[usize::from(n)].to_le_bytes()[0]
            };
            let lhs = src.to_le_bytes()[0];
            if self.flag(ALT1) {
                u16::from(lhs) * u16::from(rhs)
            } else {
                let product =
                    i16::from(i8::from_le_bytes([lhs])) * i16::from(i8::from_le_bytes([rhs]));
                u16::from_le_bytes(product.to_le_bytes())
            }
        };
        let jumped = self.result(val);
        self.finish(jumped, false);
    }

    fn memory_instruction(&mut self, bus: &mut impl Bus, n: u8, rn: u16, src: u16) {
        let alt1 = self.flag(ALT1);
        let alt2 = self.flag(ALT2);
        let immediate = u16::from_le_bytes(self.args);
        if matches!(self.opcode, 0xa0..=0xaf | 0xf0..=0xff) && !alt1 && !alt2 {
            let val = if self.opcode < 0xf0 {
                sign_extend(self.args[0])
            } else {
                immediate
            };
            self.write_reg(n, val);
            self.finish(n == 15, false);
            return;
        }
        if self.scmr & super::RAN == 0 || self.write_left != 0 {
            return;
        }
        let (addr, store, byte, data, dest) = match self.opcode {
            0x30..=0x3b => (rn, true, alt1, src, 0),
            0x40..=0x4b => (rn, false, alt1, 0, self.dreg),
            0x90 => (self.ram_addr, true, false, src, 0),
            0xa0..=0xaf => (u16::from(self.args[0]) << 1, !alt1, false, rn, n),
            0xf0..=0xff => (immediate, !alt1, false, rn, n),
            _ => unreachable!("memory opcode"),
        };
        self.ram_addr = addr;
        if store {
            let [lo, hi] = data.to_le_bytes();
            self.queue_write(addr, lo);
            if !byte {
                self.store_high = hi;
                self.phase = STORE_HIGH;
                return;
            }
            self.finish(false, false);
        } else {
            let lo = bus.ram_byte(self.ram_offset(addr));
            let hi = if byte {
                0
            } else {
                bus.ram_byte(self.ram_offset(addr ^ 1))
            };
            self.write_reg(dest, u16::from_le_bytes([lo, hi]));
            self.finish(dest == 15, false);
        }
    }

    pub(super) fn zs(&mut self, val: u16) {
        self.set(Z, val == 0);
        self.set(S, val & 0x8000 != 0);
    }

    pub(super) fn result(&mut self, val: u16) -> bool {
        self.zs(val);
        self.destination(val)
    }

    fn destination(&mut self, val: u16) -> bool {
        self.write_reg(self.dreg, val);
        self.dreg == 15
    }
}

fn sign_extend(byte: u8) -> u16 {
    u16::from_le_bytes(i16::from(i8::from_le_bytes([byte])).to_le_bytes())
}

/// Render a GSU instruction with the selected prefix state. Returns the
/// instruction's byte length, or `None` if the byte slice is incomplete.
///
/// # Errors
/// Returns a formatting error if the destination refuses the instruction.
pub fn disassemble(
    out: &mut impl fmt::Write,
    bytes: &[u8],
    sfr: u16,
) -> Result<Option<u8>, fmt::Error> {
    let Some(&opcode) = bytes.first() else {
        return Ok(None);
    };
    let length = operands(opcode) + 1;
    if bytes.len() < usize::from(length) {
        return Ok(None);
    }
    let n = opcode & 15;
    let a = sfr & ALT1 != 0;
    let b = sfr & ALT2 != 0;
    let mnemonic = mnemonic(opcode, a, b, sfr & B != 0);
    match opcode {
        0x05..=0x0f => write!(out, "{mnemonic} {:+}", i8::from_le_bytes([bytes[1]]))?,
        0x30..=0x3b | 0x40..=0x4b => write!(out, "{mnemonic} (R{n})")?,
        0x91..=0x94 => write!(out, "{mnemonic} #{n}")?,
        0x50..=0x6f | 0x71..=0x8f | 0xc1..=0xcf if b && mnemonic != "CMP" => {
            write!(out, "{mnemonic} #{n}")?;
        }
        0xa0..=0xaf if a => write!(out, "{mnemonic} R{n},(${:04X})", u16::from(bytes[1]) << 1)?,
        0xa0..=0xaf if b => write!(out, "{mnemonic} (${:04X}),R{n}", u16::from(bytes[1]) << 1)?,
        0xa0..=0xaf => write!(out, "{mnemonic} R{n},#${:02X}", bytes[1])?,
        0xf0..=0xff => {
            let value = u16::from_le_bytes([bytes[1], bytes[2]]);
            match (a, b) {
                (true, _) => write!(out, "{mnemonic} R{n},(${value:04X})")?,
                (false, true) => write!(out, "{mnemonic} (${value:04X}),R{n}")?,
                (false, false) => write!(out, "{mnemonic} R{n},#${value:04X}")?,
            }
        }
        0x10..=0x2f
        | 0x50..=0x6f
        | 0x71..=0x8f
        | 0x98..=0x9d
        | 0xb0..=0xbf
        | 0xc1..=0xde
        | 0xe0..=0xee => {
            write!(out, "{mnemonic} R{n}")?;
        }
        _ => out.write_str(mnemonic)?,
    }
    Ok(Some(length))
}

// Keep the full encoding table together for disassembly.
#[allow(clippy::too_many_lines)]
fn mnemonic(opcode: u8, a: bool, b: bool, with: bool) -> &'static str {
    match opcode {
        0x00 => "STOP",
        0x01 => "NOP",
        0x02 => "CACHE",
        0x03 => "LSR",
        0x04 => "ROL",
        0x05..=0x0f => BRANCH[usize::from(opcode - 5)],
        0x10..=0x1f if with => "MOVE",
        0x10..=0x1f => "TO",
        0x20..=0x2f => "WITH",
        0x30..=0x3b if a => "STB",
        0x30..=0x3b => "STW",
        0x3c => "LOOP",
        0x3d => "ALT1",
        0x3e => "ALT2",
        0x3f => "ALT3",
        0x40..=0x4b if a => "LDB",
        0x40..=0x4b => "LDW",
        0x4c if a => "RPIX",
        0x4c => "PLOT",
        0x4d => "SWAP",
        0x4e if a => "CMODE",
        0x4e => "COLOR",
        0x4f => "NOT",
        0x50..=0x5f if a => "ADC",
        0x50..=0x5f => "ADD",
        0x60..=0x6f if a && b => "CMP",
        0x60..=0x6f if a => "SBC",
        0x60..=0x6f => "SUB",
        0x70 => "MERGE",
        0x71..=0x7f if a => "BIC",
        0x71..=0x7f => "AND",
        0x80..=0x8f if a => "UMULT",
        0x80..=0x8f => "MULT",
        0x90 => "SBK",
        0x91..=0x94 => "LINK",
        0x95 => "SEX",
        0x96 if a => "DIV2",
        0x96 => "ASR",
        0x97 => "ROR",
        0x98..=0x9d if a => "LJMP",
        0x98..=0x9d => "JMP",
        0x9e => "LOB",
        0x9f if a => "LMULT",
        0x9f => "FMULT",
        0xa0..=0xaf if a => "LMS",
        0xa0..=0xaf if b => "SMS",
        0xa0..=0xaf => "IBT",
        0xb0..=0xbf if with => "MOVES",
        0xb0..=0xbf => "FROM",
        0xc0 => "HIB",
        0xc1..=0xcf if a => "XOR",
        0xc1..=0xcf => "OR",
        0xd0..=0xde => "INC",
        0xdf if a && b => "ROMB",
        0xdf if b => "RAMB",
        0xdf => "GETC",
        0xe0..=0xee => "DEC",
        0xef if a && b => "GETBS",
        0xef if a => "GETBH",
        0xef if b => "GETBL",
        0xef => "GETB",
        0xf0..=0xff if a => "LM",
        0xf0..=0xff if b => "SM",
        0xf0..=0xff => "IWT",
    }
}
