// SPDX-License-Identifier: MPL-2.0
//! Fetch, operand load, compute and write-back on the same X25M clock.
//! Stage ordering follows crate notes 8–10 (silicon hazards tracked in U-1052).

use crate::alu::{self, Arithmetic, sample_word};
use crate::state::{ADDRESS_MASK, Cruncher, Destination, LoadPhase, NO_ADDRESS, OperandLoader};
use crate::{Dspp, DsppObserver};

const CONTROL: u16 = 0x8000;

impl Dspp {
    pub(crate) fn issue<O: DsppObserver>(&mut self, observer: &mut O) -> Option<u16> {
        let interrupt = self.commit_write(observer);
        self.advance_compute();
        self.launch_compute();
        match self.state.pipeline.loader.phase {
            LoadPhase::Idle if !self.state.pipeline.sleeping => self.fetch_instruction(observer),
            LoadPhase::Operands => self.load_operand(observer),
            LoadPhase::MoveAddress => self.resolve_move_destination(observer),
            LoadPhase::MoveWait => self.begin_move(self.state.pipeline.loader.instruction),
            LoadPhase::BranchWait if self.state.pipeline.cruncher.left == 0 => {
                let word = self.state.pipeline.loader.instruction;
                self.state.pipeline.loader = OperandLoader::power_on();
                self.branch_or_bac(word, observer);
            }
            _ => {}
        }
        self.launch_compute();
        interrupt
    }

    fn commit_write<O: DsppObserver>(&mut self, observer: &mut O) -> Option<u16> {
        if self.state.pipeline.loader.phase == LoadPhase::MoveWrite {
            let loader = self.state.pipeline.loader;
            self.state.pipeline.loader = OperandLoader::power_on();
            return self.observed_write(loader.destination, loader.move_value, observer);
        }
        let pipeline = &mut self.state.pipeline;
        let destination = pipeline.writeback;
        if destination.address == NO_ADDRESS {
            return None;
        }
        pipeline.writeback = Destination::NONE;
        let value = core::mem::take(&mut pipeline.writeback_value);
        self.observed_write(destination, value, observer)
    }

    fn observed_fetch<O: DsppObserver>(&self, address: u16, observer: &mut O) -> u16 {
        let word = self.fetch_n(address);
        if O::ENABLED {
            observer.program_read(address, word);
        }
        word
    }

    fn observed_read<O: DsppObserver>(&mut self, address: u16, observer: &mut O) -> u16 {
        let word = self.read_data(address);
        if O::ENABLED {
            observer.data_read(address, word);
        }
        word
    }

    fn observed_write<O: DsppObserver>(
        &mut self,
        destination: Destination,
        value: u16,
        observer: &mut O,
    ) -> Option<u16> {
        let interrupt = self.write_data(destination, value);
        if O::ENABLED {
            observer.data_write(destination.address, value);
        }
        interrupt
    }

    fn advance_compute(&mut self) {
        let pipeline = &mut self.state.pipeline;
        let cruncher = &mut pipeline.cruncher;
        if cruncher.left > 1 {
            cruncher.left -= 1;
            return;
        }
        if cruncher.left == 0
            || (cruncher.destination.address != NO_ADDRESS
                && pipeline.writeback.address != NO_ADDRESS)
        {
            return;
        }
        pipeline.acc = cruncher.result;
        pipeline.flags = cruncher.flags;
        if cruncher.destination.address != NO_ADDRESS {
            pipeline.writeback = cruncher.destination;
            pipeline.writeback_value = sample_word(cruncher.result);
        }
        *cruncher = Cruncher::power_on();
    }

    fn launch_compute(&mut self) {
        let p = &mut self.state.pipeline;
        if p.loader.phase == LoadPhase::Ready && p.cruncher.left == 0 {
            let arithmetic = Arithmetic(p.loader.instruction);
            let (result, flags) = arithmetic.compute(p.acc, p.flags, p.operands);
            p.cruncher = Cruncher {
                left: arithmetic.timing(),
                result,
                flags,
                destination: p.loader.destination,
            };
            p.loader = OperandLoader::power_on();
        }
    }

    fn fetch_instruction<O: DsppObserver>(&mut self, observer: &mut O) {
        let slot = self.state.pipeline.delay;
        self.state.pipeline.delay = NO_ADDRESS;
        let in_slot = slot != NO_ADDRESS;
        let word = if in_slot {
            self.state.pipeline.nr
        } else {
            self.fetch_word(observer)
        };
        let opcode = word >> 10;
        let super_special = (word >> 7) & 7;
        if in_slot && opcode != 0x23 && (opcode != 0x20 || !matches!(super_special, 0 | 2..=5)) {
            return;
        }
        if O::ENABLED {
            let pipeline = &self.state.pipeline;
            let pc = if in_slot {
                slot
            } else {
                pipeline.pc.wrapping_sub(1) & ADDRESS_MASK
            };
            observer.instruction(pc, word, in_slot, pipeline.subr);
        }
        match opcode {
            0..=0x1f => self.begin_arithmetic(word),
            0x20 => self.super_special(word, super_special, observer),
            0x21 => self.take_branch(word & ADDRESS_MASK, observer),
            0x22 => {
                self.state.pipeline.subr = self.state.pipeline.pc;
                self.take_branch(word & ADDRESS_MASK, observer);
            }
            0x23 if in_slot => self.take_branch(word & ADDRESS_MASK, observer),
            0x24 | 0x26 | 0x27 => self.begin_move(word),
            0x28..=0x3f => self.branch_or_bac(word, observer),
            _ => {}
        }
    }

    fn super_special<O: DsppObserver>(&mut self, word: u16, opcode: u16, observer: &mut O) {
        let low = word.to_le_bytes()[0];
        match opcode {
            1 => self.branch_or_bac(word, observer),
            2 => self.state.pipeline.rbase = low & 0x3f,
            3 => self.state.pipeline.rmap = low & 7,
            4 => self.take_branch(self.state.pipeline.subr, observer),
            5 => self.state.pipeline.op_mask = low & 31,
            7 => self.state.pipeline.sleeping = true,
            _ => {}
        }
    }

    fn branch_or_bac<O: DsppObserver>(&mut self, word: u16, observer: &mut O) {
        let p = &mut self.state.pipeline;
        if p.cruncher.left != 0 {
            p.loader.phase = LoadPhase::BranchWait;
            p.loader.instruction = word;
        } else if word & 0xe000 == CONTROL {
            // Callers only pass BAC (0x80xx) or conditional branch (0xAxxx..=0xFxxx) words.
            let target = sample_word(p.acc) & ADDRESS_MASK;
            self.take_branch(target, observer);
        } else if alu::branch(word, p.flags) {
            self.take_branch(word & ADDRESS_MASK, observer);
        }
    }

    fn take_branch<O: DsppObserver>(&mut self, target: u16, observer: &mut O) {
        let next = self.state.pipeline.pc;
        let prefetched = self.observed_fetch(next, observer);
        let p = &mut self.state.pipeline;
        p.delay = next;
        p.nr = prefetched;
        p.pc = target;
    }

    fn fetch_word<O: DsppObserver>(&mut self, observer: &mut O) -> u16 {
        let pc = self.state.pipeline.pc;
        let word = self.observed_fetch(pc, observer);
        let p = &mut self.state.pipeline;
        p.pc = (pc + 1) & ADDRESS_MASK;
        p.nr = word;
        word
    }

    fn begin_arithmetic(&mut self, word: u16) {
        let p = &mut self.state.pipeline;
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

    fn begin_move(&mut self, word: u16) {
        if self.state.pipeline.writes_full() {
            let loader = &mut self.state.pipeline.loader;
            loader.phase = LoadPhase::MoveWait;
            loader.instruction = word;
            return;
        }
        let destination = if word >> 10 == 0x24 {
            Destination {
                address: self.register_address(word & 15),
                indirect: word & 16 != 0,
            }
        } else {
            Destination {
                address: word & ADDRESS_MASK,
                indirect: word >> 10 == 0x27,
            }
        };
        let loader = &mut self.state.pipeline.loader;
        loader.phase = LoadPhase::Operands;
        loader.instruction = word;
        loader.left = 1;
        loader.destination = destination;
    }

    fn resolve_move_destination<O: DsppObserver>(&mut self, observer: &mut O) {
        let address = self.state.pipeline.loader.destination.address;
        let pointer = self.observed_read(address, observer) & ADDRESS_MASK;
        let loader = &mut self.state.pipeline.loader;
        loader.destination.address = pointer;
        loader.phase = LoadPhase::MoveWrite;
    }

    fn load_operand<O: DsppObserver>(&mut self, observer: &mut O) {
        let loader = &mut self.state.pipeline.loader;
        if loader.pointer.address != NO_ADDRESS {
            let destination = core::mem::replace(&mut loader.pointer, Destination::NONE);
            let writeback = core::mem::take(&mut loader.pointer_writeback);
            self.consume_address(destination, writeback, observer);
        } else if loader.packed_left != 0 {
            loader.packed_left -= 1;
            let (word, entry) = (loader.packed, loader.packed_left);
            self.load_register(word, entry, observer);
        } else {
            let word = self.fetch_word(observer);
            self.decode_operand(word, observer);
        }
    }

    fn decode_operand<O: DsppObserver>(&mut self, word: u16, observer: &mut O) {
        match word >> 13 {
            0..=3 => self.load_packed(word, 2, observer),
            4 => self.load_address(
                Destination {
                    address: word & ADDRESS_MASK,
                    indirect: word & 0x0400 != 0,
                },
                word & 0x0800 != 0,
                observer,
            ),
            5 => self.load_packed(word, u8::from(word & 0x0400 != 0), observer),
            _ => {
                let value = if word & 0x2000 != 0 {
                    word << 3
                } else if word & 0x1000 != 0 {
                    word | 0xe000
                } else {
                    word & 0x1fff
                };
                self.consume_operand(value, Destination::NONE, false);
            }
        }
    }

    fn load_packed<O: DsppObserver>(&mut self, word: u16, entry: u8, observer: &mut O) {
        if entry != 0 {
            let loader = &mut self.state.pipeline.loader;
            loader.packed = word;
            loader.packed_left = entry;
        }
        self.load_register(word, entry, observer);
    }

    fn load_register<O: DsppObserver>(&mut self, word: u16, entry: u8, observer: &mut O) {
        let register = word >> (entry * 5);
        let flag = word >> 13 == 5 && word & (0x0800 << entry) != 0;
        self.load_address(
            Destination {
                address: self.register_address(register & 15),
                indirect: register & 16 != 0,
            },
            flag,
            observer,
        );
    }

    fn register_address(&self, reg: u16) -> u16 {
        let (base, map) = self.state.pipeline.register_mapping();
        let base = u16::from(base);
        let x = (reg >> 2) & 1;
        let y = (reg >> 3) & 1;
        let twiddle = match map {
            4 => y,
            5 => y ^ 1,
            6 => x & y,
            7 => x | y,
            _ => x,
        };
        (y << 9) | (twiddle << 8) | ((base & 0x3e) << 2) | ((x ^ (base & 1)) << 2) | (reg & 3)
    }

    fn load_address<O: DsppObserver>(
        &mut self,
        mut destination: Destination,
        writeback: bool,
        observer: &mut O,
    ) {
        if destination.indirect {
            destination.address = self.observed_read(destination.address, observer) & ADDRESS_MASK;
            let loader = &mut self.state.pipeline.loader;
            loader.pointer = destination;
            loader.pointer_writeback = writeback;
        } else {
            self.consume_address(destination, writeback, observer);
        }
    }

    fn consume_address<O: DsppObserver>(
        &mut self,
        destination: Destination,
        writeback: bool,
        observer: &mut O,
    ) {
        let loader = &self.state.pipeline.loader;
        let dest_only =
            loader.instruction & CONTROL == 0 && loader.requests == 0 && loader.left == 1;
        let value = if dest_only {
            0
        } else {
            self.observed_read(destination.address, observer)
        };
        self.consume_operand(value, destination, writeback);
    }

    fn consume_operand(&mut self, value: u16, address: Destination, writeback: bool) {
        let p = &mut self.state.pipeline;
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
                p.operands[usize::from(request)] = value;
                loader.requests &= !(1 << request);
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
