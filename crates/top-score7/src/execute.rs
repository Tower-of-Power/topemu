// SPDX-License-Identifier: MPL-2.0
//! Decode the two payload widths into shared register and transfer operations.

use crate::alu::{T, extend};
use crate::memory::{Access, AfterDrain, Cache, Phase};
use crate::{Boundary, Cause, Kind, Request, Score7, Width};

enum Flow {
    Next,
    Jump(u32),
    Data(Access),
    Drain(AfterDrain),
    Unusable(u32),
    Debug,
}

type Execution = Result<Flow, Cause>;

impl Score7 {
    pub(super) fn execute(&mut self, word: u32) -> Option<Boundary> {
        let upper = self.regs.pc & 2 != 0;
        let width = match word & 0x8000_8000 {
            0 => Width::Compact,
            0x8000_0000 => Width::Parallel(!upper && self.regs.cr[1] & T != 0),
            0x8000_8000 if !upper => Width::Long,
            _ => {
                self.regs.cr[6] = self.regs.pc;
                return Some(self.raise(Cause::Parity));
            }
        };
        self.width = Some(width);
        let result = match width {
            Width::Long => self.long(((word >> 1) & 0x3fff_8000) | (word & 0x7fff)),
            Width::Compact => self.compact(if upper { word >> 16 } else { word & 0x7fff }),
            Width::Parallel(first) => self.compact(if first {
                word & 0x7fff
            } else {
                (word >> 16) & 0x7fff
            }),
        };
        match result {
            Err(cause) => Some(self.raise(cause)),
            Ok(Flow::Next) => Some(self.advance()),
            Ok(Flow::Jump(target)) => Some(self.retire(target)),
            Ok(Flow::Data(access)) => {
                self.phase = Phase::Access(access);
                None
            }
            Ok(Flow::Unusable(unit)) => {
                let event = self.raise(Cause::Unusable);
                self.regs.cr[2] |= unit << 6;
                Some(event)
            }
            Ok(Flow::Drain(action)) => {
                self.phase = Phase::Drain(action);
                None
            }
            Ok(Flow::Debug) => {
                let site = self.site();
                self.regs.cr[29] |= (1 << 26) | 2;
                self.regs.cr[30] = site.epc();
                self.restart((self.regs.cr[3] & 0xffff_0000) + 0x1fc);
                Some(Boundary::Breakpoint(site))
            }
        }
    }

    fn branch(&mut self, condition: usize, target: u32, link: bool) -> Flow {
        if !self.regs.condition(condition) {
            return Flow::Next;
        }
        if condition & 15 == 14 {
            self.regs.sr[0] -= 1;
        }
        if link {
            self.regs.gpr[3] = self.site().next();
        }
        Flow::Jump(target)
    }

    fn long(&mut self, code: u32) -> Execution {
        let op = code >> 25;
        let dst = (code as usize >> 20) & 31;
        let base = (code as usize >> 15) & 31;
        let src = (code as usize >> 10) & 31;
        let update = code & 1 != 0;
        let value = self.regs.gpr[dst];
        let left = self.regs.gpr[base];
        match op {
            0 if code & 0x380 == 0 => return self.special(code, dst, base, src),
            1 | 5 => {
                let func = (code >> 17) & 7;
                let raw = (code >> 1) & 0xffff;
                let imm = if op == 5 {
                    raw << 16
                } else if matches!(func, 0 | 2 | 6) {
                    extend(raw, 16)
                } else {
                    raw
                };
                match func {
                    0 => self.regs.gpr[dst] = self.regs.arithmetic(value, imm, 0, update),
                    2 if op == 1 && update => self.regs.compare(value, imm, 3)?,
                    4 | 5 => self.regs.gpr[dst] = self.regs.logic(value, imm, func, update),
                    6 if !update => self.regs.gpr[dst] = imm,
                    _ => return Err(Cause::Reserved),
                }
            }
            2 => {
                let target = (self.regs.pc & 0xfe00_0000) | (code & 0x01ff_fffe);
                return Ok(self.branch(15, target, update));
            }
            3 | 7 => {
                let indexed = left.wrapping_add(extend(code >> 3, 12));
                let address = if op == 3 { indexed } else { left };
                return Ok(Flow::Data(
                    Access::normal(code & 7, address, dst, value).indexed(base, indexed),
                ));
            }
            4 => {
                let displacement = ((code >> 5) & 0x000f_fc00) | (code & 0x3fe);
                let target = self.regs.pc.wrapping_add(extend(displacement, 20));
                return Ok(self.branch(src, target, update));
            }
            6 => return self.control(code & 0x7fff, dst, base),
            8 => self.regs.gpr[dst] = self.regs.arithmetic(left, extend(code >> 1, 14), 0, update),
            12 | 13 => self.regs.gpr[dst] = self.regs.logic(left, (code >> 1) & 0x3fff, op, update),
            16..=23 => {
                let address = left.wrapping_add(extend(code, 15));
                return Ok(Flow::Data(Access::normal(op & 7, address, dst, value)));
            }
            24 => return self.maintenance(dst, left.wrapping_add(extend(code, 15))),
            _ => return Err(Cause::Reserved),
        }
        Ok(Flow::Next)
    }

    fn special(&mut self, code: u32, dst: usize, base: usize, src: usize) -> Execution {
        let op = (code >> 1) & 63;
        let update = code & 1 != 0;
        let left = self.regs.gpr[base];
        let right = self.regs.gpr[src];
        let field = (code >> 10) & 31;
        let value = self.regs.gpr[dst];
        match op {
            0 | 5 if matches!(code, 0 | 10) => {}
            1 if !update => return Err(Cause::Syscall),
            2 if !update && src & 15 != 14 => {
                if self.regs.condition(src) {
                    return Err(Cause::Trap);
                }
            }
            3 if !update => return Ok(self.breakpoint()),
            4 => return Ok(self.branch(src, left, update)),
            6 | 7 if !update => {
                return Ok(Flow::Data(Access::atomic(left, dst, value, op == 7)));
            }
            8..=11 => self.regs.gpr[dst] = self.regs.arithmetic(left, right, op, update),
            12 | 13 if update => self
                .regs
                .compare(left, if op == 12 { right } else { 0 }, dst)?,
            15 => self.regs.gpr[dst] = self.regs.arithmetic(0, right, 2, update),
            16..=19 => self.regs.gpr[dst] = self.regs.logic(left, right, op, update),
            20..=23 if update => self.regs.bit(dst, left, field, op),
            24 | 26..=31 | 56 | 58..=63 if update || !matches!(op & 7, 5 | 7) => {
                let count = if op >= 56 { field } else { right };
                self.regs.gpr[dst] = self.regs.shift(left, count, op & 7, update);
            }
            32..=35 if !update => self.regs.engine(left, right, op)?,
            36 | 37 if !update && (1..=3).contains(&src) => {
                let low = if src == 3 { base } else { dst };
                if op == 36 {
                    if src & 2 != 0 {
                        self.regs.gpr[dst] = self.regs.ceh;
                    }
                    if src & 1 != 0 {
                        self.regs.gpr[low] = self.regs.cel;
                    }
                } else {
                    if src & 2 != 0 {
                        self.regs.ceh = value;
                    }
                    if src & 1 != 0 {
                        self.regs.cel = self.regs.gpr[low];
                    }
                }
            }
            40 if !update && src < 3 => self.regs.gpr[dst] = self.regs.sr[src],
            41 if !update && src < 3 => self.regs.sr[src] = left,
            42 if !update => self.regs.test(src),
            43 if !update && src & 15 != 14 => {
                if self.regs.condition(src) {
                    self.regs.gpr[dst] = left;
                }
            }
            44..=47 => self.regs.gpr[dst] = self.regs.extension(left, op, update),
            48 | 49 | 51..=53 | 55 if !update => {
                let access = Access::combine(op, left, dst, value, self.regs.sr[2]);
                return Ok(Flow::Data(access.indexed(base, left.wrapping_add(4))));
            }
            _ => return Err(Cause::Reserved),
        }
        Ok(Flow::Next)
    }

    fn breakpoint(&self) -> Flow {
        if self.regs.debug() {
            Flow::Next
        } else {
            Flow::Debug
        }
    }

    fn control(&mut self, function: u32, dst: usize, cr: usize) -> Execution {
        let unit = (function >> 3) & 3;
        if unit != 0 {
            // With CU enabled there is still no coprocessor to accept it.
            return if self.regs.cr[0] & (1 << (28 + unit)) == 0 {
                Ok(Flow::Unusable(unit))
            } else {
                Err(Cause::Reserved)
            };
        }
        if !matches!(function, 0 | 1 | 0x84 | 0xa4 | 0xc4) {
            return Err(Cause::Reserved);
        }
        if self.regs.user() && self.regs.cr[0] & (1 << 28) == 0 {
            return Ok(Flow::Unusable(0));
        }
        match function {
            0 => {
                let mask = match cr {
                    0 => 0xf0ff_003f,
                    1 => 0x7fff,
                    2 => 0x0003_0000,
                    3 => 0xffff_0001,
                    4 => 0x7c,
                    5 | 30 => !1,
                    6 | 31 => u32::MAX,
                    18 => 0,
                    29 => 0x3000_0100,
                    _ => return Err(Cause::Reserved),
                };
                self.regs.cr[cr] = (self.regs.cr[cr] & !mask) | (self.regs.gpr[dst] & mask);
            }
            1 if matches!(cr, 0..=6 | 18 | 29..=31) => self.regs.gpr[dst] = self.regs.cr[cr],
            0x84 => {
                self.regs.restore();
                self.atomic = false;
                return Ok(Flow::Jump(self.regs.cr[5] & !1));
            }
            0xa4 if self.regs.debug() => {
                self.regs.cr[29] &= !(1 << 26);
                return Ok(Flow::Jump(self.regs.cr[30] & !1));
            }
            0xc4 => return Ok(Flow::Drain(AfterDrain::Sleep)),
            _ => return Err(Cause::Reserved),
        }
        Ok(Flow::Next)
    }

    fn maintenance(&mut self, op: usize, address: u32) -> Execution {
        if self.regs.user() && self.regs.cr[0] & (1 << 28) == 0 {
            return Ok(Flow::Unusable(0));
        }
        match op {
            0 | 1 | 8 | 9 => return Ok(Flow::Data(Access::prefetch(address, op < 8, op & 1 != 0))),
            2 => self
                .instruction
                .invalidate(Request::read(address, Kind::Fetch)),
            10 => self.data.invalidate(Request::read(address, Kind::Load)),
            16 => self.instruction = Cache::default(),
            24 => self.data = Cache::default(),
            26 => return Ok(Flow::Drain(AfterDrain::Continue)),
            27 => return Ok(Flow::Drain(AfterDrain::Toggle)),
            _ => return Err(Cause::Reserved),
        }
        Ok(Flow::Next)
    }

    fn compact(&mut self, code: u32) -> Execution {
        let dst = (code as usize >> 8) & 15;
        let base = (code as usize >> 4) & 15;
        let func = code & 15;
        let imm = (code >> 3) & 31;
        let left = self.regs.gpr[dst];
        let right = self.regs.gpr[base];
        match code >> 12 {
            0 => match func {
                0 if code == 0 => {}
                1 => self.regs.gpr[dst] = self.regs.gpr[base + 16],
                2 => self.regs.gpr[dst + 16] = right,
                3 => self.regs.gpr[dst] = right,
                4 | 12 => return Ok(self.branch(dst, right, func == 12)),
                5 if base == 0 => self.regs.test(dst),
                8 | 10 | 11 => self.regs.gpr[dst] = self.regs.shift(left, right, func & 3, true),
                9 => self.regs.gpr[dst] = self.regs.arithmetic(left, right, 1, true),
                _ => return Err(Cause::Reserved),
            },
            2 => match func {
                0 | 1 => self.regs.gpr[dst] = self.regs.arithmetic(left, right, func * 2, true),
                2 => self.regs.gpr[dst] = self.regs.arithmetic(0, right, 2, true),
                3 => self.regs.compare(left, right, 3)?,
                4 | 5 | 7 => self.regs.gpr[dst] = self.regs.logic(left, right, func, true),
                6 => self.regs.gpr[dst] = self.regs.logic(right, 0, 2, true),
                10 | 14 => {
                    let reg = dst | ((base & 8) << 1);
                    let sp = self.regs.gpr[base & 7];
                    let push = func == 14;
                    let result = if push {
                        sp.wrapping_sub(4)
                    } else {
                        sp.wrapping_add(4)
                    };
                    let address = if push { result } else { sp };
                    let access = Access::normal(func & 4, address, reg, self.regs.gpr[reg]);
                    return Ok(Flow::Data(access.indexed(base & 7, result)));
                }
                _ => {
                    let op = if func == 11 { 6 } else { func & 7 };
                    return Ok(Flow::Data(Access::normal(op, right, dst, left)));
                }
            },
            3 => {
                let target = (self.regs.pc & !0xfff) | (code & 0xffe);
                return Ok(self.branch(15, target, code & 1 != 0));
            }
            4 => {
                let target = self.regs.pc.wrapping_add(extend(code, 8) << 1);
                return Ok(self.branch(dst, target, false));
            }
            5 => self.regs.gpr[dst] = code & 255,
            6 => match func & 7 {
                0 => {
                    self.regs.gpr[dst] =
                        self.regs
                            .arithmetic(left, 1 << (imm & 15), (imm >> 3) & 2, true);
                }
                1 | 3 => self.regs.gpr[dst] = self.regs.shift(left, imm, func & 2, true),
                2 => return Ok(self.breakpoint()),
                _ => self.regs.bit(dst, left, imm, func),
            },
            7 if func & 3 != 2 => {
                let shift = match func & 3 {
                    0 => 2,
                    1 => 1,
                    _ => 0,
                };
                let address = self.regs.gpr[2].wrapping_add(imm << shift);
                let op = if func & 7 == 3 { 6 } else { func & 7 };
                return Ok(Flow::Data(Access::normal(op, address, dst, left)));
            }
            _ => return Err(Cause::Reserved),
        }
        Ok(Flow::Next)
    }
}
