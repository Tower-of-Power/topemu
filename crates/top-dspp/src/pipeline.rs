// SPDX-License-Identifier: MPL-2.0
//! Fetch, operand load, compute and write-back on the same X25M clock.
//! Stage ordering follows crate notes 8–10 (silicon hazards tracked in U-1052).

#![allow(
    clippy::inline_always,
    reason = "the pipeline stays in registers only while its stages are one function"
)]

use crate::alu::{self, Arithmetic, sample_word};
use crate::state::{
    ADDRESS_MASK, Cruncher, Destination, LoadPhase, NO_ADDRESS, OperandLoader, PipelineState,
};
use crate::{Dspp, DsppObserver};

const CONTROL: u16 = 0x8000;

/// Clock ticks of the current run. The counters that the program can read lag
/// behind the pipeline until they are settled.
struct Clock {
    /// Ticks begun and not yet added to the noise and frame counters.
    owed: u32,
}

impl Dspp {
    /// Issues up to `ticks` ticks of a running program. Stops after a tick
    /// that raises [`Self::stop`] or leaves the program asleep with nothing in
    /// flight. Returns the ticks taken, which the noise and frame counters
    /// include. The caller handles frame edges and FIFO promotions.
    ///
    /// The pipeline and its operands are held in locals for the whole run.
    pub(crate) fn issue<O: DsppObserver>(&mut self, ticks: u32, observer: &mut O) -> u32 {
        let mut p = self.state.pipeline;
        // Apart from `p`: the only part with a computed index.
        let mut operands = p.operands;
        let mut clock = Clock { owed: 0 };
        let mut left = ticks;
        while left != 0 {
            left -= 1;
            clock.owed += 1;
            self.commit_write(&mut p, observer);
            Self::advance_compute(&mut p);
            // Ready is left over only behind a busy cruncher.
            if p.loader.phase == LoadPhase::Ready {
                Self::launch_compute(&mut p, operands);
            }
            match p.loader.phase {
                LoadPhase::Idle if !p.sleeping => self.fetch_instruction(&mut p, observer),
                LoadPhase::Operands => {
                    self.load_operand(&mut p, &mut operands, &mut clock, observer);
                }
                LoadPhase::MoveAddress => {
                    self.resolve_move_destination(&mut p, &mut clock, observer);
                }
                LoadPhase::MoveWait => {
                    let word = p.loader.instruction;
                    Self::begin_move(&mut p, word);
                }
                LoadPhase::BranchWait if p.cruncher.left == 0 => {
                    let word = p.loader.instruction;
                    p.loader = OperandLoader::power_on();
                    self.branch_or_bac(&mut p, word, observer);
                }
                _ => {}
            }
            if p.loader.phase == LoadPhase::Ready {
                Self::launch_compute(&mut p, operands);
            }
            if self.stop || (p.sleeping && p.at_rest()) {
                break;
            }
        }
        p.operands = operands;
        self.state.pipeline = p;
        self.settle(&mut clock);
        ticks - left
    }

    fn settle(&mut self, clock: &mut Clock) {
        self.advance_clock(core::mem::take(&mut clock.owed));
    }

    #[inline(always)]
    fn commit_write<O: DsppObserver>(&mut self, p: &mut PipelineState, observer: &mut O) {
        if p.loader.phase == LoadPhase::MoveWrite {
            let (destination, value) = (p.loader.destination, p.loader.move_value);
            p.loader = OperandLoader::power_on();
            self.observed_write(destination, value, observer);
        } else if p.writeback.address != NO_ADDRESS {
            let destination = core::mem::replace(&mut p.writeback, Destination::NONE);
            let value = core::mem::take(&mut p.writeback_value);
            self.observed_write(destination, value, observer);
        }
    }

    #[inline(always)]
    fn observed_fetch<O: DsppObserver>(&self, address: u16, observer: &mut O) -> u16 {
        let word = self.fetch_n(address);
        if O::ENABLED {
            observer.program_read(address, word);
        }
        word
    }

    #[inline(always)]
    fn observed_read<O: DsppObserver>(
        &mut self,
        p: &PipelineState,
        address: u16,
        clock: &mut Clock,
        observer: &mut O,
    ) -> u16 {
        let word = if let 0x100..=0x2ff = address {
            self.fetch_i(address)
        } else {
            self.read_window(p.pc, address, clock)
        };
        if O::ENABLED {
            observer.data_read(address, word);
        }
        word
    }

    /// A read outside I-memory. The control words need the state that a run
    /// keeps in locals.
    #[inline(never)]
    fn read_window(&mut self, pc: u16, address: u16, clock: &mut Clock) -> u16 {
        if let 0xea..=0xef = address {
            self.state.pipeline.pc = pc;
            self.settle(clock);
        }
        self.read_data(address)
    }

    #[inline(always)]
    fn observed_write<O: DsppObserver>(
        &mut self,
        destination: Destination,
        value: u16,
        observer: &mut O,
    ) {
        if let 0x100..=0x2ff = destination.address {
            self.store_i(destination.address, value);
        } else {
            self.write_data(destination, value);
        }
        if O::ENABLED {
            observer.data_write(destination.address, value);
        }
    }

    #[inline(always)]
    fn advance_compute(p: &mut PipelineState) {
        let cruncher = &mut p.cruncher;
        if cruncher.left > 1 {
            cruncher.left -= 1;
            return;
        }
        if cruncher.left == 0
            || (cruncher.destination.address != NO_ADDRESS && p.writeback.address != NO_ADDRESS)
        {
            return;
        }
        p.acc = cruncher.result;
        p.flags = cruncher.flags;
        if cruncher.destination.address != NO_ADDRESS {
            p.writeback = cruncher.destination;
            p.writeback_value = sample_word(cruncher.result);
        }
        *cruncher = Cruncher::power_on();
    }

    /// Starts the loaded operation, if the cruncher is free.
    #[inline]
    fn launch_compute(p: &mut PipelineState, operands: [u16; 5]) {
        if p.cruncher.left != 0 {
            return;
        }
        let arithmetic = Arithmetic(p.loader.instruction);
        let (result, flags) = arithmetic.compute(p.acc, p.flags, operands);
        p.cruncher = Cruncher {
            left: arithmetic.timing(),
            result,
            flags,
            destination: p.loader.destination,
        };
        p.loader = OperandLoader::power_on();
    }

    #[inline(always)]
    fn fetch_instruction<O: DsppObserver>(&mut self, p: &mut PipelineState, observer: &mut O) {
        let slot = core::mem::replace(&mut p.delay, NO_ADDRESS);
        let in_slot = slot != NO_ADDRESS;
        let word = if in_slot {
            p.nr
        } else {
            self.fetch_word(p, observer)
        };
        let opcode = word >> 10;
        let super_special = (word >> 7) & 7;
        if in_slot && opcode != 0x23 && (opcode != 0x20 || !matches!(super_special, 0 | 2..=5)) {
            return;
        }
        if O::ENABLED {
            let pc = if in_slot {
                slot
            } else {
                p.pc.wrapping_sub(1) & ADDRESS_MASK
            };
            observer.instruction(pc, word, in_slot, p.subr);
        }
        match opcode {
            0..=0x1f => Self::begin_arithmetic(p, word),
            0x20 => self.super_special(p, word, super_special, observer),
            0x21 => self.take_branch(p, word & ADDRESS_MASK, observer),
            0x22 => {
                p.subr = p.pc;
                self.take_branch(p, word & ADDRESS_MASK, observer);
            }
            0x23 if in_slot => self.take_branch(p, word & ADDRESS_MASK, observer),
            0x24 | 0x26 | 0x27 => Self::begin_move(p, word),
            0x28..=0x3f => self.branch_or_bac(p, word, observer),
            _ => {}
        }
    }

    fn super_special<O: DsppObserver>(
        &mut self,
        p: &mut PipelineState,
        word: u16,
        opcode: u16,
        observer: &mut O,
    ) {
        let low = word.to_le_bytes()[0];
        match opcode {
            1 => self.branch_or_bac(p, word, observer),
            2 => p.rbase = low & 0x3f,
            3 => p.rmap = low & 7,
            4 => {
                let target = p.subr;
                self.take_branch(p, target, observer);
            }
            5 => p.op_mask = low & 31,
            7 => p.sleeping = true,
            _ => {}
        }
    }

    #[inline]
    fn branch_or_bac<O: DsppObserver>(
        &mut self,
        p: &mut PipelineState,
        word: u16,
        observer: &mut O,
    ) {
        if p.cruncher.left != 0 {
            p.loader.phase = LoadPhase::BranchWait;
            p.loader.instruction = word;
        } else if word & 0xe000 == CONTROL {
            // Callers only pass BAC (0x80xx) or conditional branch (0xAxxx..=0xFxxx) words.
            let target = sample_word(p.acc) & ADDRESS_MASK;
            self.take_branch(p, target, observer);
        } else if alu::branch(word, p.flags) {
            self.take_branch(p, word & ADDRESS_MASK, observer);
        }
    }

    #[inline]
    fn take_branch<O: DsppObserver>(
        &mut self,
        p: &mut PipelineState,
        target: u16,
        observer: &mut O,
    ) {
        p.delay = p.pc;
        p.nr = self.observed_fetch(p.pc, observer);
        p.pc = target;
    }

    #[inline(always)]
    fn fetch_word<O: DsppObserver>(&mut self, p: &mut PipelineState, observer: &mut O) -> u16 {
        let word = self.observed_fetch(p.pc, observer);
        p.pc = (p.pc + 1) & ADDRESS_MASK;
        p.nr = word;
        word
    }

    #[inline(always)]
    fn begin_arithmetic(p: &mut PipelineState, word: u16) {
        let (requests, count) = Arithmetic(word).requests(p.op_mask);
        p.loader.phase = if count == 0 {
            LoadPhase::Ready
        } else {
            LoadPhase::Operands
        };
        p.loader.instruction = word;
        p.loader.left = count;
        p.loader.requests = requests;
    }

    #[inline(always)]
    fn begin_move(p: &mut PipelineState, word: u16) {
        if p.writes_full() {
            let loader = &mut p.loader;
            loader.phase = LoadPhase::MoveWait;
            loader.instruction = word;
            return;
        }
        let destination = if word >> 10 == 0x24 {
            Destination {
                address: Self::register_address(p, word & 15),
                indirect: word & 16 != 0,
            }
        } else {
            Destination {
                address: word & ADDRESS_MASK,
                indirect: word >> 10 == 0x27,
            }
        };
        let loader = &mut p.loader;
        loader.phase = LoadPhase::Operands;
        loader.instruction = word;
        loader.left = 1;
        loader.destination = destination;
    }

    #[inline(always)]
    fn resolve_move_destination<O: DsppObserver>(
        &mut self,
        p: &mut PipelineState,
        clock: &mut Clock,
        observer: &mut O,
    ) {
        let address = p.loader.destination.address;
        let pointer = self.observed_read(p, address, clock, observer) & ADDRESS_MASK;
        let loader = &mut p.loader;
        loader.destination.address = pointer;
        loader.phase = LoadPhase::MoveWrite;
    }

    #[inline(always)]
    fn load_operand<O: DsppObserver>(
        &mut self,
        p: &mut PipelineState,
        operands: &mut [u16; 5],
        clock: &mut Clock,
        observer: &mut O,
    ) {
        let (address, writeback) = if p.loader.pointer.address == NO_ADDRESS {
            let (address, writeback) = if p.loader.packed_left != 0 {
                p.loader.packed_left -= 1;
                Self::packed_operand(p, p.loader.packed, p.loader.packed_left)
            } else {
                let word = self.fetch_word(p, observer);
                match word >> 13 {
                    0..=3 => Self::first_packed_operand(p, word, 2),
                    4 => (
                        Destination {
                            address: word & ADDRESS_MASK,
                            indirect: word & 0x0400 != 0,
                        },
                        word & 0x0800 != 0,
                    ),
                    5 => Self::first_packed_operand(p, word, u8::from(word & 0x0400 != 0)),
                    _ => {
                        let value = if word & 0x2000 != 0 {
                            word << 3
                        } else if word & 0x1000 != 0 {
                            word | 0xe000
                        } else {
                            word & 0x1fff
                        };
                        Self::consume_operand(p, operands, value, Destination::NONE, false);
                        return;
                    }
                }
            };
            if address.indirect {
                let pointer = self.observed_read(p, address.address, clock, observer);
                p.loader.pointer = Destination {
                    address: pointer & ADDRESS_MASK,
                    indirect: true,
                };
                p.loader.pointer_writeback = writeback;
                return;
            }
            (address, writeback)
        } else {
            // The second tick of an indirect operand.
            let address = core::mem::replace(&mut p.loader.pointer, Destination::NONE);
            (address, core::mem::take(&mut p.loader.pointer_writeback))
        };
        let loader = &p.loader;
        let destination_only =
            loader.instruction & CONTROL == 0 && loader.requests == 0 && loader.left == 1;
        let value = if destination_only {
            0
        } else {
            self.observed_read(p, address.address, clock, observer)
        };
        Self::consume_operand(p, operands, value, address, writeback);
    }

    #[inline(always)]
    fn first_packed_operand(p: &mut PipelineState, word: u16, entry: u8) -> (Destination, bool) {
        if entry != 0 {
            p.loader.packed = word;
            p.loader.packed_left = entry;
        }
        Self::packed_operand(p, word, entry)
    }

    #[inline(always)]
    fn packed_operand(p: &PipelineState, word: u16, entry: u8) -> (Destination, bool) {
        let register = word >> (entry * 5);
        let writeback = word >> 13 == 5 && word & (0x0800 << entry) != 0;
        let address = Destination {
            address: Self::register_address(p, register & 15),
            indirect: register & 16 != 0,
        };
        (address, writeback)
    }

    #[inline(always)]
    fn register_address(p: &PipelineState, reg: u16) -> u16 {
        let base = u16::from(p.rbase);
        let fixed = REGISTERS[usize::from(p.rmap & 7)][usize::from(reg & 15)];
        (fixed ^ ((base & 1) << 2)) | ((base & 0x3e) << 2)
    }

    #[inline(always)]
    fn consume_operand(
        p: &mut PipelineState,
        operands: &mut [u16; 5],
        value: u16,
        address: Destination,
        writeback: bool,
    ) {
        let loader = &mut p.loader;
        loader.left -= 1;
        if loader.instruction & CONTROL != 0 {
            loader.move_value = value;
            loader.phase = if loader.destination.indirect {
                LoadPhase::MoveAddress
            } else {
                LoadPhase::MoveWrite
            };
        } else {
            if loader.requests != 0 {
                let request = loader.requests.trailing_zeros().to_le_bytes()[0];
                operands[usize::from(request)] = value;
                loader.requests &= loader.requests - 1;
                if writeback {
                    loader.destination = address;
                }
            } else if loader.left == 0 && address.address != NO_ADDRESS {
                loader.destination = address;
            }
            if loader.left == 0 {
                loader.phase = LoadPhase::Ready;
            }
        }
        if loader.left == 0 {
            loader.packed = 0;
            loader.packed_left = 0;
        }
    }
}

/// The I-memory address of each register under each `RMAP`, for `RBASE` zero.
const REGISTERS: [[u16; 16]; 8] = {
    let mut table = [[0; 16]; 8];
    let mut map = 0;
    while map < 8 {
        let mut reg = 0u16;
        let mut entry = 0;
        while entry < 16 {
            let x = (reg >> 2) & 1;
            let y = (reg >> 3) & 1;
            let twiddle = match map {
                4 => y,
                5 => y ^ 1,
                6 => x & y,
                7 => x | y,
                _ => x,
            };
            table[map][entry] = (y << 9) | (twiddle << 8) | (x << 2) | (reg & 3);
            reg += 1;
            entry += 1;
        }
        map += 1;
    }
    table
};
