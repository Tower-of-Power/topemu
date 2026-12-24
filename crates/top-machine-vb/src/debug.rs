// SPDX-License-Identifier: MPL-2.0
//! Inspection without side effects, debugger events, stops and edits.
//!
//! # Events
//!
//! The processor is master [`CPU`]. Every event is dated at the processor
//! clock of its phase:
//!
//! - `InsnEnd` when an instruction retires. Right before it, the observer gets
//!   the kernel's record of a retired V810 instruction, which is named after the
//!   PC-FX.
//! - `Insn` before the first fetch of an instruction. A stop comes before it.
//! - An application on the resource [`EXCEPTION`] when an exception or an
//!   interrupt enters its handler, or stops the processor for good. `addr`
//!   is the saved PC, `written` the exception code and `sampled` the handler,
//!   or zero.
//! - `After` for each bus beat, instruction fetches too. A word is two beats.
//!   A stop comes one clock later, because a cut is a whole number of clocks.
//!   There is no event before a beat.
//!
//! # The processor at a cut
//!
//! A cut is before anything the processor does at that clock (behaviour 6 of
//! the crate header), and the last thing an instruction does takes no time. So
//! the results of an instruction that ends exactly at the cut are not in the
//! registers yet. [`Machine::settled_cpu`] has them, and it is what a
//! debugger shows and edits. The save of a fatal exception takes bus time, so
//! at a cut inside it the registers are those from before the end.

use alloc::vec::Vec;

use top_bus::{
    Apply, Class, CycleKind, CycleStatus, Observer, PcfxRetirement, ProbeEvent, Size, SourceId,
    av::Retain,
};
use top_core::{
    Exec, Execution, Inspect, Rewind, RuleMatch, RunFault,
    run::{Pass, StopPlan},
};
use top_time::Time;
use top_v810::{Beat, Event, Space, Width};
use top_vb::map::{Region, WORK_RAM_BYTES, decode};
use top_vip::Target;

pub use top_v810::{Nvc, NvcCpu};
pub use top_vb::map::ADDRESS_MASK;
/// The video chip, for a view of its memory and registers.
pub use top_vip as vip;

use crate::{
    VirtualBoy,
    machine::{Machine, Output, Wiring},
    output::{Batches, Eye},
    run::{CLOCK, valid_cut},
};

/// The only master of the board.
pub const CPU: u8 = 0;

/// Resource of exception entries.
pub const EXCEPTION: u16 = 0;

/// Whether two addresses are the same one to the board, which uses 27 bits.
#[must_use]
pub const fn same_address(a: u32, b: u32) -> bool {
    (a ^ b) & ADDRESS_MASK == 0
}

/// A memory that the processor can address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Storage {
    /// Frame buffers, characters, maps and attributes.
    Video,
    WorkRam,
    PakRam,
    PakRom,
}

impl Storage {
    /// The memory behind an address and the offset in it. A memory of the pak
    /// repeats after its length, which the offset does not take into account.
    #[must_use]
    pub fn at(address: u32) -> Option<(Self, u32)> {
        let (region, offset) = decode(address);
        match region {
            Region::Vip => match top_vip::decode(offset) {
                Target::Memory(at) => Some((Self::Video, at)),
                Target::Register(_) | Target::Unmapped => None,
            },
            Region::WorkRam => Some((Self::WorkRam, offset % WORK_RAM_BYTES as u32)),
            Region::PakRam => Some((Self::PakRam, offset)),
            Region::PakRom => Some((Self::PakRom, offset)),
            Region::Vsu | Region::Hardware | Region::Unmapped | Region::Expansion => None,
        }
    }

    /// The first address of the memory.
    #[must_use]
    pub const fn base(self) -> u32 {
        match self {
            Self::Video => 0,
            Self::WorkRam => 0x0500_0000,
            Self::PakRam => 0x0600_0000,
            Self::PakRom => 0x0700_0000,
        }
    }
}

/// Passes the output on and keeps the beat of one phase.
struct Watched<'a, O: ?Sized> {
    output: &'a mut O,
    access: Option<(Beat, u32)>,
}

impl<O: Output + ?Sized> Output for Watched<'_, O> {
    fn column(&mut self, column: &top_vip::Column) {
        self.output.column(column);
    }

    fn eye(&mut self, eye: &Eye<'_>) {
        self.output.eye(eye);
    }

    fn sample(&mut self, sides: [u16; 2]) {
        self.output.sample(sides);
    }

    fn frame(&mut self, index: u64, frame: [i16; 2]) {
        self.output.frame(index, frame);
    }

    fn access(&mut self, beat: &Beat, data: u32) {
        self.access = Some((*beat, data));
    }
}

const fn kind(beat: &Beat) -> CycleKind {
    match (beat.space, beat.write.is_some()) {
        (Space::Fetch, _) => CycleKind::Fetch,
        (Space::Io, false) => CycleKind::IoRead,
        (Space::Io, true) => CycleKind::IoWrite,
        (_, false) => CycleKind::Read,
        (_, true) => CycleKind::Write,
    }
}

impl Machine {
    /// The processor with everything done that takes no time and that it
    /// owes at this clock: the end of the instruction before, the progress of
    /// a bit string, and the entry of an exception. The machine goes on in the same way from either.
    #[must_use]
    pub fn settled_cpu(&self) -> NvcCpu {
        let mut cpu = self.cpu.clone();
        loop {
            let mut next = cpu.clone();
            next.set_interrupts(self.interrupt_lines());
            match next.advance(&Wiring) {
                Event::Retired(_) | Event::StringProgress | Event::Exception(_) => cpu = next,
                _ => return cpu,
            }
        }
    }

    /// Bytes of a memory, or `None` for a pak without RAM.
    #[must_use]
    pub fn storage_len(&self, storage: Storage) -> Option<u32> {
        let len = match storage {
            Storage::Video => self.parts.vip.memory().len(),
            Storage::WorkRam => self.parts.board.ram().len(),
            Storage::PakRam => self.parts.pak.ram()?.len(),
            Storage::PakRom => self.parts.pak.rom().len(),
        };
        u32::try_from(len).ok()
    }

    /// Whether an address has memory that a debugger can change.
    pub(crate) fn writable(&self, address: u32) -> bool {
        match Storage::at(address) {
            Some((Storage::PakRam, _)) => self.parts.pak.ram().is_some(),
            Some((storage, _)) => storage != Storage::PakRom,
            None => false,
        }
    }

    /// Runs one phase and tells the observer about it, if there is one.
    pub(crate) fn probed_step<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        output: &mut impl Output,
    ) -> Event {
        if !X::OBSERVED {
            return self.step(output);
        }
        let at = self.clock * CLOCK;
        let mut watched = Watched {
            output,
            access: None,
        };
        let event = self.step(&mut watched);
        let access = watched.access;
        match event {
            Event::Instruction(pc) => run.probe(&ProbeEvent::Insn {
                master: CPU,
                pc,
                at,
            }),
            Event::Retired(retired) => {
                let sp = self.cpu.registers()[3];
                run.observe(|observer| {
                    observer.pcfx_retired(PcfxRetirement {
                        pc: retired.pc,
                        next_pc: retired.next_pc,
                        first: retired.first,
                        extension: retired.extension,
                        sp,
                        at: Time::pcfx(at),
                        backing: [None; 4],
                    });
                });
                run.probe(&ProbeEvent::InsnEnd { master: CPU, at });
            }
            Event::Exception(exception) => run.apply(
                EXCEPTION,
                &Apply {
                    source: SourceId::Master(CPU),
                    class: Class::Start,
                    at: Time::pcfx(at),
                    order: 0,
                    addr: exception.return_pc,
                    written: exception.code.into(),
                    sampled: exception.handler.unwrap_or_default(),
                    status: CycleStatus::Ok,
                },
            ),
            _ => {}
        }
        if let Some((beat, data)) = access {
            // The beat waited first, so its clock can be a later one.
            let at = self.clock * CLOCK;
            let event = ProbeEvent::After {
                master: CPU,
                addr: beat.address,
                size: match beat.width {
                    Width::Byte => Size::Byte,
                    Width::Half => Size::Word,
                    Width::Word => Size::Long,
                },
                pc: Some(beat.instruction_pc),
                data,
                kind: kind(&beat),
                at,
            };
            run.probe_committed(&event, Some(at + CLOCK - 1));
        }
        event
    }
}

/// The board's part of the kernel's stoppable driver.
pub(crate) struct Stops<'a, S> {
    pub(crate) output: &'a mut S,
}

impl<O, R, S> StopPlan<VirtualBoy, O, R> for Stops<'_, S>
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
            machine.advance(run, &mut ());
        } else {
            let mut batches = Batches::new(self.output);
            machine.advance(run, &mut batches);
            batches.finish();
        }
        Ok(())
    }

    fn equality_target(&self, _: &Machine, cut: Time) -> Option<Time> {
        let next = Time::pcfx(cut.edge + CLOCK);
        valid_cut(next).then_some(next)
    }
}
