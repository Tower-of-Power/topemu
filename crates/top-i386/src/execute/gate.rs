// SPDX-License-Identifier: MPL-2.0
//! Entry into an interrupt procedure in protected mode.
//!
//! The order of the checks and the error codes are those of the operation
//! listing of \[1, `INT`]; the table in the crate header gives them in one
//! place.
//!
//! 1. **Gate**: entry `vector` of the interrupt table, eight bytes. Its level
//!    counts only for a software interrupt.
//! 2. **Target**: code at the current level or an inner one. Conforming code
//!    keeps the level. The `RPL` of the selector in the gate does not count.
//! 3. **Frame**: the old stack pointer if the level changes, then the flags,
//!    the return address and the error code. The format of the gate gives the
//!    width of each slot, that of the error code too \[1, figure 9-5]. The room
//!    for all of it is checked before anything is written, slot by slot: with a
//!    16-bit stack the frame wraps between slots (`inferred`, U-4731). Its pages
//!    are checked after the limit of the new code segment (`inferred`).
//! 4. **Flags**: `TF` and `NT` become 0, and `IF` too behind an interrupt gate.
//!    The image on the stack has `RF` set for a fault \[1, 12.3], which only a
//!    32-bit frame can hold.
//! 5. **External bit** \[1, 9.7]: bit 0 of the codes that name a gate or a
//!    selector, and of the code for a null selector. The codes of a full stack
//!    and of an offset past the limit are 0, as in the listing.
//!
//! 6. **From virtual 8086 mode** \[1, 15.3]\[2, 4.5]: the target must be
//!    nonconforming code of level 0, else exception 13 with its selector.
//!    `GS`, `FS`, `DS` and `ES` go on the new stack before the old stack
//!    pointer and are null in the handler. `VM` is set in the image of the
//!    flags and clear in the handler. The listing loads all of `ESP` from the
//!    task state segment here, so the upper half is that of the task with a
//!    16-bit stack too. A 16-bit gate pushes the same values in
//!    16-bit slots, without `VM` (`inferred`, U-4734).
//!
//! A task gate goes on in `task.rs`.
//!
//! \[1] Intel, *80386 Programmer's Reference Manual* (1986).
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.

use top_x86::Width;

use super::far::{Stack, check, enter, width};
use super::segment::with_external;
use super::task::{Cause, Switch};
use super::{Checked, Effect, Execution, Exit, Step};
use crate::access::{Fault, Port};
use crate::bus::Bus;
#[cfg(feature = "census")]
use crate::census::{Far, Note};
use crate::decode::Instruction;
use crate::descriptor::{Descriptor, Kind, Selector};
use crate::exception::{Exception, gate_error};
use crate::regs::{IF, Mode, NT, RF, Registers, Seg, TF, VM, gpr};
use crate::timing::{self, Case, Source};
use crate::translate::Tlb;

/// An event that calls an interrupt procedure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Call {
    pub vector: u8,
    /// `EIP` to which the procedure returns.
    pub next: u32,
    /// The exception to deliver, unless this is an interrupt or a trap.
    pub fault: Option<Fault>,
    pub source: Source,
    /// The program did not cause it.
    pub external: bool,
    #[cfg(feature = "census")]
    pub instruction: Option<Instruction>,
}

impl Call {
    /// The program asked for it.
    pub const fn software(&self) -> bool {
        matches!(
            self.source,
            Source::Immediate | Source::Breakpoint | Source::Overflow
        )
    }

    /// `RF` in the saved flags of an exception that returns to its instruction.
    fn restart_flag(&self) -> u32 {
        if self.fault.is_some_and(|fault| fault.exception.restarts()) {
            RF
        } else {
            0
        }
    }

    /// Error code for the handler.
    fn error(&self) -> Option<u16> {
        let fault = self.fault?;
        fault.exception.has_error_code().then_some(fault.code)
    }
}

/// Deliver an event through the interrupt table of protected mode. A fault
/// changes no register but `CR2`, unless the effect is
/// [`Effect::TaskSwitch`]: then it belongs to the new task. The last part names
/// the data breakpoints that the frame hit, as bits of `DR6`.
pub(crate) fn call<B: Bus>(
    registers: &mut Registers,
    tlb: &mut Tlb,
    port: &mut Port<'_, B>,
    call: &Call,
) -> (Step, Effect, u32) {
    let mark = port.mark();
    let mut execution = Execution {
        registers,
        tlb,
        port,
        instruction: Instruction::NONE,
        effect: Effect::None,
        hits: 0,
        case: Case::Usual,
        units: 0,
        more: false,
    };
    let result = execution.gate(call);
    // A fault of the new task comes after a complete switch.
    if result.is_ok() || matches!(execution.case, Case::Switch(..)) {
        let count = timing::entry(call.source, execution.case);
        execution.port.settle(mark, count);
    }
    let step = match result {
        Ok(()) => Step::Done,
        Err(Exit::Fault(fault)) => Step::Fault(fault),
        Err(Exit::Interrupt {
            vector,
            next,
            source,
        }) => Step::Interrupt {
            vector,
            next,
            source,
            #[cfg(feature = "census")]
            instruction: Instruction::NONE,
        },
        Err(Exit::Missing(feature)) => Step::Missing(feature),
    };
    (step, execution.effect, execution.hits)
}

impl<B: Bus> Execution<'_, '_, B> {
    fn gate(&mut self, call: &Call) -> Checked<()> {
        let level = self.registers.cpl();
        let from_virtual = self.registers.mode() == Mode::Virtual8086;
        let descriptor = self.gate_entry(call)?;
        let (wide, cleared) = match descriptor.kind() {
            Kind::InterruptGate { wide } => (wide, IF | TF | NT),
            Kind::TrapGate { wide } => (wide, TF | NT),
            _ => return self.task_gate(call, descriptor.gate().selector),
        };
        let size = width(wide);
        let gate = descriptor.gate();

        let external = |exit| with_external(exit, call.external);
        let refuse = |passed, exception| check(passed, exception, gate.selector).map_err(external);
        let code = self.far_entry(gate.selector).map_err(external)?;
        let target = code.descriptor;
        let Kind::Code { conforming, .. } = target.kind() else {
            return refuse(false, Exception::GeneralProtection);
        };
        refuse(target.present(), Exception::NotPresent)?;
        let allowed = if from_virtual {
            target.dpl() == 0 && !conforming
        } else {
            target.dpl() <= level
        };
        refuse(allowed, Exception::GeneralProtection)?;

        let old = *self.registers;
        let inner = target.dpl() < level && !conforming;
        self.case = match (from_virtual, inner) {
            (true, _) => Case::FromVirtual,
            (false, true) => Case::InnerGate,
            (false, false) => Case::SameGate,
        };
        let level = if inner { target.dpl() } else { level };
        let (entry, mut stack) = if inner {
            let (entry, pointer) = self
                .inner_stack(level, Exception::GeneralProtection)
                .map_err(external)?;
            (Some(entry), Stack::new(&entry, pointer))
        } else {
            let segment = old.seg[Seg::Ss as usize];
            let pointer = old.stack_pointer();
            (None, Stack { segment, pointer })
        };
        let top = stack.pointer;
        // In the order of the pushes.
        let selector = |seg: Seg| u32::from(old.seg[seg as usize].selector);
        let values = [
            selector(Seg::Gs),
            selector(Seg::Fs),
            selector(Seg::Ds),
            selector(Seg::Es),
            selector(Seg::Ss),
            old.gpr[gpr::ESP],
            old.eflags | call.restart_flag(),
            selector(Seg::Cs),
            call.next,
            call.error().map_or(0, u32::from),
        ];
        let first = match (from_virtual, inner) {
            (true, _) => 0,
            (false, true) => 4,
            (false, false) => 6,
        };
        let last = if call.error().is_some() { 10 } else { 9 };
        let mut slots = [0; 10];
        for slot in &mut slots[first..last] {
            *slot = stack.push_slot(size)?;
        }
        enter(&code, gate.offset)?;
        let frame = self.frame(&slots[first..last], size, !inner && level == 3)?;

        let segment = entry.map(|entry| self.accept(entry, level)).transpose()?;
        let code = self.accept(code, level)?;
        self.fill(&frame, &values[first..last], size);
        let segment = segment.unwrap_or(stack.segment);
        if from_virtual {
            self.registers.gpr[gpr::ESP] = top;
        }
        self.switch_level(level, code, segment, stack.pointer);
        self.registers.eip = gate.offset;
        self.registers.eflags &= !(cleared | VM);
        if from_virtual {
            for seg in [Seg::Es, Seg::Ds, Seg::Fs, Seg::Gs] {
                self.registers.seg[seg as usize].clear();
            }
        }
        #[cfg(feature = "census")]
        self.port.note(|| {
            let kind = if matches!(descriptor.kind(), Kind::InterruptGate { .. }) {
                Far::InterruptGate
            } else {
                Far::TrapGate
            };
            Note::Far(kind, inner)
        });
        Ok(())
    }

    /// Enter the task of a gate.
    fn task_gate(&mut self, call: &Call, selector: Selector) -> Checked<()> {
        let switch = Switch {
            cause: Cause::Interrupt,
            next: call.next,
            flags: call.restart_flag(),
            error: call.error(),
            external: call.external,
        };
        self.switch_task(selector, &switch)
    }

    /// Checked entry of the interrupt table.
    fn gate_entry(&mut self, call: &Call) -> Checked<Descriptor> {
        let refuse = |passed, exception| {
            if passed {
                return Ok(());
            }
            let code = gate_error(call.vector, call.external);
            Err(Exit::Fault(Fault { exception, code }))
        };
        let table = self.registers.idtr;
        let offset = 8 * u16::from(call.vector);
        refuse(offset + 7 <= table.limit, Exception::GeneralProtection)?;
        let at = table.base.wrapping_add(offset.into());
        let low = self.read_system(at, Width::Dword)?;
        let at = at.wrapping_add(4);
        let high = self.read_system(at, Width::Dword)?;
        let descriptor = Descriptor { low, high };
        let gate = matches!(
            descriptor.kind(),
            Kind::InterruptGate { .. } | Kind::TrapGate { .. } | Kind::TaskGate
        );
        let open = !call.software() || self.registers.cpl() <= descriptor.dpl();
        refuse(gate && open, Exception::GeneralProtection)?;
        refuse(descriptor.present(), Exception::NotPresent)?;
        Ok(descriptor)
    }
}

#[cfg(test)]
mod tests;
