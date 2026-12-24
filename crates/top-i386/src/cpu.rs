// SPDX-License-Identifier: MPL-2.0
//! The processor between instructions: interrupts, exceptions, single step,
//! halt and shutdown.
//!
//! # Rules
//!
//! 1. **Boundary.** A call of [`Cpu::step`] does one thing: it delivers one
//!    pending event, or it runs one instruction (one element of a repeated
//!    string instruction). An instruction that faults, or that is a software
//!    interrupt, enters its handler in the same call.
//! 2. **Order** \[2, table 2.6]: the debug trap of the last instruction, then a
//!    non-maskable interrupt, then a maskable one, then the faults of the next
//!    instruction. An event that waits is still there at the next boundary.
//!    Entering a handler clears `IF`, so a maskable interrupt also waits for
//!    that handler.
//! 3. **Single step** \[1, 12.3.1.4]: `TF` counts as it was when the
//!    instruction started. An instruction that faults, or that is a software
//!    interrupt, makes no trap. The trap sets `BS` in `DR6` and ends a halt
//!    (`inferred`).
//! 4. **Holds** \[1, 9.2.4 and `STI`]: after `MOV` or `POP` to `SS` no interrupt
//!    comes in at the next boundary, and the debug trap of that load is lost
//!    (`inferred`: the next instruction makes its own). After an `STI` that
//!    sets a clear `IF`, maskable interrupts wait one more instruction. `STI`
//!    with `IF` already set holds nothing (`inferred`).
//! 5. **Non-maskable interrupt** \[2, pp. 18 and 44]: the input is an edge. From
//!    its entry to the next complete `IRET` another edge waits, and only one is
//!    remembered. \[2] says on p. 18 that maskable requests wait for the `IRET`
//!    as well, but also that they are served if the handler has them enabled.
//!    Here only `IF` holds them, as in \[1, 9.2.2].
//! 6. **Entry in real mode** \[1, 14.3 and `INT`]: push `FLAGS`, `CS` and `IP`
//!    as words, clear `IF` and `TF`, and load `CS:IP` from the entry at
//!    `IDTR.base + 4 * vector`. One doubleword read gets the entry before the
//!    pushes (`single-source (SingleStepTests)`). The operand size has no effect.
//! 7. **Entry outside the table** \[1, 14.3]\[2, table 3.1]: exception 8
//!    instead, which returns to the start of the instruction, for a software
//!    interrupt too.
//! 8. **Shutdown** \[2, 3.4]: when exception 8 has no entry either, or the
//!    stack has no room, as with `SP` 1, 3 or 5 \[1, `INT`]. A second handler
//!    would use the same stack, so there is no attempt to enter one. Nothing is
//!    written (`inferred`). A non-maskable interrupt ends a shutdown if the
//!    limit of the table is at least `0Fh` and `SP` is above 5. During the
//!    handler of another one it does not (`inferred`).
//! 9. **Halt** \[1, `HLT`]: any event that is delivered ends it and returns to
//!    the instruction after `HLT`.
//! 10. **Restart flag** \[1, 12.3]: a complete instruction clears `RF`, except
//!     `IRET` and `POPF`; a repeated one with its last element. A software
//!     interrupt clears it once it is in its handler (`inferred`).
//!
//! # Not here yet
//!
//! Delivery in protected and virtual 8086 mode, breakpoints, the clocks of an
//! entry other than its bus cycles, and the bus cycles that tell the board of a
//! halt or a shutdown \[2, 5.4]: [`Event::Halted`] and [`Event::Shutdown`] tell
//! it for now.

use top_state::Pod;
use top_x86::Width;

use crate::access::Port;
use crate::bus::{Bus, Purpose};
use crate::exception::Exception;
use crate::execute::{Effect, Step, step};
use crate::regs::{DR6_BS, IF, Mode, RF, Registers, Seg, TF};

/// Lowest limit of the interrupt table with which an NMI ends a shutdown.
const SHUTDOWN_EXIT_LIMIT: u16 = 0x0f;

/// Highest stack pointer with which an NMI does not end a shutdown.
const SHUTDOWN_STACK: u32 = 5;

/// What the processor does between events.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Activity {
    Running = 0,
    Halted = 1,
    Shutdown = 2,
}

/// Events that wait for one more instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Hold {
    None = 0,
    Maskable = 1,
    All = 2,
}

/// What one call of [`Cpu::step`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// An instruction is complete, or one element of a repeated one.
    Instruction,
    /// The processor entered the handler of this vector.
    Interrupt(u8),
    /// Nothing: the processor waits for an interrupt.
    Halted,
    /// Nothing: the processor waits for a reset or a non-maskable interrupt.
    Shutdown,
    /// The next thing to do is not implemented. No register changed.
    Missing,
}

/// The processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Cpu {
    /// Programmer-visible state.
    #[id(1)]
    pub registers: Registers,
    #[id(2)]
    activity: Activity,
    #[id(3)]
    hold: Hold,
    /// The last instruction ran with `TF` set.
    #[id(4)]
    trap: bool,
    /// An edge on the non-maskable input waits.
    #[id(5)]
    nmi: bool,
    /// The handler of a non-maskable interrupt has not returned.
    #[id(6)]
    in_nmi: bool,
}

impl Cpu {
    /// State after the reset input.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            registers: Registers::reset(),
            activity: Activity::Running,
            hold: Hold::None,
            trap: false,
            nmi: false,
            in_nmi: false,
        }
    }

    /// A rising edge on the non-maskable interrupt input.
    pub const fn nmi(&mut self) {
        self.nmi = true;
    }

    /// Deliver the first pending event or run one instruction. `interrupt` is
    /// the level of the maskable interrupt input.
    pub fn step<B: Bus>(&mut self, port: &mut Port<'_, B>, interrupt: bool) -> Event {
        let nmi = self.nmi && !self.in_nmi && self.hold != Hold::All;
        if self.activity == Activity::Shutdown {
            if nmi
                && self.registers.idtr.limit >= SHUTDOWN_EXIT_LIMIT
                && self.registers.stack_pointer() > SHUTDOWN_STACK
            {
                return self.non_maskable(port);
            }
            return Event::Shutdown;
        }
        if self.trap {
            return self.single_step(port);
        }
        if nmi {
            return self.non_maskable(port);
        }
        if interrupt && self.hold == Hold::None && self.registers.flag(IF) {
            if self.registers.mode() != Mode::Real {
                return Event::Missing;
            }
            let vector = port.acknowledge();
            return self.deliver(port, vector, self.registers.eip);
        }
        if self.activity == Activity::Halted {
            return Event::Halted;
        }
        self.instruction(port)
    }

    fn instruction<B: Bus>(&mut self, port: &mut Port<'_, B>) -> Event {
        let before = self.registers;
        let (step, effect) = step(&mut self.registers, port);
        match step {
            Step::Done => {}
            Step::Fault(fault) => {
                let event = self.deliver(port, fault.exception.vector(), before.eip);
                if event == Event::Missing {
                    // `POPA` changes registers before it faults.
                    self.registers = before;
                }
                return event;
            }
            Step::Interrupt { vector, next } => {
                let event = self.deliver(port, vector, next);
                if event == Event::Interrupt(vector) {
                    self.registers.eflags &= !RF;
                }
                return event;
            }
            Step::Missing => return Event::Missing,
        }
        self.hold = match effect {
            Effect::HoldAll => Hold::All,
            Effect::HoldMaskable if !before.flag(IF) => Hold::Maskable,
            _ => Hold::None,
        };
        match effect {
            Effect::Halt => self.activity = Activity::Halted,
            Effect::EndNmi => self.in_nmi = false,
            _ => {}
        }
        if !matches!(effect, Effect::EndNmi | Effect::KeepRestart) {
            self.registers.eflags &= !RF;
        }
        self.trap = before.flag(TF) && self.hold != Hold::All;
        Event::Instruction
    }

    fn single_step<B: Bus>(&mut self, port: &mut Port<'_, B>) -> Event {
        let event = self.deliver(port, Exception::Debug.vector(), self.registers.eip);
        if event != Event::Missing {
            self.trap = false;
            self.registers.dr6 |= DR6_BS;
        }
        event
    }

    fn non_maskable<B: Bus>(&mut self, port: &mut Port<'_, B>) -> Event {
        let event = self.deliver(port, Exception::Nmi.vector(), self.registers.eip);
        if event != Event::Missing {
            self.nmi = false;
            self.in_nmi = true;
        }
        event
    }

    /// Enter the handler of a vector, or do what replaces it.
    fn deliver<B: Bus>(&mut self, port: &mut Port<'_, B>, vector: u8, next: u32) -> Event {
        if self.registers.mode() != Mode::Real {
            return Event::Missing;
        }
        let double = Exception::DoubleFault.vector();
        let (vector, next) = if self.in_table(vector) {
            (vector, next)
        } else {
            (double, self.registers.eip)
        };
        self.hold = Hold::None;
        if self.in_table(vector) && self.enter(port, vector, next) {
            self.activity = Activity::Running;
            Event::Interrupt(vector)
        } else {
            self.activity = Activity::Shutdown;
            Event::Shutdown
        }
    }

    /// Whether the whole real-mode entry of a vector is inside the table.
    const fn in_table(&self, vector: u8) -> bool {
        4 * vector as u16 + 3 <= self.registers.idtr.limit
    }

    /// Save the return address and jump through the table. Returns false, with
    /// nothing changed, when the stack has no room.
    fn enter<B: Bus>(&mut self, port: &mut Port<'_, B>, vector: u8, next: u32) -> bool {
        let r = &mut self.registers;
        let mut pointer = r.stack_pointer();
        let mut slots = [0; 3];
        for slot in &mut slots {
            let Ok((address, after)) = r.push_slot(pointer, Width::Word) else {
                return false;
            };
            *slot = address;
            pointer = after;
        }
        let entry = r.idtr.base.wrapping_add(4 * u32::from(vector));
        let target = port.read(entry, Width::Dword, Purpose::System);
        let selector = r.seg[Seg::Cs as usize].selector;
        for (slot, value) in slots.into_iter().zip([r.eflags, selector.into(), next]) {
            port.write(slot, value, Width::Word, Purpose::Data);
        }
        r.set_stack_pointer(pointer);
        r.eflags &= !(IF | TF);
        r.load_real(Seg::Cs, (target >> 16) as u16);
        r.eip = target & 0xffff;
        true
    }
}

#[cfg(test)]
mod tests;
