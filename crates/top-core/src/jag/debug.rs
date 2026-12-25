// SPDX-License-Identifier: MPL-2.0
//! Jaguar debugger projections. The scheduler owns exclusive cuts and keeps
//! observations outside the machine image.

use alloc::vec::Vec;
use top_bus::{CycleKind, CycleStatus, ProbeEvent, observe::RegisterSample};
use top_time::Time;

pub use top_bus::{InputKind, av::jag::JagSample};
pub use top_jrisc::Cpu as RiscCpu;
pub use top_jrisc::{Decoded, Disassembly, Op, Variant, decode, disassemble};
pub use top_tom::{
    blitter::Slot as BlitSlot,
    colour,
    op::Stage as OpStage,
    raster::{Bank, Raster},
};

pub use super::machine::{BLITTER, CPU, DSP, GPU, OP, REFRESH};
use super::{
    Jag, JagMachine,
    board::{DRAM_MASK, risc_local},
    bus::Target,
    cd_bios::Watch,
};
use crate::{System, exec::Execution};

/// A completed logical operand or one applied physical DRAM beat.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugAccess {
    pub master: u8,
    pub address: u32,
    pub width: u8,
    pub lanes: u8,
    pub kind: CycleKind,
    pub data: u64,
    pub status: CycleStatus,
    pub sequence: Option<u32>,
    pub pc: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugEvent {
    Cpu(ProbeEvent),
    CpuBoundary {
        at: u64,
        commit: u64,
        handler: Option<u32>,
    },
    Reset,
    /// Stereo frame latched by Jerry before the output resampler.
    I2sOutput([i16; 2]),
    /// Audio frame put on the expansion serial input by the drive.
    CdAudio([i16; 2]),
    DsaCommand(u16),
    DsaReply(u16),
    /// The 68000 starts at a CD BIOS entry or at a call's return address.
    CdBios(super::cd_bios::Instruction),
    CdSector {
        disc: Option<u16>,
        frame: u32,
        readable: bool,
    },
    GuestFault(top_bus::guest::GuestDiagnostic),
    FieldStart,
    FieldEnd {
        end: u64,
    },
    BusGrant {
        master: u8,
        request: u64,
    },
    BusRelease {
        end: u64,
    },
    /// Masters with ready requests still queued after arbitration.
    BusWaiting {
        mask: u8,
    },
    /// A DRAM beat selected a different row in its bank.
    BusPage {
        bank: u8,
        row: u32,
        address: u32,
    },
    RiscStart {
        variant: Variant,
        pc: u32,
        word: u16,
    },
    RiscRetire {
        variant: Variant,
        pc: u32,
        branch: bool,
    },
    RiscIrq {
        variant: Variant,
        source: u8,
    },
    RiscHandler {
        variant: Variant,
        pc: u32,
    },
    RiscOperand {
        variant: Variant,
        pc: u32,
        logical: u32,
        address: u32,
        kind: CycleKind,
        width: u8,
    },
    CpuWriteIssue {
        sequence: u32,
        pc: Option<u32>,
    },
    AccessStart(DebugAccess),
    Access(DebugAccess),
    /// A JRISC operand with its bus address. The session joins its logical
    /// address from the corresponding operand issue.
    RiscAccess(DebugAccess),
    DramWrite {
        access: DebugAccess,
        lanes: u8,
    },
    /// The OP latched a display start. A previous pass has already ended.
    OpPass {
        vc: u16,
        hc: u16,
        olp: u32,
        vmode: u16,
    },
    /// One phrase the OP read or wrote back. `next` is the header address
    /// the list continues at when this phrase finished an object. `taken`
    /// marks a type-3 header whose condition held.
    OpPhrase {
        stage: OpStage,
        address: u32,
        data: u64,
        next: Option<u32>,
        taken: bool,
    },
    /// One native word the OP stored in the line buffer.
    OpWrite {
        word: u16,
        value: u16,
    },
    /// `cut_off` is set when the next display start stopped an unfinished list.
    OpPassEnd {
        cut_off: bool,
    },
    /// A blitter command launched. Its registers follow in the same phase.
    BlitStart {
        vc: u16,
        hc: u16,
    },
    /// One programmed longword at launch, by offset from `$F02200` / 4.
    BlitRegister {
        index: u8,
        value: u32,
    },
    /// The bus retired one of the running command's transfers.
    BlitTransfer {
        slot: BlitSlot,
        address: u32,
        width: u8,
    },
    /// The running command ended. `aborted` marks a `B_STOP` ABORT.
    BlitEnd {
        aborted: bool,
    },
    /// Tom interrupt sources raised at this tick, as INT1 bits.
    TomIrq {
        sources: u8,
        hc: u16,
        vc: u16,
    },
}

/// A phase can be inspected at the current cut before it is retained.
/// A returned stop edge may be this phase's edge or a later boundary.
pub trait Debugger {
    fn audio_enabled(&self) -> bool {
        false
    }

    fn cd_enabled(&self) -> bool {
        false
    }

    /// Trace CD BIOS calls, given the return addresses of the open ones.
    fn cd_bios_returns(&self) -> Option<Vec<u32>> {
        None
    }

    fn faults_enabled(&self) -> bool {
        false
    }

    fn bus_timeline_enabled(&self) -> bool {
        false
    }

    fn load_enabled(&self) -> bool {
        false
    }

    fn check(&mut self, at: u64, events: &[DebugEvent]) -> Option<u64>;
    fn retain(&mut self, at: u64, events: &[DebugEvent]);
}

pub(super) trait Capture {
    fn faults_enabled(&self) -> bool {
        false
    }

    fn bus_timeline_enabled(&self) -> bool {
        false
    }

    fn bus_waiting(&mut self, _mask: u8) {}

    /// Whether to sample the 68000 registers before the instruction at `pc`.
    fn wants_registers(&self, _pc: u32) -> bool {
        false
    }

    fn registers(&mut self, _sample: RegisterSample) {}

    const ENABLED: bool;
    fn push(&mut self, event: DebugEvent);
    fn audio_enabled(&self) -> bool {
        false
    }

    fn cd_enabled(&self) -> bool {
        false
    }

    fn load_enabled(&self) -> bool {
        false
    }
}

impl Capture for () {
    const ENABLED: bool = false;

    fn push(&mut self, _: DebugEvent) {}
}

struct DeviceEvents {
    audio: bool,
    cd: bool,
}

struct Phase {
    events: Vec<DebugEvent>,
    load: bool,
    devices: DeviceEvents,
    faults: bool,
    bus_timeline: bool,
    waiting: Option<u8>,
    cd_bios: Option<Watch>,
}

impl Capture for Phase {
    fn faults_enabled(&self) -> bool {
        self.faults
    }

    fn bus_timeline_enabled(&self) -> bool {
        self.bus_timeline
    }

    fn bus_waiting(&mut self, mask: u8) {
        if self.waiting != Some(mask) {
            self.waiting = Some(mask);
            self.push(DebugEvent::BusWaiting { mask });
        }
    }

    fn wants_registers(&self, pc: u32) -> bool {
        self.cd_bios.as_ref().is_some_and(|watch| watch.wants(pc))
    }

    fn registers(&mut self, sample: RegisterSample) {
        if let Some(watch) = &mut self.cd_bios {
            watch.sample(sample);
        }
    }

    const ENABLED: bool = true;

    fn audio_enabled(&self) -> bool {
        self.devices.audio
    }

    fn cd_enabled(&self) -> bool {
        self.devices.cd
    }

    fn push(&mut self, event: DebugEvent) {
        if matches!(event, DebugEvent::Reset) {
            self.waiting = None;
        }
        self.events.push(event);
    }

    fn load_enabled(&self) -> bool {
        self.load
    }
}

const fn risc_master(variant: Variant) -> u8 {
    match variant {
        Variant::Gpu => GPU,
        Variant::Dsp => DSP,
    }
}

pub(super) fn observe_field<D: Capture>(
    debug: &mut D,
    raster: &top_tom::raster::Raster,
    at: u64,
    period: u64,
) {
    if D::ENABLED {
        let end = super::bus::deadline(at, 1, period);
        let (started, ended) = raster.field_edges(at, end);
        if started {
            debug.push(DebugEvent::FieldStart);
        }
        if ended {
            debug.push(DebugEvent::FieldEnd { end });
        }
    }
}

pub(super) fn observe_risc(
    debug: &mut impl Capture,
    variant: Variant,
    tick: top_jrisc::Tick,
    trace: top_jrisc::DebugTick,
) {
    if debug.faults_enabled() {
        super::faults::risc(debug, variant, trace);
    }
    let master = risc_master(variant);
    if let Some(pc) = trace.handler {
        debug.push(DebugEvent::RiscHandler { variant, pc });
    }
    if let Some((pc, address, data)) = trace.matrix_read {
        let access = DebugAccess {
            master,
            address,
            width: 4,
            lanes: 0xf0,
            kind: top_bus::CycleKind::Read,
            data: u64::from(data),
            status: top_bus::CycleStatus::Ok,
            sequence: None,
            pc: Some(pc),
        };
        debug.push(DebugEvent::AccessStart(access));
        debug.push(DebugEvent::Access(access));
    }
    if let Some(transfer) = tick
        .transfer
        .filter(|transfer| transfer.kind != top_jrisc::Kind::Fetch)
    {
        if transfer.seq.is_none() {
            let width = transfer.width as u8;
            debug.push(DebugEvent::RiscAccess(DebugAccess {
                master,
                address: transfer.address,
                width,
                lanes: u8::MAX << (8 - width),
                kind: super::bus::risc_kind(transfer.kind),
                data: transfer.data,
                status: top_bus::CycleStatus::Ok,
                sequence: None,
                pc: trace.transfer_pc,
            }));
        }
        if transfer.kind == top_jrisc::Kind::Write
            && let Some(pc) = trace.transfer_pc
        {
            debug.push(DebugEvent::RiscRetire {
                variant,
                pc,
                branch: false,
            });
        }
    }
    if let Some(commit) = tick.commit {
        debug.push(DebugEvent::RiscRetire {
            variant,
            pc: commit.pc,
            branch: false,
        });
    }
    if let Some(source) = tick.interrupt {
        debug.push(DebugEvent::RiscIrq { variant, source });
    }
    if let Some((pc, word)) = trace.start {
        debug.push(DebugEvent::RiscStart { variant, pc, word });
        if let Some((logical, address, kind, width)) = trace.operand {
            debug.push(DebugEvent::RiscOperand {
                variant,
                pc,
                logical,
                address,
                kind: super::bus::risc_kind(kind),
                width: width as u8,
            });
        }
        if trace.immediate_retirement {
            debug.push(DebugEvent::RiscRetire {
                variant,
                pc,
                branch: trace.branch_with_slot,
            });
        }
    }
}

impl JagMachine {
    pub(super) fn discover(
        &mut self,
        run: &mut Execution<'_, crate::Play>,
        from: u64,
        debugger: &mut impl Debugger,
    ) -> (u64, bool) {
        self.av.begin_pass();
        let mut cursor = from;
        let mut phase = Phase {
            events: Vec::new(),
            load: debugger.load_enabled(),
            devices: DeviceEvents {
                audio: debugger.audio_enabled(),
                cd: debugger.cd_enabled(),
            },
            faults: debugger.faults_enabled(),
            bus_timeline: debugger.bus_timeline_enabled(),
            waiting: None,
            cd_bios: debugger
                .cd_bios_returns()
                .filter(|_| self.board.cd.is_some())
                .map(Watch::new),
        };
        let mut cut = debugger
            .check(from, &[])
            .map_or(run.target, |stop| run.target.min(stop));
        let mut replay = false;
        while let Some(at) = self.next(cursor, cut + 1) {
            phase.events.clear();
            self.step(at, run, &mut phase);
            if let Some(event) = phase
                .cd_bios
                .as_mut()
                .and_then(|watch| self.observe_cd_bios(watch))
            {
                phase.push(event);
            }
            if let Some(stop) = debugger.check(at, &phase.events) {
                cut = cut.min(stop.max(at));
            }
            if at >= cut {
                // Equality is speculative. Resume observes these events again
                // when this phase actually becomes part of the retained prefix.
                replay = true;
                break;
            }
            debugger.retain(at, &phase.events);
            cursor = at + 1;
        }
        self.board.jerry.audio.advance(cut);
        (cut, replay)
    }
}

pub use super::ports::PortView;
pub use top_butch::FifoView;
pub use top_jerry::SerialOutput;

/// Jerry's live serial configuration. Periods are expressed in Jaguar ticks.
pub struct AudioStatus {
    pub divider: u8,
    pub mode: u8,
    pub half_period: Option<u64>,
    pub pins: SerialOutput,
    pub rx: [u16; 2],
}

impl System<Jag> {
    /// Debug observation of Jerry's pins, receive latches and selected clock.
    #[must_use]
    pub fn jag_debug_audio(&self) -> AudioStatus {
        let machine = &self.machine.sys;
        let board = &machine.board;
        let system = machine.params.grid.system_period().get();
        let chip = &board.jerry.chip;
        let (divider, mode, internal) = chip.serial_debug(system);
        let external = || {
            let cd = board.cd.as_ref()?;
            (cd.chip.route_serial() && !cd.chip.mechanism_reset())
                .then(|| cd.drive.serial_half_period(self.cut().edge))
        };
        AudioStatus {
            divider,
            mode,
            half_period: internal.or_else(external),
            pins: chip.serial_output(),
            rx: [0xa14e, 0xa14a].map(|offset| chip.read(offset, 0, system).unwrap_or_default()),
        }
    }

    /// The fitted CD unit and its current FIFO, without acknowledging anything.
    #[must_use]
    pub fn jag_debug_cd(&self) -> Option<(bool, Option<u16>, FifoView)> {
        let cd = self.machine.sys.board.cd.as_ref()?;
        Some((
            cd.drive.state.open,
            cd.drive.state.disc,
            cd.chip.fifo_view(),
        ))
    }

    /// TOC metadata by zero-based session index, with absolute disc positions.
    #[must_use]
    pub fn jag_debug_toc(&self, index: u8) -> Option<(crate::CdSession, &[crate::CdTrack])> {
        let media = self.machine.sys.board.cd.as_ref()?.drive.media()?;
        let session = super::drive::Drive::session(media, index)?;
        let first = usize::from(session.first_track.checked_sub(1)?);
        let tracks = media.tracks().get(first..usize::from(session.last_track))?;
        Some((session, tracks))
    }

    /// JOYSTICK latch, live JOYSTICK/JOYBUT reads, and both controller jacks.
    #[must_use]
    pub fn jag_debug_ports(&self) -> (u16, [u16; 2], [PortView; 2]) {
        let machine = &self.machine.sys;
        machine.board.ports.view(machine.params.profile.region)
    }
}

impl System<Jag> {
    #[must_use]
    pub fn jag_debug_m68k(&self) -> (top_m68000::Registers, Option<u32>) {
        let cpu = &self.machine.sys.cpu;
        (
            cpu.registers(),
            cpu.debug_location(false).map(|pc| pc & 0xff_ffff),
        )
    }

    #[must_use]
    pub fn jag_debug_m68k_in_irq(&self) -> bool {
        self.machine.sys.cpu.debug_interrupt_pending()
    }

    #[must_use]
    pub fn jag_debug_raster(&self) -> &Raster {
        &self.machine.sys.board.tom.raster
    }

    /// INT1 pending and enabled source bits.
    #[must_use]
    pub fn jag_debug_int1(&self) -> (u8, u8) {
        self.machine.sys.board.tom.int1()
    }

    /// The programmed object list start and the OBF flag.
    #[must_use]
    pub fn jag_debug_op(&self) -> (u32, bool) {
        let engine = &self.machine.sys.board.op.engine;
        (engine.olp(), engine.object_flag())
    }

    #[must_use]
    pub fn jag_debug_gpu(&self) -> &top_jrisc::Cpu {
        &self.machine.sys.board.gpu
    }

    #[must_use]
    pub fn jag_debug_dsp(&self) -> &RiscCpu {
        &self.machine.sys.board.jerry.dsp
    }

    #[must_use]
    pub fn jag_debug_byte(&self, gpu: bool, address: u32) -> Option<u8> {
        self.jag_debug_space_byte(gpu.then_some(Variant::Gpu), address)
    }

    #[must_use]
    pub fn jag_debug_space_byte(&self, variant: Option<Variant>, address: u32) -> Option<u8> {
        let m = &self.machine.sys;
        m.board.debug_byte(
            address,
            variant.map_or(CPU, risc_master),
            m.bus.state.memcon1,
        )
    }

    #[must_use]
    pub fn jag_debug_dram_offset(&self, gpu: bool, address: u32) -> Option<u32> {
        self.jag_debug_space_dram_offset(gpu.then_some(Variant::Gpu), address)
    }

    #[must_use]
    pub fn jag_debug_space_dram_offset(
        &self,
        variant: Option<Variant>,
        address: u32,
    ) -> Option<u32> {
        if variant.is_some_and(|variant| risc_local(variant, address)) {
            return None;
        }
        let m = &self.machine.sys;
        let owner = variant.map_or(CPU, risc_master);
        let target = m
            .board
            .decode(address, owner, CycleKind::Read, 0, m.bus.state.memcon1);
        matches!(target, Target::Dram0 | Target::Dram1).then_some(address & DRAM_MASK)
    }

    /// Initial bus owner and first edge with complete load coverage.
    #[must_use]
    pub fn jag_debug_bus_hold(&self) -> (Option<u8>, u64) {
        self.machine.sys.bus.debug_hold(self.cut().edge)
    }

    /// Whether execution may be observed with exact timing.
    #[must_use]
    pub const fn jag_timing_debugger_supported(&self) -> bool {
        matches!(self.jag_options().execution, super::ExecutionProfile::Exact)
    }

    /// # Errors
    /// Refuses Play, targets outside the live grid, and incompatible recovery slots.
    pub fn jag_run_debug_until_av(
        &mut self,
        target: Time,
        recovery: &mut top_state::Slot<JagMachine>,
        debugger: &mut impl Debugger,
        video: &mut impl top_bus::av::FrameSink,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> Result<Time, top_state::StateError> {
        if !self.jag_timing_debugger_supported() {
            return Err(top_state::StateError::IncompatibleOption(
                super::STATE_REQUIRES_EXACT,
            ));
        }
        let from = self.cut();
        if self.jag_timebase().reference_bounds(from, target).is_none() {
            return Err(top_state::StateError::InvalidScalar);
        }
        if from == target {
            return Ok(from);
        }
        self.save(recovery)?;
        self.machine.begin_provisional();
        let mut play = crate::Play;
        let table = <Jag as crate::Composition>::table(crate::TableKind::Fast);
        let mut run = Execution::new_reference(&mut play, target, table);
        self.machine.sys.av.enable(video.wants_pixels());
        let (edge, replay) = self.machine.sys.discover(&mut run, from.edge, debugger);
        let cut = Time::jag(edge);
        if replay {
            top_state::load(&mut self.machine, recovery)?;
            self.machine.begin_provisional();
            run.target = edge;
            <Jag as crate::Composition>::run(&mut self.machine.sys, &mut run, from.edge);
        }
        self.machine.set_cut(cut);
        self.machine.sys.av.publish(video, audio);
        self.machine.sys.board.cart.publish_text(video);
        Ok(cut)
    }
}
