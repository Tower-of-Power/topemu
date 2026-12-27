// SPDX-License-Identifier: MPL-2.0
//! CLKOUT sequencer. Every continuation runs after its transfer completes.
//! Delays are internal machine states, independent of bus width and READY.

mod context;
mod execute;
mod serial;
mod state;
pub use state::Scalars;
#[cfg(test)]
mod tests;

use crate::bus::{Request, Transfer};
use crate::decode::Instruction;
use crate::peripherals::Peripherals;
use crate::{Control, Cycle, Interrupt, Lines, Op, Reply, Width};
use context::{Context, Frame};
use execute::{Operand, Writeback};
use serial::Field;

/// Select silicon behaviour separately from the board's RESET strap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Config {
    /// Include the extra external MPY timing through revision B.
    pub through_revision_b: bool,
    /// Implement level 2 on parts with working overflow detection.
    pub overflow_interrupt: bool,
}

/// Programmer-visible CPU state. Workspace registers live in memory.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Registers {
    pub wp: u16,
    pub pc: u16,
    pub st: u16,
}

impl Registers {
    /// Address of a workspace word. The word following R15 is at WP + 32.
    #[must_use]
    pub fn workspace(self, index: u16) -> u16 {
        self.wp.wrapping_add(index.wrapping_mul(2))
    }
}

/// A completed instruction (outermost word for X) or interrupt entry.
/// A MID opcode completes as an interrupt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Boundary {
    Instruction(u16),
    Interrupt(Interrupt),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Run {
    Reset,
    Start(Option<Interrupt>),
    Idle,
    Delay(u16, Next),
    Transfer(Transfer, Next),
    End,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Next {
    Fetch(Writeback),
    Prefetched(Writeback),
    StoreSecond(u16, u16),
    Done,
    Immediate,
    Register,
    Indirect(Operand),
    Offset(Operand, u16),
    Index(Operand, u16),
    Pointer(Operand, u16),
    Increment(Operand, u16, u16),
    Address(Operand, u16),
    Source,
    Destination(u16, u16),
    Unary(u16),
    Execute,
    Nested(u16),
    ShiftCount,
    Shift(u16),
    LowWord(u16, u16, u16),
    Base(u16, u16),
    Bit(Field),
    Control,
    Vector(Context),
    NewWorkspace(Context),
    NewPc(Context, u16),
    Save(Frame, u16),
    RestoreStatus,
    RestorePc,
    RestoreWorkspace,
}

/// The complete chip, including any partially accepted word or CRU field.
/// A clone is an in-memory checkpoint. Keep the corresponding board state,
/// including its latched read response, with it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tms9995 {
    config: Config,
    regs: Registers,
    chip: Peripherals,
    run: Run,
    current: Boundary,
    instruction: Instruction,
    prefetched: Option<u16>,
    auto_wait: bool,
    nmi_during_mid: bool,
}

impl Tms9995 {
    /// Cold start in RESET. The first non-reset clock samples READY.
    #[must_use]
    pub fn power_on(config: Config) -> Self {
        Self {
            config,
            regs: Registers::default(),
            chip: Peripherals::new(),
            run: Run::Reset,
            current: Boundary::Interrupt(Interrupt::Reset),
            instruction: Instruction::new(0),
            prefetched: None,
            auto_wait: false,
            nmi_during_mid: false,
        }
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        self.regs
    }

    /// The word held for the next instruction, including during writeback.
    #[must_use]
    pub fn prefetched(&self) -> Option<u16> {
        self.prefetched
    }

    /// Side-effect-free internal read. External addresses return None.
    #[must_use]
    pub fn peek(&self, address: u16, width: Width) -> Option<u16> {
        self.chip.load(width.address(address), width)
    }

    /// Read one internal CRU bit at its pin address without running a cycle.
    #[must_use]
    pub fn peek_cru(&self, bit: u16) -> Option<bool> {
        let mut chip = self.chip;
        Peripherals::internal_bit(bit).then(|| chip.cru(bit, None))
    }

    /// FLAG0 occupies numeric bit 0, FLAG15 bit 15.
    #[must_use]
    pub fn flags(&self) -> u16 {
        self.chip.flags
    }

    #[must_use]
    pub fn mid(&self) -> bool {
        self.chip.mid
    }

    /// Pins for the coming clock with HOLD and RESET inactive. Instruction
    /// dispatch can begin a transfer without an intervening compute clock.
    /// Preview only that dispatch, without sampling a line or touching a bus.
    /// Interrupts waking IDLE begin with internal clocks.
    #[must_use]
    pub fn next_transfer(&self) -> Option<(crate::Access, crate::Phase)> {
        let run = if let Run::Start(irq) = self.run {
            let mut preview = self.clone();
            preview.dispatch(irq);
            preview.run
        } else {
            self.run
        };
        match run {
            Run::Transfer(t, _) => Some((t.access(), t.phase)),
            _ => None,
        }
    }

    /// The next clock starts a prefetched instruction with these pins.
    #[must_use]
    pub const fn starting_instruction(&self) -> bool {
        matches!(self.run, Run::Start(None))
    }

    #[must_use]
    pub const fn automatic_wait(&self) -> bool {
        self.auto_wait
    }

    fn dispatch(&mut self, irq: Option<Interrupt>) {
        if let Some(irq) = irq {
            self.interrupt(irq);
        } else {
            self.start();
        }
    }

    /// Advance exactly one CLKOUT. The callback runs once, even during
    /// idle and hold. Only [`crate::Phase::Start`] initiates a bus effect.
    /// On [`Cycle::Release`] the returned READY chooses automatic waits.
    /// During a transfer supply data on the accepting clock.
    pub fn clock(&mut self, lines: Lines, bus: impl FnOnce(Cycle) -> Reply) -> Option<Boundary> {
        if lines.control == Control::Reset {
            self.run = Run::Reset;
            self.prefetched = None;
            self.nmi_during_mid = false;
            self.chip.reset(lines);
            bus(Cycle::Reset);
            return None;
        }
        if self.run == Run::Reset {
            self.chip.reset(lines);
            self.auto_wait = bus(Cycle::Release).ready;
            self.run = Run::Start(Some(Interrupt::Reset));
            return None;
        }
        self.chip.sample(lines);
        if lines.control == Control::Hold && !matches!(self.run, Run::Transfer(t, _) if t.busy()) {
            bus(Cycle::Hold);
            return None;
        }
        match self.run {
            Run::Idle => {
                let Some(irq) = self.request(lines.nmi) else {
                    bus(Cycle::Idle);
                    return None;
                };
                self.interrupt(irq);
            }
            Run::Start(irq) => self.dispatch(irq),
            _ => {}
        }
        if self.current == Boundary::Interrupt(Interrupt::Mid) {
            // Latch the qualified request. A later release rearms the pin
            // but cannot turn an already serviced level into a new NMI.
            self.nmi_during_mid |= self.chip.nmi_requested(lines.nmi);
        }

        match self.run {
            Run::Delay(clocks, next) => {
                bus(Cycle::Compute);
                if clocks == 1 {
                    self.resume(next, 0);
                } else {
                    self.run = Run::Delay(clocks - 1, next);
                }
            }
            Run::Transfer(mut transfer, next) => {
                if let Some(value) = transfer.clock(&mut self.chip, self.auto_wait, bus) {
                    self.resume(next, value);
                } else {
                    self.run = Run::Transfer(transfer, next);
                }
            }
            _ => unreachable!(),
        }
        if self.run == Run::End {
            self.retire(lines.nmi);
            Some(self.current)
        } else {
            None
        }
    }

    fn request(&self, nmi: bool) -> Option<Interrupt> {
        self.chip
            .pending(self.regs.st, nmi, self.config.overflow_interrupt)
    }

    fn retire(&mut self, nmi: bool) {
        let pending = match self.current {
            Boundary::Interrupt(Interrupt::Mid) => self.nmi_during_mid.then_some(Interrupt::Nmi),
            Boundary::Interrupt(_) => None,
            Boundary::Instruction(_) if matches!(self.instruction.op, Op::Blwp | Op::Xop) => {
                self.request(nmi).filter(|irq| *irq == Interrupt::Nmi)
            }
            Boundary::Instruction(_) => self.request(nmi),
        };
        self.nmi_during_mid = false;
        self.run = if pending.is_none()
            && matches!(self.current, Boundary::Instruction(_))
            && self.instruction.op == Op::Idle
        {
            Run::Idle
        } else {
            Run::Start(pending)
        };
    }

    fn start(&mut self) {
        let word = self
            .prefetched
            .take()
            .expect("instruction acquired before retirement");
        self.current = Boundary::Instruction(word);
        self.regs.pc = self.regs.pc.wrapping_add(2);
        self.execute(word);
    }

    fn transfer(&mut self, request: Request, next: Next) {
        self.run = Run::Transfer(Transfer::new(request), next);
    }

    fn access(&mut self, address: u16, width: Width, data: Option<u16>, next: Next) {
        self.transfer(
            Request::Memory {
                address: width.address(address),
                width,
                data,
                iaq: false,
            },
            next,
        );
    }

    fn read(&mut self, address: u16, next: Next) {
        self.access(address, Width::Word, None, next);
    }

    fn extension(&mut self, next: Next) {
        let pc = self.regs.pc;
        self.regs.pc = pc.wrapping_add(2);
        self.read(pc, next);
    }

    fn write(&mut self, address: u16, data: u16, next: Next) {
        self.access(address, Width::Word, Some(data), next);
    }

    fn delay(&mut self, clocks: u16, next: Next) {
        debug_assert_ne!(clocks, 0);
        self.run = Run::Delay(clocks, next);
    }

    fn fetch(&mut self, write: Writeback) {
        self.transfer(
            Request::Memory {
                address: self.regs.pc,
                width: Width::Word,
                data: None,
                iaq: true,
            },
            Next::Prefetched(write),
        );
    }

    fn resume(&mut self, next: Next, value: u16) {
        match next {
            Next::Fetch(write) => self.fetch(write),
            Next::Prefetched(write) => {
                self.prefetched = Some(value);
                match write {
                    Writeback::None => self.run = Run::End,
                    Writeback::One(address, width, data) => {
                        self.access(address, width, Some(data), Next::Done);
                    }
                    Writeback::Pair(address, high, low) => {
                        self.write(
                            address,
                            high,
                            Next::StoreSecond(address.wrapping_add(2), low),
                        );
                    }
                }
            }
            Next::StoreSecond(address, data) => self.write(address, data, Next::Done),
            Next::Done => self.run = Run::End,
            Next::Immediate => self.immediate(value),
            Next::Register => self.load_register(value),
            Next::Indirect(operand) => self.address(operand, value),
            Next::Offset(operand, reg) => self.offset(operand, reg, value),
            Next::Index(operand, offset) => {
                self.delay(1, Next::Address(operand, value.wrapping_add(offset)));
            }
            Next::Pointer(operand, reg) => self.delay(1, Next::Increment(operand, reg, value)),
            Next::Increment(operand, reg, address) => {
                let updated = address.wrapping_add(self.instruction.width().bytes());
                self.write(reg, updated, Next::Address(operand, address));
            }
            Next::Address(operand, address) => self.address(operand, address),
            Next::Source => self.source(value),
            Next::Destination(src, address) => self.destination(src, address, value),
            Next::Unary(address) => self.unary(address, value),
            Next::Execute => self.delay(1, Next::Nested(value)),
            Next::Nested(word) => self.execute(word),
            Next::ShiftCount => self.shift_count(value),
            Next::Shift(count) => self.shift(count, value),
            Next::LowWord(src, address, high) => self.divide(src, address, high, value),
            Next::Base(address, data) => self.serial(address, data, value),
            Next::Bit(field) => self.bit(field, value),
            Next::Control => self.control_complete(),
            Next::Vector(context) => self.read(context.vector(), Next::NewWorkspace(context)),
            Next::NewWorkspace(context) => self.read(
                context.vector().wrapping_add(2),
                Next::NewPc(context, value),
            ),
            Next::NewPc(context, wp) => self.switch(context, wp, value),
            Next::Save(frame, index) => self.save(frame, index),
            Next::RestoreStatus => {
                self.regs.st = value;
                self.read(self.regs.workspace(14), Next::RestorePc);
            }
            Next::RestorePc => {
                self.regs.pc = value & !1;
                self.read(self.regs.workspace(13), Next::RestoreWorkspace);
            }
            Next::RestoreWorkspace => {
                self.regs.wp = value & !1;
                self.delay(2, Next::Fetch(Writeback::None));
            }
        }
    }
}
