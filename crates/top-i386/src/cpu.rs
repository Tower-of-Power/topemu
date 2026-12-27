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
//!    non-maskable interrupt, then a maskable one, then a breakpoint on the next
//!    instruction, then its faults. \[1, table 9-2] and \[3] put that
//!    breakpoint before the interrupts. An event that waits is still there at the
//!    next boundary. Entering a handler clears `IF`, except through a trap
//!    gate, so a maskable interrupt also waits for that handler.
//! 3. **Single step** \[1, 12.3.1.4]: `TF` counts as it was when the
//!    instruction started. An instruction that faults, or that is a software
//!    interrupt, makes no trap. The trap sets `BS` in `DR6` and ends a halt
//!    (`inferred`).
//! 4. **Holds** \[1, 9.2.4 and `STI`]: after `MOV` or `POP` to `SS` no interrupt
//!    comes in at the next boundary, and a breakpoint on the next instruction
//!    does not count. The single step trap of that load is lost (`inferred`: the
//!    next instruction makes its own); a data breakpoint that it hit waits for
//!    one more instruction, or for the entry into the handler if that one faults
//!    (`inferred`, U-4736). After an `STI` that sets a clear `IF`, maskable
//!    interrupts wait one more instruction. `STI` with `IF` already set holds
//!    nothing (`inferred`).
//! 5. **Non-maskable interrupt** \[2, pp. 18 and 44]: the input is an edge. From
//!    its entry to the next `IRET` another edge waits, and only one is
//!    remembered. \[2] says on p. 18 that maskable requests wait for the `IRET`
//!    as well, but also that they are served if the handler has them enabled.
//!    Here only `IF` holds them, as in \[1, 9.2.2]. An `IRET` that faults also
//!    lets the next edge in (`inferred`, U-4732: \[1, 9.2.1] asks only that it is
//!    executed).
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
//!    written, and a debug trap that waits is lost (both `inferred`). A non-maskable interrupt ends a shutdown if the
//!    limit of the table is at least `0Fh` and `SP` is above 5. During the
//!    handler of another one it does not (`inferred`).
//!    In protected mode any fault during the delivery of exception 8 shuts the
//!    processor down \[1, 9.8.8]. The table and the stack that a non-maskable
//!    interrupt needs to end this shutdown are those of its own entry
//!    (`inferred`).
//! 9. **Halt** \[1, `HLT`]: any event that is delivered ends it and returns to
//!    the instruction after `HLT`.
//! 10. **Restart flag** \[1, 12.3]: a complete instruction clears `RF`, except
//!     `IRET`, `POPF` and a switch to another task; a repeated one with its last
//!     element. A software interrupt clears it once it is in its handler
//!     (`inferred`). Any other event leaves it set for the first instruction of
//!     the handler: the listing of \[1, `INT`] clears only `IF`, `TF` and `NT`
//!     (U-4736).
//! 11. **Entry in protected mode** is in `execute/gate.rs`. A fault during the
//!     delivery of another exception goes by \[1, table 9-4]: one after the
//!     other, exception 8, or shutdown. An interrupt or a trap counts as the
//!     benign class. The handler of such a fault returns to the point where the
//!     event came in (`inferred` for exception 8, U-4732). The external bit is
//!     clear only for a software interrupt (`inferred` for an earlier exception,
//!     U-4732: \[1, 9.7] speaks of events outside the program).
//! 12. **Task switch**, in `execute/task.rs`: a fault behind its commit point
//!     returns to the first instruction of the new task \[1, 7.5]. During the
//!     delivery of an exception it still counts as a second one for rule 11
//!     (`inferred`, U-4735). `TF` of the old task traps in the new one
//!     (`inferred`, U-4735), and the T bit of the new one sets `BT` in `DR6`.
//! 13. **Instruction breakpoint** \[1, 12.3.1.1]: exception 1 as a fault,
//!     before the first byte is fetched. `RF` masks it, for each element of a
//!     repeated instruction too. A 16-bit frame cannot hold `RF`.
//! 14. **Data breakpoint** \[1, 12.3.1.2]: a trap after the instruction or after
//!     one element of a repeated one. It is always exact here: the processor
//!     promises that only with `LE` or `GE` set (`inferred`, U-4736). An
//!     instruction that faults reports none of its accesses. The frame of a
//!     software interrupt counts, and the trap then comes before the first
//!     instruction of its handler; the frame of another event does not
//!     (`inferred`, U-4736).
//! 15. **General detect** \[3, 2.12.3.2]: the fault sets `BD` in `DR6`. Entry
//!     into the handler clears `GD`. That a debug exception with another cause
//!     clears it too, and that `INT 1` and `F1h` leave it, is `inferred`
//!     (U-4736).
//!
//! \[3] is the Intel386 DX data sheet, 231630-011.
//!
//! # Not here yet
//!
//! The bus cycles that tell the board of a halt or a shutdown \[2, 5.4]:
//! [`Event::Halted`] and [`Event::Shutdown`] tell it for now.

use core::mem;

use top_state::Pod;
use top_x86::Width;

use crate::access::{Fault, Intent, Port};
use crate::bus::{Bus, Purpose};
use crate::census::Feature;
#[cfg(feature = "census")]
use crate::census::Note;
use crate::debug::{hits, instruction_hits};
use crate::exception::{Exception, Outcome};
use crate::execute::gate::{self, Call};
use crate::execute::{Effect, Step, step};
use crate::fetch::restart;
use crate::prefetch::{FAR, LEAD_ENTRY, Queue};
use crate::regs::{DR6_BD, DR6_BS, DR6_BT, DR6_DEFINED, DR7_GD, IF, Mode, RF, Registers, Seg, TF};
use crate::timing::{self, Case, Source};
use crate::translate::Tlb;

/// Lowest limit of the interrupt table with which an NMI ends a shutdown.
const SHUTDOWN_EXIT_LIMIT: u16 = 0x0f;

/// Highest stack pointer with which an NMI does not end a shutdown.
const SHUTDOWN_STACK: u32 = 5;

/// The delivery of an exception that returns to the instruction at `next`.
const fn fault_call(fault: Fault, next: u32) -> Call {
    Call {
        vector: fault.exception.vector(),
        next,
        fault: Some(fault),
        source: match fault.exception {
            Exception::Bounds => Source::Bound,
            _ => Source::Event,
        },
        external: true,
        #[cfg(feature = "census")]
        instruction: None,
    }
}

impl Effect {
    /// The processor accepts the next non-maskable interrupt.
    const fn ends_nmi(self) -> bool {
        matches!(self, Self::EndNmi | Self::TaskSwitch { returned: true, .. })
    }

    /// Cause of a debug trap before the first instruction of a new task.
    const fn arrival_trap(self) -> u32 {
        match self {
            Self::TaskSwitch { trap: true, .. } => DR6_BT,
            _ => 0,
        }
    }
}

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
    Missing(Feature),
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
    /// Causes of the debug trap that waits, as bits of `DR6`.
    #[id(4)]
    trap: u32,
    /// An edge on the non-maskable input waits.
    #[id(5)]
    nmi: bool,
    /// The handler of a non-maskable interrupt has not returned.
    #[id(6)]
    in_nmi: bool,
    /// Page translations.
    #[id(7)]
    tlb: Tlb,
    /// Bus clocks that a repeated string has used of its next count.
    #[id(9)]
    spent: u32,
    /// Code that is fetched already. Id 8 belonged to another field.
    #[id(10)]
    queue: Queue,
}

impl Cpu {
    /// Tag of the processor in a state file.
    pub const CHUNK: [u8; 4] = *b"I386";
    /// Version of its layout there.
    pub const VERSION: u16 = 1;

    /// State after the reset input.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            registers: Registers::reset(),
            activity: Activity::Running,
            hold: Hold::None,
            trap: 0,
            nmi: false,
            in_nmi: false,
            tlb: Tlb::new(),
            spent: 0,
            queue: Queue::new(),
        }
    }

    /// Whether every field holds a value that the processor can reach, for a
    /// check after a state load. No step of a valid processor overflows.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.registers.valid()
            && self.trap & !DR6_DEFINED == 0
            && self.tlb.valid()
            && self.spent < FAR
            && self.queue.valid()
    }

    /// Whether the processor is halted waiting for an interrupt.
    #[must_use]
    pub const fn is_halted(&self) -> bool {
        matches!(self.activity, Activity::Halted)
    }

    /// Whether the processor is in shutdown waiting for reset or NMI.
    #[must_use]
    pub const fn is_shutdown(&self) -> bool {
        matches!(self.activity, Activity::Shutdown)
    }

    /// Whether an edge on the non-maskable interrupt input is pending.
    #[must_use]
    pub const fn nmi_pending(&self) -> bool {
        self.nmi
    }

    /// Whether a non-maskable interrupt handler is currently active.
    #[must_use]
    pub const fn in_nmi(&self) -> bool {
        self.in_nmi
    }

    /// Pending `DR6` cause bits of a debug trap queued for the next boundary.
    #[must_use]
    pub const fn trap_pending(&self) -> u32 {
        self.trap
    }

    /// The translation cache, for side-effect-free inspection.
    #[must_use]
    pub const fn tlb(&self) -> &Tlb {
        &self.tlb
    }

    /// A rising edge on the non-maskable interrupt input.
    pub const fn nmi(&mut self) {
        self.nmi = true;
    }

    /// Let clocks pass between two steps, while the processor waits for an
    /// interrupt. The end of its last bus cycle and of its decoding move away.
    pub fn rest(&mut self, clocks: u32) {
        self.queue.rest(clocks);
    }

    /// Deliver the first pending event or run one instruction. `interrupt` is
    /// the level of the maskable interrupt input.
    pub fn step<B: Bus>(&mut self, port: &mut Port<'_, B>, interrupt: bool) -> Event {
        #[cfg(feature = "census")]
        let before = self.registers;
        port.load(self.queue);
        port.spent = self.spent;
        let event = self.boundary(port, interrupt);
        if let Some(queue) = port.unload() {
            self.queue = queue;
        }
        self.spent = port.spent;
        #[cfg(feature = "census")]
        if let Event::Missing(feature) = event {
            port.note(|| Note::Missing(feature, &before));
        }
        event
    }

    /// Fill the queue with the next instructions, as if the one before had taken
    /// long.
    #[cfg(test)]
    pub(crate) fn warm<B: Bus>(&mut self, bus: &mut B) {
        let mut port = Port::new(bus);
        port.load(Queue::new());
        crate::fetch::restart(&self.registers, &self.tlb, &mut port, 0);
        port.idle(100);
        self.queue = port.unload().unwrap();
    }

    fn boundary<B: Bus>(&mut self, port: &mut Port<'_, B>, interrupt: bool) -> Event {
        let nmi = self.nmi && !self.in_nmi && self.hold != Hold::All;
        if self.activity == Activity::Shutdown {
            if nmi && self.can_end_shutdown() {
                return self.non_maskable(port);
            }
            return Event::Shutdown;
        }
        if self.trap != 0 && self.hold != Hold::All {
            return self.debug_trap(port);
        }
        if nmi {
            return self.non_maskable(port);
        }
        if interrupt && self.hold == Hold::None && self.registers.flag(IF) {
            let vector = port.acknowledge();
            return self.deliver(port, self.external(vector));
        }
        if self.activity == Activity::Halted {
            return Event::Halted;
        }
        if self.hold != Hold::All && !self.registers.flag(RF) {
            let hits = instruction_hits(&self.registers);
            if hits != 0 {
                let fault = Fault::new(Exception::Debug);
                return self.debug(port, hits, fault_call(fault, self.registers.eip));
            }
        }
        self.instruction(port)
    }

    fn instruction<B: Bus>(&mut self, port: &mut Port<'_, B>) -> Event {
        let before = self.registers;
        let (step, effect, hits) = step(&mut self.registers, &mut self.tlb, port);
        match step {
            Step::Done => {}
            Step::Fault(fault) => {
                self.in_nmi &= !effect.ends_nmi();
                let next = if matches!(effect, Effect::TaskSwitch { .. }) {
                    self.registers.eip
                } else {
                    before.eip
                };
                let call = fault_call(fault, next);
                if fault.exception == Exception::Debug {
                    return self.debug(port, DR6_BD, call);
                }
                return self.deliver(port, call);
            }
            Step::Interrupt {
                vector,
                next,
                source,
                #[cfg(feature = "census")]
                instruction,
            } => {
                return self.deliver(
                    port,
                    Call {
                        vector,
                        next,
                        fault: None,
                        source,
                        external: false,
                        #[cfg(feature = "census")]
                        instruction: Some(instruction),
                    },
                );
            }
            Step::Missing(feature) => return Event::Missing(feature),
        }
        self.hold = match effect {
            Effect::HoldAll => Hold::All,
            Effect::HoldMaskable if !before.flag(IF) => Hold::Maskable,
            _ => Hold::None,
        };
        if effect == Effect::Halt {
            self.activity = Activity::Halted;
        }
        self.in_nmi &= !effect.ends_nmi();
        if !matches!(
            effect,
            Effect::EndNmi | Effect::KeepRestart | Effect::TaskSwitch { .. }
        ) {
            self.registers.eflags &= !RF;
        }
        self.trap |= effect.arrival_trap() | hits;
        if before.flag(TF) && self.hold != Hold::All {
            self.trap |= DR6_BS;
        }
        Event::Instruction
    }

    fn debug_trap<B: Bus>(&mut self, port: &mut Port<'_, B>) -> Event {
        #[cfg(feature = "census")]
        port.note(|| Note::Exception(Exception::Debug.vector()));
        let causes = mem::take(&mut self.trap);
        self.debug(port, causes, self.external(Exception::Debug.vector()))
    }

    /// Deliver exception 1, with its causes as bits of `DR6`.
    fn debug<B: Bus>(&mut self, port: &mut Port<'_, B>, causes: u32, call: Call) -> Event {
        self.registers.dr6 |= causes;
        let event = self.deliver(port, call);
        if event == Event::Interrupt(Exception::Debug.vector()) {
            self.registers.dr7 &= !DR7_GD;
        }
        event
    }

    fn non_maskable<B: Bus>(&mut self, port: &mut Port<'_, B>) -> Event {
        let event = self.deliver(port, self.external(Exception::Nmi.vector()));
        self.nmi = false;
        self.in_nmi = true;
        event
    }

    /// An event between two instructions.
    const fn external(&self, vector: u8) -> Call {
        Call {
            vector,
            next: self.registers.eip,
            fault: None,
            source: Source::Event,
            external: true,
            #[cfg(feature = "census")]
            instruction: None,
        }
    }

    /// Enter the handler of an event, or do what replaces it.
    fn deliver<B: Bus>(&mut self, port: &mut Port<'_, B>, call: Call) -> Event {
        #[cfg(feature = "census")]
        if call.fault.is_some() {
            port.note(|| Note::Exception(call.vector));
        }
        port.stop(port.clock());
        if call.source != Source::Bound {
            port.spent = 0;
        }
        let event = match self.registers.mode() {
            Mode::Real => self.deliver_real(port, &call),
            Mode::Protected | Mode::Virtual8086 => self.deliver_protected(port, call),
        };
        #[cfg(feature = "census")]
        if let Event::Interrupt(vector) = event {
            port.note(|| Note::Handler(vector));
        }
        match event {
            Event::Interrupt(_) => {
                self.activity = Activity::Running;
                restart(&self.registers, &self.tlb, port, LEAD_ENTRY);
            }
            Event::Shutdown => {
                self.activity = Activity::Shutdown;
                self.trap = 0;
            }
            _ => return event,
        }
        self.hold = Hold::None;
        event
    }

    fn deliver_real<B: Bus>(&mut self, port: &mut Port<'_, B>, call: &Call) -> Event {
        #[cfg(feature = "census")]
        let before = self.registers;
        let found = self.in_table(call.vector);
        let (vector, next) = if found {
            (call.vector, call.next)
        } else {
            #[cfg(feature = "census")]
            {
                port.note(|| Note::DeliveryFault(Exception::DoubleFault.vector()));
                port.note(|| Note::Exception(Exception::DoubleFault.vector()));
            }
            (Exception::DoubleFault.vector(), self.registers.eip)
        };
        if !self.in_table(vector) {
            return Event::Shutdown;
        }
        let mark = port.mark();
        let Some(hits) = self.enter(port, vector, next) else {
            return Event::Shutdown;
        };
        let source = if found { call.source } else { Source::Event };
        port.settle(mark, timing::entry(source, Case::Usual));
        if call.software() && found {
            self.trap |= hits;
            self.registers.eflags &= !RF;
            #[cfg(feature = "census")]
            if let Some(instruction) = &call.instruction {
                port.note(|| Note::Instruction(&before, &self.registers, instruction));
            }
        }
        Event::Interrupt(vector)
    }

    /// Follow the faults of the delivery itself until a handler runs or the
    /// processor shuts down.
    fn deliver_protected<B: Bus>(&mut self, port: &mut Port<'_, B>, mut call: Call) -> Event {
        let mut restart = self.registers.eip;
        loop {
            #[cfg(feature = "census")]
            let before = self.registers;
            let (step, effect, hits) = gate::call(&mut self.registers, &mut self.tlb, port, &call);
            let switched = matches!(effect, Effect::TaskSwitch { .. });
            if switched {
                restart = self.registers.eip;
            }
            let second = match step {
                Step::Done => {
                    self.trap |= effect.arrival_trap();
                    if call.software() {
                        self.trap |= hits;
                    }
                    if call.software() && !switched {
                        self.registers.eflags &= !RF;
                    }
                    #[cfg(feature = "census")]
                    if let Some(instruction) = &call.instruction {
                        port.note(|| Note::Instruction(&before, &self.registers, instruction));
                    }
                    return Event::Interrupt(call.vector);
                }
                Step::Fault(fault) => fault,
                Step::Missing(feature) => return Event::Missing(feature),
                Step::Interrupt { .. } => return Event::Missing(Feature::Instruction),
            };
            #[cfg(feature = "census")]
            port.note(|| Note::DeliveryFault(second.exception.vector()));
            let first = call.fault.map(|fault| fault.exception);
            let fault = match first.map_or(Outcome::Serial, |e| e.followed_by(second.exception)) {
                Outcome::Serial => second,
                Outcome::Double => Fault::new(Exception::DoubleFault),
                Outcome::Shutdown => return Event::Shutdown,
            };
            call = fault_call(fault, restart);
            #[cfg(feature = "census")]
            port.note(|| Note::Exception(call.vector));
        }
    }

    /// Whether a non-maskable interrupt ends a shutdown. In protected mode its
    /// own checks decide.
    fn can_end_shutdown(&self) -> bool {
        self.registers.mode() != Mode::Real
            || self.registers.idtr.limit >= SHUTDOWN_EXIT_LIMIT
                && self.registers.stack_pointer() > SHUTDOWN_STACK
    }

    /// Whether the whole real-mode entry of a vector is inside the table.
    const fn in_table(&self, vector: u8) -> bool {
        4 * vector as u16 + 3 <= self.registers.idtr.limit
    }

    /// Save the return address and jump through the table. Returns the data
    /// breakpoints that the frame hit, or nothing, with nothing changed, when
    /// the stack has no room.
    fn enter<B: Bus>(&mut self, port: &mut Port<'_, B>, vector: u8, next: u32) -> Option<u32> {
        let r = &mut self.registers;
        let mut pointer = r.stack_pointer();
        let mut slots = [0; 3];
        for slot in &mut slots {
            let Ok((address, after)) = r.push_slot(pointer, Width::Word) else {
                return None;
            };
            *slot = address;
            pointer = after;
        }
        let entry = r.idtr.base.wrapping_add(4 * u32::from(vector));
        let target = port.read(entry, Width::Dword, Purpose::System);
        let selector = r.seg[Seg::Cs as usize].selector;
        let mut hit = 0;
        for (slot, value) in slots.into_iter().zip([r.eflags, selector.into(), next]) {
            hit |= hits(r, slot, 2, Intent::Write);
            port.write(slot, value, Width::Word, Purpose::Data);
        }
        r.set_stack_pointer(pointer);
        r.eflags &= !(IF | TF);
        r.load_real(Seg::Cs, (target >> 16) as u16);
        r.eip = target & 0xffff;
        Some(hit)
    }
}

#[cfg(test)]
mod tests;
