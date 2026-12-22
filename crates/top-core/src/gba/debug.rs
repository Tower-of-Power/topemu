// SPDX-License-Identifier: MPL-2.0
//! Immutable debugger views and the stopped-cut mutation path.

use alloc::vec::Vec;
use top_agb_ppu::ports::VideoSpace;
use top_arm::gba::GbaSnapshot;
use top_bus::arm::ArmDebugEvent;
use top_bus::{CycleKind, CycleReq, ProbeEvent, Size};

use super::{Gba, GbaCut, RunError, Sound, System};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaRegion {
    Bios,
    Ewram,
    Iwram,
    Palette,
    Vram,
    Oam,
    Rom,
    Io,
}

/// A physical WRAM range restored on each retained field edge. The data is
/// borrowed from the debugger workspace and never becomes part of a savestate.
pub struct GbaRamFreeze<'a> {
    pub region: GbaRegion,
    pub offset: usize,
    pub bytes: &'a [u8],
}

pub enum GbaDebugView<'a> {
    /// Physical bytes, without CPU mirrors, protection or bus-lane rules.
    Raw(&'a [u8]),
    Io(GbaIoView<'a>),
}

pub struct GbaIoView<'a>(&'a super::board::Machine, GbaCut);

impl GbaIoView<'_> {
    /// CPU-effective I/O at the frozen cut, including open lanes.
    #[must_use]
    pub fn read(&self, offset: u16, size: Size) -> u32 {
        self.0.peek(self.1, 0x0400_0000 | u32::from(offset), size)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekError {
    WrongCut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaDebugWrite {
    pub address: u32,
    pub size: Size,
    pub value: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MutationError {
    WrongCut,
    NoAdmission,
    AlreadyQueued,
    TerminalCut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GbaWriter {
    Arm,
    Dma(u8),
    Prefetch,
    Debugger,
    Cheat,
    Freeze,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaWait {
    Internal,
    Ewram,
    GamePak,
    Turnaround,
    Prefetch,
    Video,
    WramLocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaBeat {
    pub at: GbaCut,
    pub grant: GbaCut,
    pub seat: super::SeatId,
    pub writer: GbaWriter,
    pub sequence: u32,
    pub address: u32,
    /// Backing WRAM bank after address decoding.
    pub ram: Option<GbaRegion>,
    pub size: Size,
    pub lanes: u8,
    pub kind: CycleKind,
    pub requested_sequential: bool,
    pub effective_sequential: bool,
    pub wait: GbaWait,
    pub data: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaGrant {
    pub writer: GbaWriter,
    pub request: CycleReq,
    pub grant: GbaCut,
    pub end: Option<GbaCut>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaEvent {
    /// An actual device edge, independent of interrupt enable.
    Peripheral {
        at: GbaCut,
        kind: PeripheralEdge,
    },
    /// CPU logical events, with reference timestamps.
    Arm {
        at: GbaCut,
        event: ProbeEvent,
        committed: bool,
    },
    Flow {
        at: GbaCut,
        clock: u64,
        event: ArmDebugEvent,
        committed: bool,
    },
    Retired {
        at: GbaCut,
        clock: u64,
    },
    Grant(GbaGrant),
    /// ARM fetch served by the Game Pak prefetch queue or its in-flight fill.
    PrefetchDemand {
        at: GbaCut,
        cycles: u64,
        buffered: bool,
    },
    /// Physical beat about to sample or write its endpoint.
    BeforeBeat(GbaBeat),
    /// A physical video-bank grant attempt denied by a PPU sample.
    VideoRetry(GbaBeat),
    Beat(GbaBeat),
    /// Committed peripheral IRQ request, before publication latency.
    IrqRequest {
        at: GbaCut,
        bits: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeripheralEdge {
    HBlank,
    Timer { channel: u8, fifo_requests: u8 },
}

impl GbaEvent {
    #[must_use]
    pub const fn at(self) -> GbaCut {
        match self {
            Self::Arm { at, .. }
            | Self::Flow { at, .. }
            | Self::PrefetchDemand { at, .. }
            | Self::Retired { at, .. }
            | Self::IrqRequest { at, .. }
            | Self::Peripheral { at, .. } => at,
            Self::BeforeBeat(beat) | Self::VideoRetry(beat) | Self::Beat(beat) => beat.at,
            Self::Grant(receipt) => receipt.grant,
        }
    }

    #[must_use]
    pub const fn committed(self) -> bool {
        match self {
            Self::Arm { committed, .. } | Self::Flow { committed, .. } => committed,
            Self::BeforeBeat(_) => false,
            _ => true,
        }
    }

    pub(super) const fn rank(self) -> (GbaWriter, u8) {
        match self {
            Self::Arm {
                committed: false, ..
            }
            | Self::Flow {
                committed: false, ..
            } => (GbaWriter::Arm, 0),
            Self::BeforeBeat(beat) | Self::VideoRetry(beat) => (beat.writer, 1),
            Self::Beat(beat) => (beat.writer, 2),
            Self::Arm { .. } | Self::Flow { .. } => (GbaWriter::Arm, 3),
            Self::Retired { .. } => (GbaWriter::Arm, 4),
            Self::IrqRequest { .. } | Self::Peripheral { .. } => (GbaWriter::Prefetch, 5),
            Self::Grant(receipt) => (receipt.writer, 6),
            Self::PrefetchDemand { .. } => (GbaWriter::Arm, 2),
        }
    }

    pub(super) fn arm(
        event: ProbeEvent,
        committed_here: bool,
        power: super::power::Power,
    ) -> Option<Self> {
        let (edge, committed, converted) = match event {
            ProbeEvent::Before {
                master,
                addr,
                kind,
                at,
            } => (
                at,
                false,
                ProbeEvent::Before {
                    master,
                    addr,
                    kind,
                    at: power.edge(at),
                },
            ),
            ProbeEvent::After {
                master,
                addr,
                size,
                kind,
                pc,
                data,
                at,
            } => (
                at,
                true,
                ProbeEvent::After {
                    master,
                    addr,
                    size,
                    kind,
                    pc,
                    data,
                    at: power.edge(at),
                },
            ),
            ProbeEvent::Insn { master, pc, at } => (
                at,
                false,
                ProbeEvent::Insn {
                    master,
                    pc,
                    at: power.edge(at),
                },
            ),
            ProbeEvent::Accept { master, kind, at } => (
                at,
                true,
                ProbeEvent::Accept {
                    master,
                    kind,
                    at: power.edge(at),
                },
            ),
            ProbeEvent::HandlerEntry { master, pc, at } => (
                at,
                false,
                ProbeEvent::HandlerEntry {
                    master,
                    pc,
                    at: power.edge(at),
                },
            ),
            _ => return None,
        };
        Some(Self::Arm {
            at: GbaCut::new(power.edge(edge)),
            event: converted,
            committed: committed || committed_here,
        })
    }
}

/// A stoppable run queries stop policy during discovery and sends observations
/// only on the accepted replay. Discovery callbacks should be repeatable.
pub trait GbaProbeSink {
    /// Change this revision when the stop rules change. A workspace uses it
    /// to scope one-use resume keys to the same set of rules.
    fn rules_revision(&self) -> u64 {
        0
    }

    /// The pending event at the previous stop has now entered the prefix.
    fn resumed(&mut self, event: GbaEvent) {
        self.committed(event);
    }

    fn should_stop(&mut self, _event: GbaEvent) -> bool {
        false
    }

    fn committed(&mut self, _event: GbaEvent) {}

    fn audio_monitor(&self) -> bool {
        false
    }

    fn monitor_audio_edge(
        &mut self,
        _at: GbaCut,
        _sound: &Sound,
        _pwm: Option<super::sound::MonitorPwm>,
    ) {
    }

    fn raster_capture(&self) -> bool {
        false
    }

    /// Events at the accepted scheduler edge, with the oscillator raster
    /// after device settlement. Reference time may include STOP intervals.
    fn raster_events(&mut self, _field: u64, _line: u8, _cycle: u16, _events: &[GbaEvent]) {}
}

#[derive(Debug)]
pub struct GbaStop {
    pub cut: GbaCut,
    pub reasons: Vec<GbaEvent>,
    pub access: Option<GbaGrant>,
}

impl System<Gba> {
    #[must_use]
    pub fn gba_cpu(&self) -> GbaSnapshot {
        let mut snapshot = self.machine.sys.cpu.snapshot();
        if let Some(request) = &mut snapshot.pending {
            request.request =
                top_time::Time::gba(self.machine.sys.firmware.power.edge(request.request.edge));
        }
        snapshot
    }

    /// Frozen PPU latches and physical-memory decoders.
    #[must_use]
    pub const fn gba_ppu(&self) -> &top_agb_ppu::AgbPpu {
        &self.machine.sys.devices.ppu
    }

    /// Board sound for observers: per-channel stems, FIFO levels and the PSG.
    #[must_use]
    pub const fn gba_sound(&self) -> &Sound {
        &self.machine.sys.devices.sound
    }

    /// Saved context for attaching an observer during a held transaction.
    #[must_use]
    pub fn gba_pending_grant(&self) -> Option<GbaGrant> {
        self.machine.sys.grant()
    }

    #[must_use]
    pub fn debug_view(&self, region: GbaRegion) -> GbaDebugView<'_> {
        let m = &self.machine.sys;
        GbaDebugView::Raw(match region {
            GbaRegion::Bios => &m.bios,
            GbaRegion::Ewram => m.ewram.bytes(),
            GbaRegion::Iwram => m.iwram.bytes(),
            GbaRegion::Palette => m.devices.ppu.video_memory(VideoSpace::Palette),
            GbaRegion::Vram => m.devices.ppu.video_memory(VideoSpace::Vram),
            GbaRegion::Oam => m.devices.ppu.video_memory(VideoSpace::Oam),
            GbaRegion::Rom => m.devices.cart.bytes(),
            GbaRegion::Io => return GbaDebugView::Io(GbaIoView(m, self.gba_cut())),
        })
    }

    /// Backing WRAM bank for the current CPU mapping.
    #[must_use]
    pub fn gba_debug_ram_region(&self, address: u32) -> Option<GbaRegion> {
        self.machine.sys.debug_ram_region(address)
    }

    /// # Errors
    /// The requested view must name the current canonical cut.
    pub fn debug_peek(&self, at: GbaCut, addr: u32, width: Size) -> Result<u32, PeekError> {
        if at != self.gba_cut() {
            return Err(PeekError::WrongCut);
        }
        Ok(self.machine.sys.peek(at, addr, width))
    }

    /// Admit writes at a host-paused canonical Exact cut.
    ///
    /// # Errors
    /// The machine must be at the named non-terminal cut.
    pub fn debug_pause(&mut self, at: GbaCut) -> Result<(), MutationError> {
        if at != self.gba_cut() || self.machine.canonical().is_err() {
            return Err(MutationError::WrongCut);
        }
        if at.edge() == u64::MAX {
            return Err(MutationError::TerminalCut);
        }
        self.machine.sys.mutation_admitted = true;
        Ok(())
    }

    /// # Errors
    /// Refuses unadmitted cuts, in-flight instructions and invalid register edits.
    pub fn debug_poke_arm(
        &mut self,
        at: GbaCut,
        values: &[Option<u32>; 17],
    ) -> Result<(), MutationError> {
        if at != self.gba_cut() {
            return Err(MutationError::WrongCut);
        }
        if !self.machine.sys.mutation_admitted {
            return Err(MutationError::NoAdmission);
        }
        if !self.machine.sys.cpu.debug_poke(values) {
            return Err(MutationError::NoAdmission);
        }
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Admit debugger mutations after a stopped run resumes to a canonical cut.
    ///
    /// # Errors
    /// A mutation needs a live current cut and Exact admission.
    pub fn debug_write(&mut self, at: GbaCut, write: GbaDebugWrite) -> Result<(), MutationError> {
        if at != self.gba_cut() {
            return Err(MutationError::WrongCut);
        }
        if at.edge() == u64::MAX {
            return Err(MutationError::TerminalCut);
        }
        if !self.machine.sys.mutation_admitted {
            return Err(MutationError::NoAdmission);
        }
        if self.machine.sys.board.mutation.is_some() {
            return Err(MutationError::AlreadyQueued);
        }
        self.machine.sys.board.mutation = Some(super::board::Mutation {
            edge: at.edge(),
            address: write.address,
            size: write.size,
            value: write.value,
        });
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }
}

impl From<top_state::StateError> for RunError {
    fn from(error: top_state::StateError) -> Self {
        Self::State(error)
    }
}

/// Snapshot of board engine latches. Programmed values and transfer cursors
/// are both visible even where the CPU register is write-only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaDmaLatches {
    pub source: u32,
    pub destination: u32,
    pub count: u16,
    pub control: u16,
    pub current_source: u32,
    pub current_destination: u32,
    pub remaining: u32,
    pub ready: Option<u64>,
    pub runnable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaEngineLatches {
    pub waitcnt: u16,
    pub prefetch_head: u32,
    pub prefetch_fill: u32,
    pub prefetch_count: u8,
    pub prefetch_width: u8,
    pub prefetch_remaining: u8,
    pub prefetch_force_n: bool,
    pub dma: [GbaDmaLatches; 4],
    pub dma_owner: Option<u8>,
    /// Current count, reload and control, in channel order.
    pub timers: [(u16, u16, u8); 4],
}

impl System<Gba> {
    /// Frozen board engine latches at this cut.
    #[must_use]
    pub fn gba_engines(&self) -> GbaEngineLatches {
        let m = &self.machine.sys;
        let prefetch = m.board.prefetch;
        let cycle = m.devices.ppu.settled_cycle().0;
        GbaEngineLatches {
            waitcnt: m.board.waitcnt,
            prefetch_head: prefetch.head,
            prefetch_fill: prefetch.fill,
            prefetch_count: prefetch.count,
            prefetch_width: prefetch.width,
            prefetch_remaining: prefetch.remaining,
            prefetch_force_n: prefetch.force_n,
            dma: m.dma.channels.map(|ch| GbaDmaLatches {
                source: ch.sad,
                destination: ch.dad,
                count: ch.count,
                control: ch.control,
                current_source: ch.source,
                current_destination: ch.dest,
                remaining: ch.remaining,
                ready: ch.ready,
                runnable: ch.runnable,
            }),
            dma_owner: m.dma.unit,
            timers: m
                .timers
                .channels
                .map(|tm| (tm.sample(cycle), tm.reload, tm.control)),
        }
    }
}
