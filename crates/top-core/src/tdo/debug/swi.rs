// SPDX-License-Identifier: MPL-2.0
//! Committed SWI observations and passive access to their live memory context.
//! See `docs/specs/3do-portfolio-os-debug.md` §§1, 3.3 and 4.

use core::convert::Infallible;

use alloc::{collections::VecDeque, string::String};

use top_bus::{
    ProbeEvent,
    av::{AudioSink, FrameSink},
    guest::GuestDiagnostic,
    tdo_observe::TdoRasterStamp,
};
use top_dspp::DsppObserver;
use top_madam::{RamAddress, RamLayout};
use top_state::Slot;
use top_time::Time;

use crate::{
    Rewind, RunOutcome, System,
    tdo::{Tdo, TdoFaultProbe, TdoMachine, bus::TdoBus},
};

use super::Tap;

/// Read-only ARM memory at a debugger cut or an in-flight SWI commit edge.
#[derive(Clone, Copy)]
pub struct ArmMemory<'a> {
    bus: &'a TdoBus,
    layout: RamLayout,
}

impl<'a> ArmMemory<'a> {
    pub(in crate::tdo) fn new(bus: &'a TdoBus) -> Self {
        Self {
            bus,
            layout: bus.madam.ram_layout(),
        }
    }

    #[must_use]
    pub const fn overlay_active(self) -> bool {
        self.bus.board.overlay_active
    }

    #[must_use]
    pub fn word(self, address: u32) -> u32 {
        self.bus.peek_word(address)
    }

    #[must_use]
    pub fn byte(self, address: u32) -> u8 {
        self.bus.peek_byte(address)
    }

    /// True if the span is mapped to fitted, consecutive bytes in DRAM.
    #[must_use]
    pub fn dram(self, address: u32, size: u32) -> bool {
        let Some(last) = size.checked_sub(1).and_then(|n| address.checked_add(n)) else {
            return false;
        };
        match (self.layout.decode(address), self.layout.decode(last)) {
            (Some(RamAddress::Dram(first)), Some(RamAddress::Dram(end))) => {
                end.checked_sub(first) == usize::try_from(size - 1).ok()
            }
            _ => false,
        }
    }

    #[must_use]
    pub fn vram(self, address: u32, size: u32) -> bool {
        size.checked_sub(1)
            .and_then(|n| address.checked_add(n))
            .is_some_and(|last| self.layout.vram_offset(last).is_some())
            && self.layout.vram_offset(address).is_some()
    }
}

impl System<Tdo> {
    #[must_use]
    pub fn tdo_arm_memory(&self) -> ArmMemory<'_> {
        ArmMemory::new(&self.machine.sys.bus)
    }
}

/// ARM SWI at the commit edge of the instruction's pipeline advance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SwiEvent {
    pub stamp: TdoRasterStamp,
    pub pc: u32,
    pub opcode: u32,
    pub args: [u32; 4],
    pub r12: u32,
}

/// Optional guest metadata resolved at the same edge as the SWI.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SwiContext {
    pub folio_name: Option<String>,
    pub function_name: Option<&'static str>,
    pub handler: Option<u32>,
    pub task: Option<(u32, Option<String>)>,
}

pub type SwiResolver = fn(ArmMemory<'_>, SwiEvent) -> SwiContext;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwiEntry {
    pub event: SwiEvent,
    pub context: SwiContext,
}

const MAX_ENTRIES: usize = 4096;

/// Bounded SWI history. A speculative pass accumulates its own batch.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SwiTrace {
    entries: VecDeque<SwiEntry>,
    dropped: u64,
}

impl SwiTrace {
    #[must_use]
    pub(super) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            dropped: 0,
        }
    }

    #[must_use]
    pub const fn entries(&self) -> &VecDeque<SwiEntry> {
        &self.entries
    }

    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }

    pub(super) fn push(&mut self, entry: SwiEntry) {
        if self.entries.len() == MAX_ENTRIES {
            self.entries.pop_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.entries.push_back(entry);
    }

    pub(super) fn append(&mut self, batch: Self) {
        self.dropped = self.dropped.saturating_add(batch.dropped);
        for entry in batch.entries {
            self.push(entry);
        }
    }
}

impl Rewind for SwiTrace {
    type Mark = Self;

    fn mark(&mut self) -> Self::Mark {
        self.clone()
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.clone_from(mark);
    }
}

struct Capture<'a> {
    trace: &'a mut SwiTrace,
    resolve: SwiResolver,
}

impl DsppObserver for Capture<'_> {
    const ENABLED: bool = true;
}

impl Tap for Capture<'_> {
    fn wants_swi(&self) -> bool {
        true
    }

    fn swi(&mut self, event: SwiEvent, memory: ArmMemory<'_>) {
        self.trace.push(SwiEntry {
            event,
            context: (self.resolve)(memory, event),
        });
    }
}

struct FaultsAndSwi<'a> {
    faults: &'a mut TdoFaultProbe,
    capture: Capture<'a>,
}

impl DsppObserver for FaultsAndSwi<'_> {
    const ENABLED: bool = true;
}

impl Tap for FaultsAndSwi<'_> {
    const FAULTS: bool = true;

    fn guest_fault(&mut self, diagnostic: GuestDiagnostic) {
        self.faults.guest_fault(diagnostic);
    }

    fn arm_probe(&mut self, event: ProbeEvent) {
        self.faults.arm_probe(event);
    }

    fn wants_swi(&self) -> bool {
        self.capture.wants_swi()
    }

    fn swi(&mut self, event: SwiEvent, memory: ArmMemory<'_>) {
        self.capture.swi(event, memory);
    }
}

impl System<Tdo> {
    /// Advance a retained interval and publish its video, indexed audio and
    /// SWI entries. Call the ordinary Play entry point for speculative runs.
    pub fn run_tdo_until_av_with_swi(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        trace: &mut SwiTrace,
        resolve: SwiResolver,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_av_with_tap(
            target,
            recovery,
            video,
            audio,
            &mut Capture { trace, resolve },
        )
    }

    /// Advance one retained interval with both passive captures enabled.
    pub fn run_tdo_until_av_with_faults_and_swi(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut TdoFaultProbe,
        (trace, resolve): (&mut SwiTrace, SwiResolver),
    ) -> RunOutcome<Infallible> {
        let mut tap = FaultsAndSwi {
            faults,
            capture: Capture { trace, resolve },
        };
        self.run_tdo_av_with_tap(target, recovery, video, audio, &mut tap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::tdo_observe::TdoRasterStamp;

    fn entry(tick: u64) -> SwiEntry {
        SwiEntry {
            event: SwiEvent {
                stamp: TdoRasterStamp {
                    tick,
                    field: 0,
                    line: 0,
                    dot: 0,
                },
                pc: 0x1000,
                opcode: 0xef01_0000,
                args: [0; 4],
                r12: 0,
            },
            context: SwiContext::default(),
        }
    }

    #[test]
    fn bounded_swi_journal_rewinds_evicted_rows_and_drop_count() {
        let cap = u64::try_from(MAX_ENTRIES).unwrap();
        let mut history = SwiTrace::new();
        for tick in 0..cap {
            history.push(entry(tick));
        }
        let mark = history.mark();
        let mut batch = SwiTrace::new();
        for tick in cap..2 * cap + 2 {
            batch.push(entry(tick));
        }
        history.append(batch);
        assert_eq!(history.entries.len(), MAX_ENTRIES);
        assert_eq!(history.dropped, cap + 2);
        assert_eq!(history.entries.front().unwrap().event.stamp.tick, cap + 2);
        history.rewind(&mark);
        assert_eq!(history, mark);
    }
}
