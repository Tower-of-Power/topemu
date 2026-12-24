// SPDX-License-Identifier: MPL-2.0
//! Inspection without side effects, debugger events and stops.
//!
//! # Events
//!
//! The 8048 is master [`CPU`]. Every event is dated at the start of the
//! machine cycle that makes it:
//!
//! - `InsnEnd` at a cycle that starts an instruction or an interrupt entry:
//!   what came before has finished.
//! - `Insn` right after it, unless the cycle starts an interrupt entry. The
//!   instruction has not run yet, and a stop leaves it so.
//! - `After` for each access of the cycle to a [`Space`]. A stop comes at the end of the
//!   cycle, because a cut is a whole number of machine cycles. There is no
//!   event before an access.
//!
//! The address of an access has its [`Space`] in bits 16 and up
//! ([`access_address`]). An event is what the processor did, not its effect:
//! a write that the video chip ignores, to a locked or a read-only register,
//! is an access like any other, and a read has the byte the processor got,
//! whoever else drove the bus.
//!
//! These make no event: instruction fetches (reads of program memory as data
//! do), the joystick and keyboard inputs, the data bytes of a cartridge and
//! writes to its bank latch, and the port 2 lines during an expander transfer.
//!
//! The processor does not show its internal RAM
//! on any bus, so the board compares the RAM around each cycle: a write that
//! leaves the byte as it was makes no event, and reads make none.

use alloc::vec::Vec;

use top_bus::{CycleKind, Observer, ProbeEvent, Size, av::Retain};
use top_core::{
    Exec, Execution, Inspect, Rewind, RuleMatch, RunFault,
    run::{Pass, StopPlan},
};
use top_mcs48::Instruction;
use top_odyssey2::CARTRIDGE_BASE;
use top_time::Time;

use crate::{
    Machine, Odyssey2, Sink,
    machine::INTERNAL_RAM_LEN,
    output::Batches,
    run::{Discard, valid_cut},
};

/// The only master of the board.
pub const CPU: u8 = 0;

/// Storage that an access can reach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Space {
    /// Program memory, 12 bits: the firmware and the cartridge window.
    Program = 0,
    /// RAM inside the processor, 64 bytes.
    Internal = 1,
    /// RAM outside it, 128 bytes.
    External = 2,
    /// Registers of the video chip, 8 bits.
    Video = 3,
    /// Output latches of ports 1 and 2, at addresses 1 and 2. Address 0 has
    /// the number of the cartridge bank that the program sees; a cycle that
    /// changes it makes a write.
    Port = 4,
    /// The three-bit stack pointer, at address 0. A cycle that moves it makes
    /// a write.
    Stack = 5,
}

impl Space {
    pub const ALL: [Self; 6] = [
        Self::Program,
        Self::Internal,
        Self::External,
        Self::Video,
        Self::Port,
        Self::Stack,
    ];

    /// Number of addresses.
    #[must_use]
    pub const fn addresses(self) -> u16 {
        match self {
            Self::Program => 0x1000,
            Self::Internal => INTERNAL_RAM_LEN as u16,
            Self::External => 0x80,
            Self::Video => 0x100,
            Self::Port => 3,
            Self::Stack => 1,
        }
    }
}

/// The address of an access as an event carries it.
#[must_use]
pub const fn access_address(space: Space, address: u16) -> u32 {
    ((space as u32) << 16) | address as u32
}

/// One access of the processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Access {
    pub space: Space,
    pub address: u16,
    pub data: u8,
    pub write: bool,
}

/// Accesses that reach the board in one machine cycle: a `MOVX` can reach
/// both the RAM and the video chip.
const CYCLE_ACCESSES: usize = 4;

/// Passes the output on and keeps the accesses of one cycle.
struct Watched<'a, S: ?Sized> {
    sink: &'a mut S,
    accesses: [Option<Access>; CYCLE_ACCESSES],
}

impl<S: Sink + ?Sized> Sink for Watched<'_, S> {
    fn half_dot(&mut self, tick: u64, line: u16, half_dot: u16, colour: Option<u8>) {
        self.sink.half_dot(tick, line, half_dot, colour);
    }

    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        self.sink.frame(index, frame);
    }

    fn field(&mut self, tick: u64) {
        self.sink.field(tick);
    }

    fn access(&mut self, access: Access) {
        let free = self.accesses.iter_mut().find(|slot| slot.is_none());
        debug_assert!(free.is_some(), "more accesses than a cycle can make");
        if let Some(slot) = free {
            *slot = Some(access);
        }
    }
}

impl Machine {
    /// Whether the next cycle starts an instruction or an interrupt entry.
    #[must_use]
    pub const fn between_instructions(&self) -> bool {
        self.cpu.at_instruction_boundary()
    }

    /// Reads a byte without side effects. `None` past the end of the space.
    #[must_use]
    pub fn peek(&self, space: Space, address: u16) -> Option<u8> {
        if address >= space.addresses() {
            return None;
        }
        let low = address.to_le_bytes()[0];
        match space {
            Space::Program => Some(self.console.program_byte(address)),
            Space::Internal => self.ram(low),
            Space::External => self.console.ram.read(low),
            Space::Video => Some(self.console.video.peek(low)),
            Space::Port => match address {
                0 => Some(self.cartridge_bank()),
                1 => Some(self.console.port1),
                2 => Some(self.console.port2),
                _ => None,
            },
            Space::Stack => Some(self.cpu.registers().stack_pointer()),
        }
    }

    /// Position in the cartridge dump that answers at a program address, with
    /// the present bank. `None` for the firmware and where nothing answers.
    #[must_use]
    pub fn cartridge_offset(&self, address: u16) -> Option<usize> {
        if address < CARTRIDGE_BASE {
            return None;
        }
        self.console.cartridge_offset(address)
    }

    /// The instruction at a program address. `JMP` and `CALL` are read with
    /// the present memory bank.
    #[must_use]
    pub fn instruction_at(&self, address: u16) -> Instruction {
        let registers = self.cpu.registers();
        let mut instruction = Instruction {
            address,
            bytes: [self.console.program_byte(address), 0],
            upper_bank: registers.dbf && !registers.in_service,
        };
        let operand = (address & 0x0800) | (address.wrapping_add(1) & 0x07ff);
        instruction.bytes[1] = self.console.program_byte(operand);
        instruction
    }

    /// Tells the observer what is about to start. Returns whether it asked
    /// for a stop before that.
    fn probe_boundary<X: Exec>(&self, run: &mut Execution<'_, X>) -> bool {
        if !X::OBSERVED {
            return false;
        }
        if !self.between_instructions() {
            return false;
        }
        let at = self.now();
        run.probe(&ProbeEvent::InsnEnd { master: CPU, at });
        if !self.cpu.takes_interrupt() {
            run.probe(&ProbeEvent::Insn {
                master: CPU,
                pc: self.cpu.registers().pc.into(),
                at,
            });
        }
        if run.target() > at {
            return false;
        }
        // The pass that looks for hits at the cut finds these again.
        run.verify_cut(at);
        true
    }

    /// Runs one machine cycle and reports its accesses.
    fn probed_cycle<X: Exec>(&mut self, run: &mut Execution<'_, X>, sink: &mut impl Sink) {
        if !X::OBSERVED {
            self.cycle(sink);
            return;
        }
        let at = self.now();
        let entry = self.cpu.takes_interrupt();
        let before = self.cpu.registers().ram;
        let stack = self.cpu.registers().stack_pointer();
        let bank = self.cartridge_bank();
        let mut watched = Watched {
            sink,
            accesses: [None; CYCLE_ACCESSES],
        };
        self.cycle(&mut watched);
        let accesses = watched.accesses;
        let registers = self.cpu.registers();
        // The return address of an interrupt entry belongs to no instruction.
        let pc = (!entry).then(|| u32::from(registers.origin));
        let stores = (0u16..)
            .zip(before.iter().zip(&registers.ram))
            .filter(|(_, (old, new))| old != new)
            .map(|(address, (_, &data))| Access {
                space: Space::Internal,
                address,
                data,
                write: true,
            });
        let pointer = registers.stack_pointer();
        let moved = (pointer != stack).then_some(Access {
            space: Space::Stack,
            address: 0,
            data: pointer,
            write: true,
        });
        let shown = self.cartridge_bank();
        let switched = (shown != bank).then_some(Access {
            space: Space::Port,
            address: 0,
            data: shown,
            write: true,
        });
        let last = self.now() - 1;
        for access in stores
            .chain(moved)
            .chain(accesses.into_iter().flatten())
            .chain(switched)
        {
            let event = ProbeEvent::After {
                master: CPU,
                addr: access_address(access.space, access.address),
                size: Size::Byte,
                pc,
                data: access.data.into(),
                kind: if access.write {
                    CycleKind::Write
                } else {
                    CycleKind::Read
                },
                at,
            };
            run.probe_committed(&event, Some(last));
        }
    }

    /// Runs whole machine cycles to the target of the pass, or to a stop.
    pub(crate) fn advance<X: Exec>(&mut self, run: &mut Execution<'_, X>, sink: &mut impl Sink) {
        while self.now() < run.target() {
            if self.probe_boundary(run) {
                break;
            }
            run.count(|counters| {
                counters.masters[usize::from(CPU)].steps += 1;
                counters.masters[usize::from(CPU)].cycles += 1;
            });
            self.probed_cycle(run, sink);
        }
        self.finish_sound(sink);
    }
}

/// The board's part of the kernel's stoppable driver.
pub(crate) struct Stops<'a, S> {
    pub(crate) output: &'a mut S,
}

impl<O, R, S> StopPlan<Odyssey2, O, R> for Stops<'_, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = S::Mark;

    fn mark_output(&mut self) -> S::Mark {
        self.output.mark()
    }

    fn rewind_output(&mut self, mark: &S::Mark) {
        self.output.resume(*mark);
    }

    fn execute(
        &mut self,
        machine: &mut Machine,
        run: &mut Execution<'_, Inspect<O>>,
        _: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            machine.advance(run, &mut Discard);
        } else {
            let mut batches = Batches::new(self.output, machine.model());
            machine.advance(run, &mut batches);
            batches.finish();
        }
        Ok(())
    }

    fn equality_target(&self, machine: &Machine, cut: Time) -> Option<Time> {
        let next = Time::odyssey2(cut.edge + machine.timebase().machine_cycle());
        valid_cut(next).then_some(next)
    }
}
