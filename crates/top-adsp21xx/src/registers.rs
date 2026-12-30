// SPDX-License-Identifier: MPL-2.0
use super::{BANK, Bank, MASK, REVERSE, State};

const PC: usize = 0;
const COUNT: usize = 1;
const STATUS: usize = 2;
const LOOP: usize = 3;

pub(super) fn signed(v: u16, bits: u32) -> i16 {
    i16::from_ne_bytes((v << (16 - bits)).to_ne_bytes()) >> (16 - bits)
}

impl State {
    pub(super) fn bank(&self) -> &Bank {
        &self.banks[usize::from(self.mstat & BANK)]
    }
    pub(super) fn bank_mut(&mut self) -> &mut Bank {
        &mut self.banks[usize::from(self.mstat & BANK)]
    }

    /// I is always advanced in natural order. Return the original bus
    /// address and the carry across either end of the circular buffer.
    pub(super) fn address(&mut self, i: usize, m: usize) -> (u16, bool) {
        let start = self.index[i];
        let length = self.length[i];
        let base = i32::from(start & !(length.next_power_of_two() - 1));
        let mut next = i32::from(start) + i32::from(self.modify[m]);
        let wrap = length != 0 && (next < base || next >= base + i32::from(length));
        if wrap {
            if next < base {
                next += i32::from(length);
            } else {
                next -= i32::from(length);
            }
        }
        self.index[i] = u16::try_from(next & i32::from(MASK)).unwrap_or_default();
        let a = if i < 4 && self.mstat & REVERSE != 0 {
            start.reverse_bits() >> 2
        } else {
            start
        };
        (a, wrap)
    }

    pub(super) fn indexed(&mut self, dag2: bool, field: u16) -> u16 {
        let first = usize::from(dag2) * 4;
        self.address(
            first + usize::from((field >> 2) & 3),
            first + usize::from(field & 3),
        )
        .0
    }

    fn available_slot(&mut self, stack: usize) -> Option<usize> {
        let depth = self.depth[stack];
        if depth == [16, 4, 4, 4][stack] {
            self.overflow |= 2 << (stack * 2);
            None
        } else {
            Some(usize::from(depth))
        }
    }
    fn reserve(&mut self, stack: usize) -> Option<usize> {
        let slot = self.available_slot(stack)?;
        self.depth[stack] += 1;
        Some(slot)
    }
    fn pop(&mut self, stack: usize) -> Option<usize> {
        let d = &mut self.depth[stack];
        *d = d.checked_sub(1)?;
        Some(usize::from(*d))
    }
    pub(super) fn push_pc(&mut self, pc: u16) {
        if let Some(i) = self.reserve(PC) {
            self.pc_stack[i] = pc & MASK;
        }
    }
    fn pop_pc(&mut self) -> u16 {
        self.pop(PC).map_or(0, |i| self.pc_stack[i])
    }
    fn pop_counter(&mut self) {
        if let Some(i) = self.pop(COUNT) {
            self.cntr = self.counters[i];
        }
    }
    fn push_status(&mut self) {
        if let Some(i) = self.reserve(STATUS) {
            self.status[i] = [self.astat, self.mstat, self.imask];
        }
    }
    fn restore_status(&mut self) {
        if let Some(i) = self.pop(STATUS) {
            [self.astat, self.mstat, self.imask] = self.status[i];
        }
    }
    pub(super) fn stacks(&mut self, op: u16) {
        if op & 16 != 0 {
            self.pop_pc();
        }
        if op & 8 != 0 {
            self.pop(LOOP);
        }
        if op & 4 != 0 {
            self.pop_counter();
        }
        if op & 2 != 0 {
            if op & 1 != 0 {
                self.restore_status();
            } else {
                self.push_status();
            }
        }
    }

    pub(super) fn start_loop(&mut self, descriptor: u32) {
        // Check both overflow latches before committing either push.
        let (Some(end), Some(start)) = (self.available_slot(LOOP), self.available_slot(PC)) else {
            return;
        };
        self.loops[end] = descriptor;
        self.pc_stack[start] = self.pc;
        self.depth[LOOP] += 1;
        self.depth[PC] += 1;
    }

    pub(super) fn sequence(&mut self) {
        let current = self.pc;
        self.pc = (current + 1) & MASK;
        let Some(top) = self.depth[LOOP].checked_sub(1) else {
            return;
        };
        let descriptor = self.loops[usize::from(top)];
        if u32::from(current) == descriptor >> 4 {
            // The encoded condition is the continue condition (15 = FOREVER).
            if self.condition(u16::from(descriptor.to_le_bytes()[0])) {
                self.pc = self.pc_stack[usize::from(self.depth[PC].saturating_sub(1))];
            } else {
                self.pop(LOOP);
                self.pop_pc();
            }
        }
    }
    pub(super) fn condition(&mut self, field: u16) -> bool {
        let flags = self.astat;
        let lt = (flags & 2 != 0) ^ (flags & 4 != 0);
        let yes = match (field >> 1) & 7 {
            0 => flags & 1 != 0,
            1 => !lt && flags & 1 == 0,
            2 => lt,
            3 => flags & 4 != 0,
            4 => flags & 8 != 0,
            5 => flags & 16 != 0,
            6 => flags & 64 != 0,
            _ if field & 1 != 0 => return true,
            _ => {
                self.cntr = self.cntr.wrapping_sub(1) & MASK;
                if self.cntr == 0 {
                    self.pop_counter();
                    return false;
                }
                return true;
            }
        };
        yes ^ (field & 1 != 0)
    }
    pub(super) fn interrupt(&mut self) {
        let level = if self.irq2 && self.icntl & 4 == 0 {
            32
        } else {
            0
        };
        let enabled = (self.pending | level) & self.imask;
        if enabled == 0 {
            return;
        }
        let bit = enabled.ilog2();
        let source = 1 << bit;
        self.pending &= !source;
        self.push_pc(self.pc);
        self.push_status();
        self.imask &= if self.icntl & 0x10 == 0 {
            0
        } else {
            !((source << 1) - 1)
        };
        self.pc = 4 * (6 - u16::try_from(bit).unwrap_or_default());
        self.idle = false;
    }
    pub(super) fn ret(&mut self, interrupt: bool) {
        self.pc = self.pop_pc();
        if interrupt {
            self.restore_status();
        }
    }

    /// Reading the PC-stack port pops a value, just like a register move.
    pub fn read_reg(&mut self, group: u8, reg: u8) -> u16 {
        let n = usize::from(reg & 15);
        match group & 3 {
            0 => self.bank().r[n],
            g @ 1..=2 => {
                let i = usize::from(g - 1) * 4 + n % 4;
                match n / 4 {
                    0 => self.index[i],
                    1 => u16::from_ne_bytes(self.modify[i].to_ne_bytes()),
                    2 => self.length[i],
                    _ => 0,
                }
            }
            _ => match n {
                0 => self.astat,
                1 => self.mstat,
                2 => self
                    .depth
                    .iter()
                    .enumerate()
                    .fold(self.overflow, |v, (i, &d)| {
                        v | (u16::from(d == 0) << (i * 2))
                    }),
                3 => self.imask,
                4 => self.icntl,
                5 | 13 => self.cntr,
                6 => u16::from_ne_bytes(self.bank().sb.to_ne_bytes()),
                7 => u16::from(self.px),
                8 | 10 => self.ports[(n - 8) / 2].rx,
                15 => self.pop_pc(),
                _ => 0,
            },
        }
    }

    pub fn write_reg(&mut self, group: u8, reg: u8, value: u16) {
        let n = usize::from(reg & 15);
        match group & 3 {
            0 => {
                let r = &mut self.bank_mut().r;
                if n == 12 {
                    r[13] = u16::from_ne_bytes((signed(value, 16) >> 15).to_ne_bytes());
                }
                r[n] = if n == 9 || n == 13 {
                    u16::from_ne_bytes(signed(value, 8).to_ne_bytes())
                } else {
                    value
                };
            }
            g @ 1..=2 => {
                let i = usize::from(g - 1) * 4 + n % 4;
                match n / 4 {
                    0 => self.index[i] = value & MASK,
                    1 => self.modify[i] = signed(value, 14),
                    2 => self.length[i] = value & MASK,
                    _ => {}
                }
            }
            _ => match n {
                0 => self.astat = value & 255,
                1 => self.mstat = value & 127,
                3 => self.imask = value & 63,
                4 => self.icntl = value & 31,
                5 => {
                    if let Some(i) = self.reserve(COUNT) {
                        self.counters[i] = self.cntr;
                    }
                    self.cntr = value & MASK;
                }
                6 => self.bank_mut().sb = signed(value, 5),
                7 => self.px = value.to_le_bytes()[0],
                9 | 11 => {
                    let port = &mut self.ports[(n - 9) / 2];
                    if port.tx_shift.is_some() {
                        port.tx_holding = Some(value);
                    } else {
                        port.phase = 0;
                        port.tx_shift = Some(value);
                    }
                }
                12 => self.pending = ((self.pending & !value) | (value >> 8)) & 63,
                13 => self.cntr = value & MASK,
                15 => self.push_pc(value),
                _ => {}
            },
        }
    }
}
