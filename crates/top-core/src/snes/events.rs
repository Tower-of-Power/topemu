// SPDX-License-Identifier: MPL-2.0
//! Passive SNES raster observations for the native debugger (#957).
//!
//! | Ports or engine | Observed effects |
//! |---|---|
//! | $2100–$2133 | Physical PPU writes |
//! | $4016, $4200–$420D | S-CPU I/O writes |
//! | $2140–$217F (4-byte mirrors of $2140–$2143), S-SMP $F4–$F7 | APU communication port strobes |
//! | $2137, $4201.7, external input | Counter latches |
//! | $4210, $4211 and CPU I/O timer | Interrupt assertions and acknowledgments |
//! | DMA and HDMA | Physical read and write beats, with channel state |
//!
//! 1. Board events use the beam after autonomous PPU work for the same
//!    master edge. S-SMP accesses use the last committed beam because the
//!    APU runs before master work at tied edges (implemented ordering [1]).
//! 2. Field size and parity come from the raster, including the interlace
//!    latch at the end of line zero (implemented behavior [2]).
//! 3. Capture consumes the existing strobes and I/O transitions. It adds no
//!    reads, writes or timing changes to the machine. Hardware uncertainties
//!    remain those of the underlying scheduler and chips.
//!
//! [1] `crates/top-core/src/snes/scheduler.rs:859`.
//! [2] `crates/top-sppu/src/raster.rs:99`.

use alloc::vec::Vec;

use super::{
    BusBeat, DmaChannel, Machine, SpcCycle,
    io::Io,
    machine::{offset, system_bank},
    ppu::Raster,
    witness::BusSource,
};
use top_time::Time;

/// Field geometry and position at the observed edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventBeam {
    pub field: u64,
    pub odd: bool,
    pub interlace: bool,
    pub lines: u16,
    pub line: u16,
    pub dot: u16,
    pub h_clock: u16,
}

/// Source of a physical counter latch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LatchSource {
    Slhv,
    Wrio,
    External,
}

/// CPU or DMA engine responsible for a bus access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventOrigin {
    Cpu(Option<u32>),
    Smp(u16),
    Dma {
        source: BusSource,
        channel: Option<DmaChannel>,
    },
}

/// One register access or physical bus beat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventAccess {
    pub address: u32,
    pub value: u8,
    pub write: bool,
    pub origin: EventOrigin,
}

/// Kind of committed raster observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RasterEventKind {
    FieldStart,
    FieldTiming,
    Reset,
    Ppu(EventAccess),
    Io(EventAccess),
    ApuPort(EventAccess),
    Dma(EventAccess),
    NmiAssert(Option<EventAccess>),
    IrqAssert,
    NmiAck(EventAccess),
    IrqAck(EventAccess),
    Latch {
        source: LatchSource,
        access: Option<EventAccess>,
    },
}

/// A committed observation, expressed in the exact scheduler time domain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RasterEvent {
    pub at: Time,
    pub beam: EventBeam,
    pub kind: RasterEventKind,
}

impl EventBeam {
    #[must_use]
    pub(super) fn new(raster: Raster, pal: bool) -> Self {
        Self {
            field: raster.frame,
            odd: raster.field,
            interlace: raster.interlace,
            lines: raster.lines(pal),
            line: raster.v,
            dot: raster.dot(),
            h_clock: raster.h,
        }
    }

    #[must_use]
    pub(super) const fn event(self, at: Time, kind: RasterEventKind) -> RasterEvent {
        RasterEvent {
            at,
            beam: self,
            kind,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EventIo {
    wrio: u8,
    nmi: bool,
    nmi_pending: bool,
    irq: bool,
}

impl From<&Io> for EventIo {
    fn from(io: &Io) -> Self {
        Self {
            wrio: io.wrio,
            nmi: io.nmi,
            nmi_pending: io.nmi_pending,
            irq: io.irq,
        }
    }
}

impl Machine {
    #[must_use]
    pub(super) fn event_beam(&self) -> EventBeam {
        EventBeam::new(self.state.raster, self.board.pal())
    }

    #[must_use]
    pub(super) fn spc_port_event(&self, at: Time, cycle: SpcCycle, pc: u16) -> Option<RasterEvent> {
        let (address, value, write) = match cycle {
            SpcCycle::Read(address, value) => (address, value, false),
            SpcCycle::Write(address, value) => (address, value, true),
            SpcCycle::Internal => return None,
        };
        (0xf4..=0xf7).contains(&address).then(|| {
            self.event_beam().event(
                at,
                RasterEventKind::ApuPort(EventAccess {
                    address: u32::from(address),
                    value,
                    write,
                    origin: EventOrigin::Smp(pc),
                }),
            )
        })
    }

    #[allow(clippy::similar_names)]
    pub(super) fn emit_bus_events(
        &self,
        beat: BusBeat,
        before: EventIo,
        events: &mut Vec<RasterEvent>,
    ) {
        let reg = offset(beat.address);
        let mmio = system_bank(beat.address);
        if !(beat.dma || mmio && matches!(reg, 0x2100..=0x217f | 0x4016 | 0x4200..=0x4211)) {
            return;
        }
        let origin = if beat.dma {
            EventOrigin::Dma {
                source: beat.source,
                channel: beat.dma_channel,
            }
        } else {
            let state = &self.state;
            let pc = if beat.kind == Some(super::CpuCycleKind::ValidProgramFetch) {
                Some(beat.address)
            } else {
                state
                    .instruction_active
                    .then(|| state.cpu.instruction_address())
            };
            EventOrigin::Cpu(pc)
        };
        let access = EventAccess {
            address: beat.address,
            value: beat.data,
            write: beat.write,
            origin,
        };
        let beam = self.event_beam();
        let mut emit = |kind| events.push(beam.event(beat.at, kind));
        if beat.dma {
            emit(RasterEventKind::Dma(access));
        }
        if !mmio {
            return;
        }
        match (beat.write, reg) {
            (true, 0x2100..=0x2133) if beat.raster_write.is_some() => {
                emit(RasterEventKind::Ppu(access));
            }
            (_, 0x2140..=0x217f) => emit(RasterEventKind::ApuPort(access)),
            (true, 0x4016 | 0x4200..=0x420d) => emit(RasterEventKind::Io(access)),
            _ => {}
        }
        let io = &self.state.io;
        match (beat.write, reg) {
            (false, 0x2137) if before.wrio & 0x80 != 0 => emit(RasterEventKind::Latch {
                source: LatchSource::Slhv,
                access: Some(access),
            }),
            (true, 0x4201) if before.wrio & !io.wrio & 0x80 != 0 => {
                emit(RasterEventKind::Latch {
                    source: LatchSource::Wrio,
                    access: Some(access),
                });
            }
            (false, 0x4210) if before.nmi && !io.nmi => emit(RasterEventKind::NmiAck(access)),
            (false, 0x4211) | (true, 0x4200) if before.irq && !io.irq => {
                emit(RasterEventKind::IrqAck(access));
            }
            _ => {}
        }
        if beat.write && reg == 0x4200 && !before.nmi_pending && io.nmi_pending {
            emit(RasterEventKind::NmiAssert(Some(access)));
        }
    }
}
