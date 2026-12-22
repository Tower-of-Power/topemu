// SPDX-License-Identifier: MPL-2.0
//! Memory evidence at the retained cut (ADR-0013 and ADR-0038).
//!
//! The trace preserves board order, including MARIA's equal-tick ordinals.
//! The CDL accumulates cartridge-ROM usage for the subscription, across
//! fields. A restore starts a fresh log. Each key is a byte offset into the
//! header-stripped physical payload, independent of the current bank latch.

use alloc::{collections::BTreeMap, vec::Vec};
use core::any::Any;

use top_core::{
    Time,
    a7800::{
        BoardEvent, CartridgeInspect, MariaFetchKind, MemoryLocation, MemoryRegion,
        SallyAccessKind, SallyDirection,
    },
};
use top_host_api::{
    A7800Page, A7800Probe, AppliedWrite, DebugError, LastWriter, SourceId, WriterOrigin,
};

use super::collect::{Capture, Collect, Collector as _, Mark};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

/// Independent bits, ORed when the same physical byte has multiple uses.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CdlFlags(u8);

impl CdlFlags {
    pub const CPU_OPCODE: Self = Self(1);
    pub const CPU_OPERAND: Self = Self(2);
    pub const CPU_DATA: Self = Self(4);
    pub const MARIA_DLL: Self = Self(8);
    pub const MARIA_DL: Self = Self(16);
    pub const MARIA_MAP: Self = Self(32);
    pub const MARIA_GRAPHICS: Self = Self(64);

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }
}

/// A sparse map keyed by payload offset. For display, the 16 KiB physical
/// page is `offset / 0x4000` and the byte within that page is `offset % 0x4000`.
pub type Cdl = BTreeMap<usize, CdlFlags>;

#[derive(Default)]
pub(super) struct Collector {
    trace: Capture<Event>,
    cdl: Cdl,
    lost: usize,
}

/// The ordered current-field trace, when capture is enabled.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    Some(
        &probe
            .page(A7800Page::Memory)?
            .downcast_ref::<Collector>()?
            .trace,
    )
}

/// A snapshot of CDL entries and the number of trace records dropped
/// during this subscription. Missing entries have no recorded use.
#[must_use]
pub fn cdl(probe: &dyn A7800Probe) -> Option<(Cdl, usize)> {
    let capture = probe.page(A7800Page::Memory)?.downcast_ref::<Collector>()?;
    let mut cdl = capture.cdl.clone();
    record_cdl(&mut cdl, capture.trace.events());
    Some((cdl, capture.lost.saturating_add(capture.trace.dropped())))
}

fn record_cdl(cdl: &mut Cdl, events: &[Event]) {
    for Event(event) in events {
        let (offset, use_flag) = match *event {
            BoardEvent::CpuStrobe {
                memory:
                    Some(MemoryLocation {
                        region: MemoryRegion::CartridgeRom,
                        offset,
                    }),
                proposal,
                ..
            } => {
                let flag = match proposal.kind {
                    SallyAccessKind::Opcode => CdlFlags::CPU_OPCODE,
                    SallyAccessKind::Operand => CdlFlags::CPU_OPERAND,
                    SallyAccessKind::DataRead
                    | SallyAccessKind::StackPull
                    | SallyAccessKind::Vector => CdlFlags::CPU_DATA,
                    _ => continue,
                };
                (offset, flag)
            }
            BoardEvent::DmaRead {
                access,
                target: Some(target),
                ..
            } => {
                let Some(offset) = target.cart_rom else {
                    continue;
                };
                let flag = match access.kind {
                    MariaFetchKind::Dll => CdlFlags::MARIA_DLL,
                    MariaFetchKind::Header => CdlFlags::MARIA_DL,
                    MariaFetchKind::Map => CdlFlags::MARIA_MAP,
                    MariaFetchKind::Graphics => CdlFlags::MARIA_GRAPHICS,
                };
                (offset, flag)
            }
            _ => continue,
        };
        cdl.entry(offset).or_default().0 |= use_flag.0;
    }
}

impl Collect for Event {
    const LIMIT: usize = 192 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuIssue { .. }
            | BoardEvent::CpuStrobe { .. }
            | BoardEvent::DmaRead { .. } => Some(Self(event)),
            _ => None,
        }
    }
}

impl Collector {
    pub(super) fn finish_field(&mut self) {
        record_cdl(&mut self.cdl, self.trace.events());
        self.lost = self.lost.saturating_add(self.trace.dropped());
    }
}

impl super::collect::Collector for Collector {
    type Mark = Mark;

    fn active(&self) -> bool {
        self.trace.active()
    }

    fn set_enabled(&mut self, enabled: bool, at: Time) {
        if enabled {
            self.trace.set_enabled(true, at);
        } else {
            *self = Self::default();
        }
    }

    fn page(&self) -> Option<&dyn Any> {
        self.active().then_some(self)
    }

    fn clear(&mut self, at: Time) {
        self.trace.clear(at);
    }

    fn record(&mut self, event: BoardEvent) {
        self.trace.record(event);
    }

    fn mark(&self) -> Self::Mark {
        self.trace.mark()
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.trace.rewind(mark);
    }
}

impl Collector {
    pub(super) fn reset_history(&mut self) {
        self.cdl.clear();
        self.lost = 0;
    }
}

/// Logical PC paired with the physical backing at the completed opcode fetch.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Pc {
    pub address: u16,
    pub memory: Option<MemoryLocation>,
}

#[derive(Default)]
pub struct ProfileRow {
    pub instructions: u64,
    pub ticks: u64,
}

/// Elapsed board time between completed opcode fetches is charged to the
/// preceding instruction's active function. The final partial interval is
/// omitted. JSR and RTS delimit calls. Interrupt/reset vectors abandon the
/// inferred stack because capture may start partway through an entry.
#[must_use]
pub fn profile(trace: &Capture<Event>) -> BTreeMap<Pc, ProfileRow> {
    let mut rows = BTreeMap::<Pc, ProfileRow>::new();
    let mut stack = Vec::<(Pc, u16)>::new();
    let mut previous: Option<(u64, Pc, u16, u8)> = None;
    let mut root = None;
    for Event(event) in trace.events() {
        let BoardEvent::CpuStrobe {
            at,
            proposal,
            data,
            memory,
            ..
        } = *event
        else {
            continue;
        };
        if proposal.kind == SallyAccessKind::Vector {
            stack.clear();
            root = None;
            previous = previous.map(|(at, pc, address, _)| (at, pc, address, 0));
        }
        if proposal.kind != SallyAccessKind::Opcode {
            continue;
        }
        let pc = Pc {
            address: proposal.logical_address,
            memory,
        };
        if let Some((tick, function, address, opcode)) = previous {
            rows.entry(function).or_default().ticks += at - tick;
            if opcode == 0x20 {
                stack.push((pc, address.wrapping_add(3)));
            } else if opcode == 0x60 {
                if let Some(index) = stack.iter().rposition(|&(_, ret)| ret == pc.address) {
                    stack.truncate(index);
                } else {
                    stack.clear();
                }
            }
        }
        let entry = *root.get_or_insert(pc);
        let function = stack.last().map_or(entry, |&(entry, _)| entry);
        rows.entry(function).or_default().instructions += 1;
        previous = Some((at, function, pc.address, data));
    }
    rows
}

/// Last captured SALLY write to a physical byte.
#[must_use]
pub fn physical_writer(
    trace: &Capture<Event>,
    cut: Time,
    location: MemoryLocation,
) -> Option<LastWriter> {
    last_writer(trace, cut, Some(location), 0).ok()
}

/// Last observed SALLY write to a physical byte, or to the exact logical
/// address when `physical` is absent. Dropped records end coverage.
pub(super) fn last_writer(
    trace: &Capture<Event>,
    cut: Time,
    physical: Option<MemoryLocation>,
    address: u16,
) -> Result<LastWriter, DebugError> {
    let from = trace.since().ok_or(DebugError::Unavailable)?;
    let through = if trace.dropped() == 0 {
        cut
    } else {
        Time::a7800(
            trace
                .events()
                .last()
                .ok_or(DebugError::Unavailable)?
                .0
                .edge(),
        )
    };
    let mut pc = None;
    let mut writer = None;
    for Event(event) in trace.events() {
        let BoardEvent::CpuStrobe {
            at,
            proposal,
            data,
            memory,
            ..
        } = *event
        else {
            continue;
        };
        if proposal.kind == SallyAccessKind::Opcode {
            pc = Some(proposal.logical_address);
        }
        if proposal.kind == SallyAccessKind::Vector {
            pc = None;
        }
        if matches!(proposal.direction, SallyDirection::Write(_))
            && physical.map_or(proposal.logical_address == address, |loc| {
                Some(loc) == memory
            })
        {
            writer = Some(AppliedWrite {
                origin: pc.map_or(WriterOrigin::Unknown, |pc| WriterOrigin::Instruction {
                    pc: pc.into(),
                }),
                source: SourceId(0),
                lanes: 1,
                value: data.into(),
                at: Time::a7800(at),
            });
        }
    }
    Ok(writer.map_or(
        LastWriter::UnknownBeforeCoverage { from, through },
        |write| LastWriter::Covered {
            from,
            through,
            write,
        },
    ))
}

impl super::A7800Session {
    /// Read-only cartridge mapping and storage inspection at the retained cut.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_cartridge(&self) -> Result<&dyn CartridgeInspect, DebugError> {
        self.admit_debug()?;
        Ok(self.system.a7800_cartridge())
    }

    /// The installed BIOS physical ROM.
    ///
    /// # Errors
    /// Refuses debug access under an integrity claim.
    pub fn a7800_debug_bios(&self) -> Result<&[u8], DebugError> {
        self.admit_debug()?;
        Ok(self.system.a7800_bios_rom())
    }
}
