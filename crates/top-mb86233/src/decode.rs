// SPDX-License-Identifier: MPL-2.0
//! Build a transaction from immutable issue-time registers. No port is
//! touched until all selectors, addressing modes and ALU work are known.

use crate::alu::{self, Writeback};
use crate::registers::{NEGATIVE, Registers, ZERO};
use crate::{Port, low_half};

#[derive(Clone, Copy)]
pub(super) enum Source {
    Value(u32),
    Port(Port),
}

#[derive(Clone, Copy)]
pub(super) enum Sink {
    None,
    Register(u8),
    Port(Port),
    Pair(Port),
    Target,
    Repeat,
}

pub(super) struct Plan {
    pub next: Registers,
    pub source: Source,
    pub sink: Sink,
    pub late: Option<Writeback>,
}

fn selector(field: u16) -> u8 {
    field.to_le_bytes()[0] & 63
}

fn input(regs: &Registers, field: u16) -> Option<Source> {
    let reg = selector(field);
    if (0x20..0x30).contains(&reg) {
        Some(Source::Port(Port::Register(reg - 0x20)))
    } else {
        regs.read(reg).map(Source::Value)
    }
}

fn output(regs: &Registers, field: u16) -> Option<Sink> {
    let reg = selector(field);
    if (0x20..0x30).contains(&reg) {
        Some(Sink::Port(Port::Register(reg - 0x20)))
    } else {
        regs.writable(reg).then_some(Sink::Register(reg))
    }
}

fn signed_literal(word: u32) -> u32 {
    let [a, b, c, _] = word.to_le_bytes();
    u32::from_le_bytes([a, b, c, if c & 0x80 == 0 { 0 } else { 0xff }])
}

impl Plan {
    pub fn decode(regs: &Registers, word: u32, pins: [bool; 4]) -> Option<Self> {
        let major = word >> 26;
        let sub = (word >> 17) & 7;
        let field = word.to_le_bytes()[3];
        let operand = low_half(word);
        let mut plan = Self {
            next: *regs,
            source: Source::Value(0),
            sink: Sink::None,
            late: None,
        };
        match major {
            0 | 7 => {
                let op = low_half(word >> 21).to_le_bytes()[0] & 31;
                alu::execute(op, &mut plan.next, &mut plan.late)?;
                plan.transfer(regs, word)?;
            }
            0x0d if sub == 5 => plan.next.mode = operand,
            0x0e => match field & 3 {
                0 => plan.next.p = (regs.p & 0xff00_0000) | (word & 0x00ff_ffff),
                1 => plan.next.a = signed_literal(word),
                2 => plan.next.b = signed_literal(word),
                _ => plan.next.d = signed_literal(word),
            },
            0x0f => {
                let op = low_half(word >> 20).to_le_bytes()[0] & 31;
                match sub {
                    0 if operand & !0x1c == 0 => {
                        alu::execute(op, &mut plan.next, &mut plan.late)?;
                        if plan.late.is_some() {
                            return None;
                        }
                        if operand & 4 != 0 {
                            plan.next.a = 0;
                        }
                        if operand & 8 != 0 {
                            plan.next.b = 0;
                        }
                        if operand & 16 != 0 && op == 0 {
                            plan.next.d = 0;
                        }
                    }
                    2 if op == 0 => {
                        plan.source = if operand & 0x8000 == 0 {
                            Source::Value(u32::from(operand))
                        } else {
                            input(regs, operand)?
                        };
                        plan.sink = Sink::Repeat;
                        plan.next.pc = regs.pc.wrapping_add(1);
                        return Some(plan);
                    }
                    _ => return None,
                }
            }
            0x10..=0x1f => {
                plan.source = Source::Value(signed_literal(word));
                plan.sink = output(regs, u16::from(field))?;
            }
            0x2f | 0x3f => plan.flow(regs, word, pins)?,
            _ => return None,
        }
        if plan.late.is_none() {
            plan.next.advance();
            if regs.repeat != 1 && matches!(plan.sink, Sink::Target) {
                // A repeated branch still reads its target and updates the stack.
                plan.sink = Sink::None;
            }
        }
        Some(plan)
    }

    fn address(&mut self, n: usize, operand: u16) -> u16 {
        let base = self.next.base[n];
        let index = self.next.index[n];
        let offset = operand & 0x7f;
        let (address, delta) = match operand >> 7 {
            0 => return offset,
            1 | 2 => {
                let step = if operand & 0x100 == 0 {
                    0
                } else {
                    self.next.step[n]
                };
                (base.wrapping_add(index).wrapping_add(offset), step)
            }
            _ => {
                let mask = if operand & 0x40 == 0 {
                    u16::MAX
                } else {
                    (8 << self.next.size) - 1
                };
                let origin = if operand & 0x20 == 0 { base } else { 0 };
                let delta = ((operand & 31) ^ 16).wrapping_sub(16);
                (origin.wrapping_add(index & mask), delta)
            }
        };
        self.next.index[n] = index.wrapping_add(delta);
        address
    }

    fn transfer(&mut self, regs: &Registers, word: u32) -> Option<()> {
        let x = low_half(word) & 0x1ff;
        let y = low_half(word >> 9) & 0x1ff;
        let route = (word >> 18) & 7;
        let pair = word >> 26 == 0;
        if !pair && route == 7 {
            let form = y >> 6;
            if form <= 1 {
                self.source = input(regs, y)?;
                let dest = self.address(1, x);
                self.sink = Sink::Port(if form == 0 {
                    Port::Data(dest)
                } else {
                    Port::Io(dest)
                });
            } else {
                self.sink = output(regs, y)?;
                self.source = match form {
                    2 => Source::Port(Port::Data(self.address(1, x).wrapping_add(0x200))),
                    3 => Source::Port(Port::Data(self.address(1, x))),
                    4 => Source::Port(Port::Io(self.address(1, x))),
                    5 => Source::Port(Port::Program(self.address(0, x))),
                    6 => input(regs, x)?,
                    _ => return None,
                };
            }
            return Some(());
        }
        let first = self.address(0, x);
        let second = self.address(1, y);
        let (source, dest) = match route {
            0 | 1 => (Port::Data(first), Port::Io(second)),
            2 if !pair => (Port::Io(first), Port::Data(second)),
            3 => (Port::Data(first), Port::Data(second.wrapping_add(0x200))),
            4 => (Port::Data(first.wrapping_add(0x200)), Port::Data(second)),
            5 if !pair => (Port::Program(first), Port::Data(second)),
            _ => return None,
        };
        self.source = Source::Port(source);
        self.sink = if pair {
            Sink::Pair(dest)
        } else {
            Sink::Port(dest)
        };
        Some(())
    }

    fn flow(&mut self, regs: &Registers, word: u32, pins: [bool; 4]) -> Option<()> {
        let kind = (word >> 17) & 7;
        let test = (word >> 20) & 31;
        let operand = low_half(word);
        let positive = match test {
            0 => regs.condition == ZERO,
            1 => regs.condition != NEGATIVE,
            2 => regs.condition != 0,
            0x0a => pins[0],
            0x0b => pins[1],
            0x0c => pins[2],
            0x12 => pins[3],
            0x10 | 0x11 => {
                let n = usize::from(test == 0x11);
                let count = regs.count[n];
                if kind < 2 && count != 1 {
                    self.next.count[n] = count.wrapping_sub(1);
                }
                count != 1
            }
            0x16 => true,
            _ => return None,
        };
        if !matches!(kind, 0..=3 | 5 | 6) {
            return None;
        }
        if positive == (word & (1 << 30) != 0) {
            return Some(());
        }
        match kind {
            5 => {
                self.source = Source::Value(u32::from(regs.returns[0]));
                self.next.returns.copy_within(1.., 0);
                self.sink = Sink::Target;
            }
            6 => {
                self.source = Source::Port(Port::Data(self.address(0, operand & 0x1ff)));
                self.sink = output(regs, operand >> 9)?;
            }
            _ => {
                if kind >= 2 {
                    self.next.returns.copy_within(..3, 1);
                    self.next.returns[0] = regs.pc.wrapping_add(1);
                }
                self.source = if kind & 1 == 0 {
                    Source::Value(u32::from(operand))
                } else if operand & 0x4000 != 0 {
                    input(regs, operand)?
                } else {
                    Source::Port(Port::Data(self.address(0, operand & 0x1ff)))
                };
                self.sink = Sink::Target;
            }
        }
        Some(())
    }
}
