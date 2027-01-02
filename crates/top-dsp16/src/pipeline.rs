// SPDX-License-Identifier: MPL-2.0
//! Instruction issue, deferred writes and program bus scheduling.

use super::{Bus, Dsp16, Fault, Program, State, extend};
use top_state::{pod_enum, pod_struct};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Phase {
    #[default]
    Fetch = 0,
    Issue = 1,
    Finish = 2,
    Prime = 3,
    Trap = 4,
}
pod_enum!(Phase: u8 { Fetch = 0, Issue = 1, Finish = 2, Prime = 3, Trap = 4 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Pipeline {
    phase: Phase,
    instruction: u16,
    operand: u16,
    swap: u16,
    cache: [u16; 15],
    length: u8,
    cursor: u8,
    passes: u8,
    filling: bool,
}

pod_struct!(Pipeline {
    1 => phase: Phase,
    2 => instruction: u16,
    3 => operand: u16,
    4 => swap: u16,
    5 => cache: [u16; 15],
    6 => length: u8 => 0..16,
    7 => cursor: u8 => 0..15,
    8 => passes: u8 => 0..128,
    9 => filling: bool,
});

fn branch(major: u16) -> bool {
    matches!(major, 0 | 1 | 0x10 | 0x11 | 0x18)
}

fn table_load(major: u16) -> bool {
    matches!(major, 0x19 | 0x1b | 0x1f)
}

fn page_add(address: u16, stride: u16) -> u16 {
    (address & 0xf000) | (address.wrapping_add(stride) & 0xfff)
}

fn program_read(program: &Program, bus: &mut impl Bus, address: u16) -> u16 {
    if address < 4096 && !bus.exm() {
        program[usize::from(address)]
    } else {
        bus.external_read(address)
    }
}

fn register(op: u16) -> u16 {
    (op >> 4) & 63
}

fn check(op: u16) -> Result<(), Fault> {
    let bad = match op >> 11 {
        8..=13 | 15 => {
            let reg = register(op);
            !matches!(reg, 0..=11 | 16..=30)
                || (matches!(op >> 11, 8 | 12 | 13) && matches!(reg, 24 | 25 | 27))
        }
        // DO and REDO encode the initial count. A running loop may have
        // just one pass left, and the inactive cache has zero.
        14 => (op & 127) < 2,
        0x12 | 0x13 => op & 31 > 17 || (op >> 5) & 15 == 10,
        0x18 => (op >> 8) & 7 > 3,
        0x1a => op & 31 > 17 || (op & 0x400 != 0 && op & 31 != 14),
        0x1e => true,
        _ => false,
    };
    if bad {
        Err(Fault::Encoding(op))
    } else {
        Ok(())
    }
}

impl Pipeline {
    pub fn empty() -> Self {
        Self {
            phase: Phase::Fetch,
            instruction: 0,
            operand: 0,
            swap: 0,
            cache: [0; 15],
            length: 0,
            cursor: 0,
            passes: 0,
            filling: false,
        }
    }

    pub fn valid(&self) -> bool {
        if self.length > 15 || self.passes > 127 {
            return false;
        }
        if self.passes == 0 {
            if self.cursor != 0 || self.filling || self.phase == Phase::Prime {
                return false;
            }
        } else if self.cursor >= self.length
            || (self.filling && self.passes < 2)
            || matches!(self.phase, Phase::Fetch | Phase::Trap)
            || (self.phase == Phase::Prime && (self.cursor != 0 || self.filling))
            || (self.phase != Phase::Prime
                && self.instruction != self.cache[usize::from(self.cursor)])
        {
            return false;
        }
        match self.phase {
            Phase::Finish => check(self.instruction).is_ok(),
            Phase::Trap => self.instruction >> 10 == 0x35,
            _ => true,
        }
    }

    fn replay(&self) -> bool {
        self.passes != 0 && !self.filling
    }

    fn tail(&self) -> bool {
        self.passes != 0 && self.cursor + 1 == self.length
    }

    fn overlap(&self) -> bool {
        self.replay() && !(self.tail() && self.passes == 1)
    }

    fn begin(&mut self, op: u16) -> Result<(), Fault> {
        let length = ((op >> 7) & 15).to_le_bytes()[0];
        if length == 0 && self.length == 0 {
            return Err(Fault::Cache(op));
        }
        self.filling = length != 0;
        if self.filling {
            self.length = length;
        }
        self.passes = op.to_le_bytes()[0] & 127;
        self.cursor = 0;
        Ok(())
    }

    fn retire(&mut self) {
        if self.tail() {
            self.passes -= 1;
            self.cursor = 0;
            self.filling = false;
        } else if self.passes != 0 {
            self.cursor += 1;
        }
    }
}

impl State {
    fn fetch(&mut self, program: &Program, bus: &mut impl Bus) {
        let pipe = &mut self.pipe;
        let slot = usize::from(pipe.cursor);
        if pipe.replay() {
            pipe.instruction = pipe.cache[slot];
            if pipe.overlap() && table_load(pipe.instruction >> 11) {
                pipe.operand = program_read(program, bus, self.pt);
            }
        } else {
            pipe.instruction = program_read(program, bus, self.pc);
            if pipe.filling {
                pipe.cache[slot] = pipe.instruction;
            }
        }
        pipe.phase = Phase::Issue;
    }

    fn enter(&mut self, vector: u16, external: bool) {
        self.servicing = true;
        self.ports.enter(external);
        self.pc = vector;
    }

    fn control(&mut self, op: u16) {
        if !self.predicate.take().unwrap_or(true) {
            return;
        }
        let target = if op >> 11 == 0x18 {
            match (op >> 8) & 3 {
                0 => self.pr,
                1 => self.pi,
                2 => self.pt,
                _ => {
                    self.pr = self.pc;
                    self.pt
                }
            }
        } else {
            if op & 0x8000 != 0 {
                self.pr = self.pc;
            }
            (self.pc & 0xf000) | (op & 0xfff)
        };
        self.set_pc(target);
    }

    fn latch_x(&mut self, op: u16) {
        self.arithmetic.x = self.pipe.operand;
        self.pt = page_add(self.pt, if op & 16 == 0 { 1 } else { self.stride });
    }
}

impl Dsp16 {
    /// Advance exactly one machine cycle. True means an instruction retired.
    /// Keep the same immutable internal program across cycles and restores.
    ///
    /// # Errors
    /// Returns a fault on an unsupported instruction, pin mode or cache sequence.
    /// Stop the device and inspect the failing program before resuming.
    pub fn cycle(&mut self, program: &Program, bus: &mut impl Bus) -> Result<bool, Fault> {
        trial(self.state.pc, self.state.servicing);
        let returning =
            self.state.pipe.phase == Phase::Finish && self.state.pipe.instruction >> 8 == 0xc1;
        let retired = match self.state.pipe.phase {
            Phase::Fetch => {
                self.state.fetch(program, bus);
                false
            }
            Phase::Issue => self.issue(program, bus)?,
            Phase::Trap => {
                self.state.enter(2, false);
                self.state.pipe.phase = Phase::Finish;
                false
            }
            Phase::Finish => {
                self.finish()?;
                self.state.pipe.retire();
                self.state.fetch(program, bus);
                true
            }
            Phase::Prime => {
                self.state.fetch(program, bus);
                true
            }
        };
        self.clock_ports(bus);
        // The last PIDS release in the handler still targets its own input
        // latch. Restore the interrupted latch only when IRETURN retires.
        if returning {
            self.state.ports.leave();
            self.state.servicing = false;
        }
        Ok(retired)
    }

    /// [`Self::cycle`] with every port clock in the model. It is the
    /// reference for the countdown of the ports, and the way to switch that
    /// off.
    ///
    /// # Errors
    /// As [`Self::cycle`].
    pub fn cycle_by_clock(&mut self, program: &Program, bus: &mut impl Bus) -> Result<bool, Fault> {
        self.settle();
        self.cycle(program, bus)
    }

    fn issue(&mut self, program: &Program, bus: &mut impl Bus) -> Result<bool, Fault> {
        let state = &mut self.state;
        let op = state.pipe.instruction;
        let major = op >> 11;
        check(op)?;
        if state.predicate.is_some() && (!branch(major) || op >> 8 == 0xc1) {
            return Err(Fault::Encoding(op));
        }
        let protected = branch(major) || matches!(major, 14 | 0x1a);
        if state.pipe.passes != 0 && (protected || major == 10) {
            return Err(Fault::Cache(op));
        }
        let requests = state.ports.requests(bus.interrupt()) & state.interrupt_mask;
        state.interrupt_mask = state.ports.enables();
        if requests != 0 && !state.servicing && !protected && state.pipe.passes == 0 {
            state.enter(1, requests & 1 != 0);
            state.pipe.phase = Phase::Fetch;
            return Ok(false);
        }

        if !state.pipe.replay() {
            state.set_pc(page_add(state.pc, 1));
        }
        if major == 14 {
            state.pipe.begin(op)?;
            if state.pipe.filling {
                state.fetch(program, bus);
                return Ok(true);
            }
            state.pipe.phase = Phase::Prime;
            return Ok(false);
        }
        if major == 0x1a && op & 0x400 != 0 {
            state.pipe.phase = Phase::Trap;
            return Ok(false);
        }

        let slow = if branch(major) {
            state.control(op);
            true
        } else if major == 10 {
            state.pipe.operand = program_read(program, bus, state.pc);
            true
        } else if matches!(major, 2 | 3 | 8..=13 | 15) {
            self.mov(op)?
        } else if major == 0x1a {
            state.predicate = Some(state.arithmetic.condition(op, true));
            false
        } else if matches!(major, 0x12 | 0x13) {
            state.arithmetic.special(op);
            false
        } else {
            self.parallel(op, program, bus)
        };
        let state = &mut self.state;
        if slow || (state.pipe.filling && state.pipe.tail()) {
            state.pipe.phase = Phase::Finish;
            Ok(false)
        } else {
            state.pipe.retire();
            state.fetch(program, bus);
            Ok(true)
        }
    }

    fn mov(&mut self, op: u16) -> Result<bool, Fault> {
        let reg = register(op);
        match op >> 11 {
            2 | 3 => {
                let index = usize::from(((op >> 9) & 7) ^ 4);
                let short = op & 511;
                self.state.pointers[index] = if matches!(index, 4 | 5) {
                    extend(short, 9)
                } else {
                    short
                };
                return Ok(false);
            }
            8 => {
                let word = self.register(reg);
                self.state
                    .arithmetic
                    .transfer(usize::from(op & 0x400 == 0), true, word);
            }
            9 | 11 => {
                let word = self
                    .state
                    .arithmetic
                    .extract(usize::from((op >> 12) & 1), true);
                self.assign(reg, word)?;
            }
            13 | 15 => {
                if op >> 11 == 13 {
                    self.state.pipe.swap = self.register(reg);
                }
                let word = self.load(op);
                self.assign(reg, word)?;
            }
            _ => {} // Register stores drive RAM on the second cycle.
        }
        Ok(true)
    }

    fn parallel(&mut self, op: u16, program: &Program, bus: &mut impl Bus) -> bool {
        let major = op >> 11;
        let high = op & 16 != 0;
        let other = usize::from(op & 0x400 == 0);
        let table = table_load(major);
        let exchange = matches!(major, 5 | 0x15 | 0x1d);
        let dau = &mut self.state.arithmetic;
        // Capture every bus source before any destination changes.
        let source = match major {
            4 | 0x1c => dau.extract(usize::from(major == 4), high),
            5 => dau.extract(other, high),
            0x19 | 0x1b => dau.extract(usize::from(major == 0x1b), true),
            _ => dau.y_part(high || major == 0x1d),
        };
        if exchange || matches!(major, 4 | 0x14 | 0x1c) {
            self.state.pipe.swap = source;
        }
        if matches!(major, 4 | 0x1c) {
            return true;
        }
        dau.parallel(op);
        if matches!(major, 0x19 | 0x1b) {
            dau.set_y(true, source);
        } else if major != 0x14 {
            let word = self.load(op);
            let dau = &mut self.state.arithmetic;
            match major {
                5 | 7 => dau.transfer(other, high, word),
                0x16 => dau.x = word,
                0x15 | 0x17 => dau.set_y(high, word),
                0x1d | 0x1f => dau.set_y(true, word),
                _ => {}
            }
        }
        if table && self.state.pipe.overlap() {
            self.state.latch_x(op);
            return false;
        }
        if table || major == 0x1d {
            self.state.pipe.operand = program_read(program, bus, self.state.pt);
            return true;
        }
        exchange || major == 0x14
    }

    fn finish(&mut self) -> Result<(), Fault> {
        let op = self.state.pipe.instruction;
        let major = op >> 11;
        let word = self.state.pipe.swap;
        match major {
            4 | 0x1c => {
                self.store(op, false, word);
                self.state.arithmetic.parallel(op);
            }
            5 | 13 | 0x15 | 0x1d => self.store(op, true, word),
            10 => {
                self.state.set_pc(page_add(self.state.pc, 1));
                self.assign(register(op), self.state.pipe.operand)?;
            }
            12 => {
                let value = self.register(register(op));
                self.store(op, false, value);
            }
            0x14 => self.store(op, false, word),
            _ => {}
        }
        if table_load(major) || major == 0x1d {
            self.state.latch_x(op);
        }
        Ok(())
    }
}

/// Trial only: cycles per program address, written to `DSP_HIST`.
#[allow(clippy::pedantic)]
fn trial(pc: u16, servicing: bool) {
    extern crate std;
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::io::Write;
    static HIST: [AtomicU64; 0x2_0000] = [const { AtomicU64::new(0) }; 0x2_0000];
    static TOTAL: AtomicU64 = AtomicU64::new(0);
    HIST[usize::from(pc) | usize::from(servicing) << 16].fetch_add(1, Relaxed);
    if (TOTAL.fetch_add(1, Relaxed) + 1) % 25_000_000 == 0 {
        if let Some(path) = std::env::var_os("DSP_HIST") {
            let mut out = std::string::String::new();
            for (pc, n) in HIST.iter().enumerate() {
                let n = n.load(Relaxed);
                if n != 0 {
                    out += &std::format!("{pc:x} {n}\n");
                }
            }
            let _ = std::fs::File::create(path).map(|mut f| f.write_all(out.as_bytes()));
        }
    }
}
