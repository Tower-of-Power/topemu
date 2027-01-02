// SPDX-License-Identifier: MPL-2.0
//! Operand fetch and effective address construction (crate notes 2–3).

use crate::{Phase, State, alu::mask};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Access {
    Read,
    Write,
    Modify,
    Address,
    Field,
    Input,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Spec {
    access: Access,
    bytes: u8,
}

impl Spec {
    fn loads(self) -> bool {
        matches!(self.access, Access::Read | Access::Modify)
    }
}

/// Width of the regular byte, halfword and word opcode families.
pub(super) const fn size(op: u8) -> u8 {
    1 << ((op >> 1) & 3)
}

/// Both descriptors of each opcode as [`State::spec`] gives them. Those of
/// 0x58 to 0x5f depend on the format byte, and stand here for format 0.
static SPECS: [[Option<Spec>; 2]; 256] = {
    let mut specs = [[None; 2]; 256];
    let mut op = 0;
    while op < 256 {
        specs[op] = if op >= 0xd0 {
            [unary(op as u8); 2]
        } else if let Some((first, last)) = binary(op as u8, 0) {
            [Some(first), Some(last)]
        } else {
            [None; 2]
        };
        op += 1;
    }
    specs
};

const fn binary(op: u8, sub: u8) -> Option<(Spec, Spec)> {
    use Access::{Address, Field, Input, Modify, Read, Write};
    let width = size(op);
    let chars = if op == 0x58 { 1 } else { 2 };
    let (a, x, b, y) = match op {
        0x02 | 0x2c | 0x2d => (Read, 4, Write, 4),
        0x08 | 0x09 | 0x47 => (Read, 1, Write, 1),
        0x0a | 0x0b => (Read, 1, Write, 2),
        0x0c | 0x0d => (Read, 1, Write, 4),
        0x12 => (Address, 4, Read, 4),
        0x13 | 0x4a | 0x87 => (Read, 4, Read, 4),
        0x19 => (Read, 2, Write, 1),
        0x1b => (Read, 2, Write, 2),
        0x1c | 0x1d => (Read, 2, Write, 4),
        0x20 | 0x22 | 0x24 => (Input, width, Write, width),
        0x21 | 0x23 | 0x25 => (Read, width, Address, 4),
        0x29 => (Read, 4, Write, 1),
        0x2b => (Read, 4, Write, 2),
        0x38..=0x3d => (Read, width, Write, width),
        0x3f => (Read, 8, Write, 8),
        0x40 | 0x42 | 0x44 => (Address, width, Write, 4),
        0x41 | 0x43 | 0x45 => (Modify, width, Modify, width),
        0x49 => (Address, 1, Address, 4),
        0x4b => (Read, 1, Read, 1),
        0x50..=0x55 => (Read, width, Modify, width),
        0x58 | 0x5a => match sub {
            0 | 2 | 8..=12 => (Address, chars, Address, chars),
            24..=27 => (Address, chars, Read, chars),
            _ => return None,
        },
        0x59 => match sub {
            0..=2 => (Read, 1, Modify, 1),
            0x10 => (Read, 1, Write, 2),
            0x18 => (Read, 2, Write, 1),
            _ => return None,
        },
        0x5c => match sub {
            0 => (Read, 4, Read, 4),
            8..=10 => (Read, 4, Write, 4),
            24..=27 => (Read, 4, Modify, 4),
            _ => return None,
        },
        0x5d => match sub {
            8..=10 => (Field, 4, Write, 4),
            24 | 25 => (Read, 4, Field, 4),
            _ => return None,
        },
        0x5f if sub <= 1 => (Read, 4, Write, 4),
        0x86 | 0x96 | 0xa6 | 0xb6 => (Read, 4, Modify, 8),
        0x97 | 0xa7 | 0xb7 => (Read, 4, Modify, 4),
        0x80..=0xbd if width <= 4 => {
            if op & 9 == 9 {
                (Read, 1, Modify, width)
            } else if op & 0xf8 == 0xb8 {
                (Read, width, Read, width)
            } else {
                (Read, width, Modify, width)
            }
        }
        _ => return None,
    };
    Some((
        Spec {
            access: a,
            bytes: x,
        },
        Spec {
            access: b,
            bytes: y,
        },
    ))
}

const fn unary(op: u8) -> Option<Spec> {
    use Access::{Address, Modify, Read, Write};
    let (access, bytes) = match op & !1 {
        0xd0..=0xd4 | 0xd8..=0xdc => (Modify, size(op)),
        0xd6 | 0xe8 => (Address, 1),
        0xde | 0xe2 | 0xe4 | 0xec | 0xee => (Read, 4),
        0xe0 => (Modify, 1),
        0xe6 | 0xf6 => (Write, 4),
        0xea | 0xfa => (Read, 2),
        0xf0..=0xf4 => (Read, size(op)),
        0xf8 => (Read, 1),
        _ => return None,
    };
    Some(Spec { access, bytes })
}

pub(super) fn signed(value: u32, bytes: u8) -> u32 {
    match bytes {
        1 => i32::from(value as i8) as u32,
        2 => i32::from(value as i16) as u32,
        _ => value,
    }
}

impl State {
    fn spec(&self) -> Option<Spec> {
        let f = &self.flight;
        if !matches!(f.op, 0x58..=0x5f) {
            return SPECS[usize::from(f.op)][usize::from(f.second)];
        }
        let (first, last) = binary(f.op, f.format & 31)?;
        Some(if f.second { last } else { first })
    }

    pub(super) fn width(&self) -> u8 {
        self.spec().map_or(4, |s| s.bytes)
    }

    fn extended(&self) -> bool {
        (0x58..=0x5f).contains(&self.flight.op) || self.flight.format & 0x80 != 0
    }

    fn mode_bit(&self) -> bool {
        let f = &self.flight;
        if f.op >= 0xd0 {
            f.op & 1 != 0
        } else {
            f.format
                & if f.second && self.extended() {
                    0x20
                } else {
                    0x40
                }
                != 0
        }
    }

    fn has_length(&self) -> bool {
        let f = &self.flight;
        match f.op {
            0x58 | 0x5a => !f.second || f.format & 31 < 24,
            0x59 => f.second,
            0x5d => f.second == (f.format & 31 >= 24),
            _ => false,
        }
    }

    pub(super) fn decode(&mut self, phase: Phase, data: u64) {
        let byte = data as u8;
        let word = data as u32;
        let slot = usize::from(self.flight.second);
        let width = self.flight.bus.bytes;
        match phase {
            Phase::Opcode => self.start(byte),
            Phase::LoopReg | Phase::Format => {
                self.flight.format = byte;
                if phase == Phase::LoopReg {
                    self.fetch(Phase::Branch, 2);
                } else {
                    self.operand();
                }
            }
            Phase::Branch => self.branch(signed(word, width)),
            Phase::Mode | Phase::Indexed => self.mode(byte, phase == Phase::Indexed),
            Phase::Literal => self.immediate(data),
            Phase::Disp | Phase::Indirect | Phase::Double => {
                let disp = signed(word, width);
                let base = self.flight.args[slot].address;
                if phase == Phase::Disp {
                    self.memory(base.wrapping_add(disp));
                } else if phase == Phase::Double {
                    self.flight.args[slot].address = base.wrapping_add(disp);
                    self.fetch(Phase::Outer, width);
                } else {
                    self.request(Phase::Pointer, base.wrapping_add(disp), 4, 0);
                }
            }
            Phase::Outer => {
                self.flight.offset = signed(word, width);
                self.request(Phase::Pointer, self.flight.args[slot].address, 4, 0);
            }
            Phase::Pointer => self.memory(word),
            Phase::Load => {
                self.flight.args[slot].value = data;
                self.next_operand();
            }
            Phase::Length => {
                self.flight.args[slot].length = if byte & 128 == 0 {
                    word
                } else {
                    self.regs.r[usize::from(byte & 31)]
                };
                let arg = self.flight.args[slot];
                if self.spec().is_some_and(Spec::loads) && arg.register.is_none() {
                    self.request(Phase::Load, arg.address, self.width(), 0);
                } else {
                    self.next_operand();
                }
            }
            _ => self.stop(),
        }
    }

    fn start(&mut self, op: u8) {
        self.flight.op = op;
        match op {
            0x00 => {
                self.halted = true;
                self.finish();
            }
            0x48 | 0x70..=0x7a | 0x7c..=0x7f => self.fetch(Phase::Branch, 2),
            0x60..=0x6a | 0x6c..=0x6f => self.fetch(Phase::Branch, 1),
            0xc6 | 0xc7 => self.fetch(Phase::LoopReg, 1),
            0xc9 => self.enter(21, 0x1501_0004, self.regs.pc),
            0xca => self.pop(Phase::ReturnPc),
            0xcc => {
                self.regs.r[crate::SP] = self.regs.r[crate::FP];
                self.pop(Phase::RestoreFp);
            }
            0xcd => self.finish(),
            0xe6 | 0xe7 => self.pop(Phase::Pop),
            0xd0..=0xff => self.operand(),
            _ if SPECS[usize::from(op)][0].is_some() || op == 0x5d => {
                self.fetch(Phase::Format, 1);
            }
            _ => self.stop(),
        }
    }

    pub(super) fn operand(&mut self) {
        let Some(spec) = self.spec() else {
            return self.stop();
        };
        let f = &self.flight;
        if f.op < 0xd0 && !self.extended() && (f.format & 0x20 != 0) == f.second {
            self.register(f.format & 31, spec);
        } else {
            self.fetch(Phase::Mode, 1);
        }
    }

    fn mode(&mut self, descriptor: u8, indexed: bool) {
        let Some(spec) = self.spec() else {
            return self.stop();
        };
        let reg = descriptor & 31;
        let id = usize::from(reg);
        let base = self.regs.r[id];
        let group = descriptor >> 5;
        let slot = usize::from(self.flight.second);
        self.flight.args[slot].address = base;
        if !indexed && self.mode_bit() {
            let stride = u32::from(spec.bytes);
            match group {
                0..=2 => self.fetch(Phase::Double, 1 << group),
                3 => self.register(reg, spec),
                4 => {
                    self.regs.r[id] = base.wrapping_add(stride);
                    self.memory(base);
                }
                5 => {
                    self.regs.r[id] = base.wrapping_sub(stride);
                    self.memory(self.regs.r[id]);
                }
                6 => {
                    self.flight.offset = if spec.access == Access::Field {
                        base
                    } else {
                        base.wrapping_mul(stride)
                    };
                    self.fetch(Phase::Indexed, 1);
                }
                _ => self.stop(),
            }
            return;
        }
        if group == 7 {
            self.flight.args[slot].address = if matches!(reg, 19 | 27) {
                0
            } else {
                self.regs.pc
            };
        }
        match descriptor {
            0x00..=0x5f | 0xf0..=0xf2 => {
                let width = if group == 7 { reg - 16 } else { group };
                if spec.access == Access::Field && !indexed {
                    self.fetch(Phase::Literal, 1 << width);
                } else {
                    self.fetch(Phase::Disp, 1 << width);
                }
            }
            0x60..=0x7f => self.memory(base),
            0x80..=0xdf => self.fetch(Phase::Indirect, 1 << (group - 4)),
            0xe0..=0xef if !indexed => self.immediate(u64::from(reg)),
            0xf3 => self.fetch(Phase::Disp, 4),
            0xf4 if !indexed && spec.access != Access::Field && spec.bytes <= 4 => {
                self.fetch(Phase::Literal, spec.bytes);
            }
            0xf8..=0xfb => self.fetch(Phase::Indirect, 1 << (reg - 24).min(2)),
            0xfc..=0xfe if !indexed => self.fetch(Phase::Double, 1 << (reg - 28)),
            _ => self.stop(),
        }
    }

    fn register(&mut self, reg: u8, spec: Spec) {
        let id = usize::from(reg);
        let slot = usize::from(self.flight.second);
        if (spec.bytes == 8 && reg == 31) || spec.access == Access::Field {
            return self.stop();
        }
        self.flight.args[slot].register = Some(reg);
        let mut value = u64::from(self.regs.r[id]);
        if spec.bytes == 8 {
            value |= u64::from(self.regs.r[id + 1]) << 32;
        } else if spec.loads() {
            value &= u64::from(mask(spec.bytes));
        }
        if spec.access == Access::Input {
            self.request(Phase::Input, value as u32, spec.bytes, 0);
        } else {
            self.loaded(value);
        }
    }

    fn immediate(&mut self, literal: u64) {
        let Some(spec) = self.spec() else {
            return self.stop();
        };
        match spec.access {
            Access::Read | Access::Address => self.loaded(literal),
            Access::Input => self.request(Phase::Input, literal as u32, spec.bytes, 0),
            Access::Field if self.flight.phase == Phase::Literal => {
                self.flight.offset = signed(literal as u32, self.flight.bus.bytes);
                self.memory(self.flight.args[usize::from(self.flight.second)].address);
            }
            _ => self.stop(),
        }
    }

    fn memory(&mut self, base: u32) {
        let Some(spec) = self.spec() else {
            return self.stop();
        };
        let slot = usize::from(self.flight.second);
        let offset = self.flight.offset;
        let arg = &mut self.flight.args[slot];
        let address = if spec.access == Access::Field {
            arg.bit = (offset & 7) as u8;
            base.wrapping_add_signed((offset as i32) >> 3)
        } else {
            base.wrapping_add(offset)
        };
        arg.address = address;
        if spec.loads() && self.has_length() {
            // Decimal arithmetic resolves the destination address, then
            // fetches the pattern before reading the accumulator byte.
            self.fetch(Phase::Length, 1);
        } else if spec.loads() {
            let width = if matches!(self.flight.op, 0x86 | 0x96) && slot == 1 {
                4
            } else {
                spec.bytes
            };
            self.request(Phase::Load, address, width, 0);
        } else if spec.access == Access::Input {
            self.request(Phase::Input, address, spec.bytes, 0);
        } else {
            self.loaded(u64::from(address));
        }
    }

    pub(super) fn loaded(&mut self, value: u64) {
        self.flight.args[usize::from(self.flight.second)].value = value;
        if self.has_length() {
            self.fetch(Phase::Length, 1);
        } else {
            self.next_operand();
        }
    }

    fn next_operand(&mut self) {
        self.flight.offset = 0;
        if self.flight.op >= 0xd0 {
            self.single();
        } else if self.flight.second {
            self.execute();
        } else {
            self.flight.second = true;
            self.operand();
        }
    }
}

impl State {
    /// Reject mismatched transfer classes and operands before installing a cut.
    pub(super) fn valid_phase(&self) -> bool {
        let f = &self.flight;
        let t = f.bus;
        let bytes = t.bytes;
        let op = f.op;
        let sub = f.format & 31;
        let unary_op = op & !1;
        let arg = f.args[usize::from(f.second)];
        if (op == 0x3f && f.args[0].register == Some(31))
            || (matches!(op, 0x3f | 0x86 | 0x96 | 0xa6 | 0xb6) && f.args[1].register == Some(31))
        {
            return false;
        }
        let stack = bytes == 4 && t.address == self.regs.r[crate::SP];
        let exception = matches!(f.vector, 2 | 21 | 24..=27 | 48..=319);
        let string =
            matches!(op, 0x58 | 0x5a) && bytes == self.width() && f.second && self.spec().is_some();
        let spec = self.spec();
        let descriptor = spec.is_some() && (!f.second || op < 0xd0);
        match f.phase {
            Phase::Idle | Phase::Stopped => false,
            Phase::Opcode => bytes == 1 && t.address == self.regs.pc,
            Phase::Format => bytes == 1 && (binary(op, 0).is_some() || op == 0x5d),
            Phase::LoopReg => bytes == 1 && matches!(op, 0xc6 | 0xc7),
            Phase::Branch => match op {
                0x48 | 0x70..=0x7a | 0x7c..=0x7f | 0xc6 | 0xc7 => bytes == 2,
                0x60..=0x6a | 0x6c..=0x6f => bytes == 1,
                _ => false,
            },
            Phase::Mode => descriptor && bytes == 1,
            Phase::Indexed => descriptor && bytes == 1 && self.mode_bit(),
            Phase::Length => descriptor && bytes == 1 && self.has_length(),
            Phase::Literal | Phase::Disp | Phase::Indirect | Phase::Double | Phase::Outer => {
                descriptor && bytes <= 4
            }
            Phase::Pointer => descriptor && bytes == 4,
            Phase::Load => {
                spec.is_some_and(Spec::loads)
                    && t.address == arg.address
                    && bytes
                        == if f.second && matches!(op, 0x86 | 0x96) {
                            4
                        } else {
                            self.width()
                        }
            }
            Phase::Input => !f.second && matches!(op, 0x20 | 0x22 | 0x24) && bytes == size(op),
            Phase::Output => f.second && matches!(op, 0x21 | 0x23 | 0x25) && bytes == size(op),
            Phase::Write => descriptor && bytes == self.width(),
            Phase::Swap => matches!(op, 0x41 | 0x43 | 0x45) && f.second && bytes == size(op),
            Phase::Pop => stack && unary_op == 0xe6,
            Phase::RestoreFp => stack && op == 0xcc,
            Phase::ReturnPc => stack && (op == 0xca || matches!(unary_op, 0xe2 | 0xea | 0xfa)),
            Phase::ReturnPsw => stack && matches!(unary_op, 0xea | 0xfa),
            Phase::ReturnAp => stack && unary_op == 0xe2,
            Phase::Call => stack && op == 0x49,
            Phase::Link => stack && (matches!(op, 0x48 | 0x49) || unary_op == 0xe8),
            Phase::PushMask => stack && unary_op == 0xec,
            Phase::PopMask => {
                unary_op == 0xe4
                    && t.address == self.regs.r[crate::SP]
                    && f.counter != 0
                    && bytes == if f.counter == 1 << 31 { 2 } else { 4 }
            }
            Phase::Detail => stack && matches!(f.vector, 21 | 24..=27),
            Phase::Code => stack && matches!(f.vector, 21 | 24..=27 | 48..=63),
            Phase::SavePsw | Phase::SavePc => stack && exception,
            Phase::Vector => {
                exception
                    && bytes == 4
                    && t.address == (self.regs.pr[5] & !0xfff) + u32::from(f.vector) * 4
            }
            Phase::Ack => bytes == 1 && t.address == 0 && self.regs.psw & crate::IE != 0,
            Phase::StringRead => string && self.string_read_address() == Some(t.address),
            Phase::StringWrite => string && (8..=12).contains(&sub) && f.counter < f.args[1].length,
            Phase::StringCompare => string && sub <= 2 && f.counter < f.args[1].length,
            Phase::Field => {
                let field = f.args[usize::from(sub >= 24)];
                op == 0x5d
                    && f.second
                    && descriptor
                    && bytes == 4
                    && t.address == field.address
                    && (1..=32 - u32::from(field.bit)).contains(&field.length)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SPECS, State, binary, unary};
    use crate::Variant;

    #[test]
    fn the_table_holds_the_descriptors_of_every_opcode() {
        let mut state = State::reset(Variant::Upd70616);
        let mut described = 0;
        for op in 0..=u8::MAX {
            for format in 0..=u8::MAX {
                let pair = binary(op, format & 31);
                for second in [false, true] {
                    state.flight.op = op;
                    state.flight.format = format;
                    state.flight.second = second;
                    let want = if op >= 0xd0 {
                        unary(op)
                    } else {
                        pair.map(|(first, last)| if second { last } else { first })
                    };
                    assert_eq!(state.spec(), want, "{op:02x} {format:02x} {second}");
                    described += usize::from(want.is_some());
                }
            }
            if op < 0xd0 {
                let format = SPECS[usize::from(op)][0].is_some();
                assert_eq!(format, binary(op, 0).is_some(), "{op:02x}");
            }
        }
        assert!(described > 50_000, "{described}");
    }
}
