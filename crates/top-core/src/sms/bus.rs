// SPDX-License-Identifier: MPL-2.0
//! Scheduled Z80 bus of the Sega 8-bit boards. It dispatches the address and
//! port decode of `top_sms::decode`, which holds the hardware specification,
//! and records each access through the kernel.
//!
//! Proved fast path for standalone SMS/GG Play. Instead of returning to
//! `SmsMachine::step` after each Z80 phase, `run_cpu` reuses one input sample
//! until the next possible /INT change, host input or cut. Memory cycles
//! commute with the intervening dots except for the shutter latch sampled
//! at the first pixel. That write and every I/O effect end the run before
//! the strobe, so the board still orders coincident video and CPU effects.
//! Inspect, linked boards and discrete VDPs keep the single-tick bound.

use top_bus::{
    Access, Apply, Bus, Class, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish, HackId,
    Limit, Master, ProbeEvent, Reservation, SourceId, Stop, Transaction,
};
use top_cart::sms::Cartridge;
use top_time::Time;
use top_vdp::ti::{self, PortAccess};
use top_z80::{Z80, Z80Inputs};

use super::{BoardVideo, BusState, CPU, ScIo, SmsBios, SmsBoard, TIMEBASE};
use crate::{ArbiterId, Exec, Execution};
pub(crate) use top_sms::decode::store_and_strobe;
pub(super) use top_sms::decode::{
    LINK_NMI, LINK_RESOURCE, Target, VDP_IRQ_RESOURCE, linked_strobe, read_media, sc_psg_write,
    sc_read_requires_hack,
};
use top_sms::decode::{ScSelect, VDP_RESOURCE, address, cycle_timing};
use top_sms::link::{Endpoint, GgRxErrorClear};
use top_state::MemBlock;

const BUS_RESOURCE: u16 = 0;
pub(super) const HOST_RESOURCE: u16 = 1;

pub(super) const fn resource<const MASTER: u8>(local: u16) -> u16 {
    (MASTER as u16) << 8 | local
}

pub(super) struct LinkPort<'a> {
    pub(super) endpoint: &'a mut Endpoint,
    pub(super) delivered: u8,
    pub(super) error_clear: GgRxErrorClear,
}

pub(super) struct SmsBus<'a, 'e, X: Exec, const MASTER: u8 = CPU> {
    board: SmsBoard,
    bios: Option<&'a SmsBios>,
    cartridge: &'a mut Cartridge,
    wram: &'a mut MemBlock,
    state: &'a mut BusState,
    vdp: &'a mut BoardVideo,
    pub(super) sc: Option<&'a mut ScIo>,
    exec: &'a mut Execution<'e, X>,
    at: u64,
    until: u64,
    pub(super) link: Option<LinkPort<'a>>,
}

impl<'a, 'e, X: Exec, const MASTER: u8> SmsBus<'a, 'e, X, MASTER> {
    pub(super) fn new(
        (board, bios): (SmsBoard, Option<&'a SmsBios>),
        cartridge: &'a mut Cartridge,
        wram: &'a mut MemBlock,
        state: &'a mut BusState,
        vdp: &'a mut BoardVideo,
        exec: &'a mut Execution<'e, X>,
        at: u64,
    ) -> Self {
        Self {
            board,
            bios,
            cartridge,
            wram,
            state,
            vdp,
            exec,
            at,
            until: at + 1,
            link: None,
            sc: None,
        }
    }

    pub(super) fn advance_video(
        &mut self,
        mut output: Option<&mut alloc::vec::Vec<top_vdp::sms::VideoSample>>,
    ) -> Result<(), (Time, &'static str)> {
        let vdp = match self.vdp {
            BoardVideo::Sega(vdp) => vdp,
            BoardVideo::Ti(vdp) => {
                let at = self.at - self.state.reset_at;
                return vdp
                    .advance_through(at, |ti::Event::Video(sample)| {
                        if let Some(output) = &mut output {
                            output.push(sample);
                        }
                    })
                    .map_err(|error| ti_stop(error, self.at));
            }
        };
        let mut latch = false;
        let event = vdp.advance_dot_with_video(|sample| {
            latch = self.state.io.sample_video(self.board, sample, self.at);
            if let Some(output) = output {
                output.push(sample);
            }
        });
        if latch {
            vdp.latch_h_counter();
        }
        if let Some(dot) = event.filter(|_| X::OBSERVED) {
            self.trace_video(VDP_RESOURCE, u32::from(dot), 0);
        }
        Ok(())
    }

    fn ti_access(&mut self, req: &CycleReq, odd: bool) -> Result<Option<u8>, (Time, &'static str)> {
        let BoardVideo::Ti(vdp) = self.vdp else {
            unreachable!("TI board")
        };
        let byte = req.data.to_le_bytes()[0];
        let op = match (req.kind.is_write(), odd) {
            (false, false) => PortAccess::ReadData,
            (false, true) => PortAccess::ReadStatus,
            (true, false) => PortAccess::WriteData(byte),
            (true, true) => PortAccess::WriteControl(byte),
        };
        vdp.access(self.at - self.state.reset_at, op, |_| {})
            .map_err(|error| ti_stop(error, self.at))
    }

    fn sc_access(&mut self, req: &CycleReq) -> Result<Option<u8>, (Time, &'static str)> {
        let pins = ScSelect::new(req);
        let vdp = if pins.vdp() {
            self.ti_access(req, pins.odd())?
        } else {
            None
        };
        let ppi = self.sc.as_deref_mut().expect("SC-3000 PPI");
        if req.kind.is_write() {
            if pins.ppi() {
                ppi.write(pins.0, req.data.to_le_bytes()[0]);
            }
            return Ok(None);
        }
        let ppi_data = pins.ppi().then(|| {
            ppi.read(
                pins.0,
                self.state.io.sg_pads(),
                self.cartridge.board().cont_low(),
            )
        });
        if sc_read_requires_hack(req)
            && !core::mem::replace(&mut ppi.bus_read_fired, true)
            && X::OBSERVED
        {
            self.exec.event(
                MASTER,
                &Event::HardwareHypothesis {
                    id: HackId::ScBusRead,
                    at: self.at,
                },
            );
        }
        // Q-13. An unselected driver contributes all ones to the AND.
        Ok(Some(vdp.unwrap_or(0xff) & ppi_data.unwrap_or(0xff)))
    }

    fn trace_video(&mut self, target: u16, addr: u32, level: u32) {
        self.exec.apply(
            resource::<MASTER>(target),
            &Apply {
                source: SourceId::Device(resource::<MASTER>(VDP_RESOURCE)),
                class: Class::Change,
                at: Time::md(self.at),
                order: 0,
                addr,
                written: level,
                sampled: 0,
                status: CycleStatus::Ok,
            },
        );
    }

    pub(super) fn apply_effect(&mut self) -> Result<(), (Time, &'static str)> {
        debug_assert_eq!(self.state.transaction.pending_effect(), Some(self.at));
        let req = *self.state.transaction.req();
        let target = Target::decode(self.board, &req);
        // The grant records the window. Storage responders are resolved at
        // the effect, using the memory control and mapper latches then.
        debug_assert_eq!(target as u16, self.state.transaction.target());
        if let Some(link) = &mut self.link
            && linked_strobe(&req)
            && link.endpoint.activate_model()
            && X::OBSERVED
        {
            self.exec.event(
                MASTER,
                &Event::HardwareHypothesis {
                    id: HackId::GgLinkModel,
                    at: self.at,
                },
            );
        }
        let data = if target == Target::ScIo {
            self.sc_access(&req)?.map_or(req.data, u32::from)
        } else if self.board.is_discrete_ti()
            && matches!(target, Target::VdpData | Target::VdpControl)
        {
            self.ti_access(&req, target == Target::VdpControl)?
                .map_or(req.data, u32::from)
        } else if req.kind.is_write() {
            self.write(target, &req);
            req.data
        } else {
            let byte = self.read(target, &req);
            if matches!(req.kind, CycleKind::Fetch | CycleKind::Read) {
                self.latch_memory_read(byte);
            }
            u32::from(byte)
        };
        let status = if matches!(target, Target::Open | Target::Acknowledge)
            || target == Target::ScIo
                && req.kind == CycleKind::IoRead
                && !ScSelect::new(&req).vdp()
                && !ScSelect::new(&req).ppi()
        {
            CycleStatus::OpenBus
        } else {
            CycleStatus::Ok
        };
        self.state.transaction.mark_sample_taken();
        assert!(self.state.transaction.apply_effect(data, status));

        if X::OBSERVED {
            self.exec.apply(
                resource::<MASTER>(target as u16),
                &Apply {
                    source: SourceId::Master(MASTER),
                    class: if req.kind.is_write() {
                        Class::Change
                    } else {
                        Class::Sample
                    },
                    at: Time::md(self.at),
                    order: MASTER,
                    addr: req.addr,
                    written: req.data,
                    sampled: data,
                    status,
                },
            );
            if self.exec.stopping() {
                self.exec.probe(&ProbeEvent::After {
                    master: MASTER,
                    addr: req.addr,
                    size: req.size,
                    pc: None,
                    kind: req.kind,
                    data,
                    at: self.at,
                });
            }
        }
        Ok(())
    }

    fn seat_probe(event: ProbeEvent) -> ProbeEvent {
        // The CPU and its retained transaction use local IDs. Only the
        // execution records cross the board boundary.
        if MASTER == CPU {
            return event;
        }
        let mut event = event;
        match &mut event {
            ProbeEvent::Insn { master, .. }
            | ProbeEvent::HandlerEntry { master, .. }
            | ProbeEvent::InsnEnd { master, .. }
            | ProbeEvent::Before { master, .. }
            | ProbeEvent::After { master, .. }
            | ProbeEvent::AfterWithStatus { master, .. }
            | ProbeEvent::Accept { master, .. } => *master = MASTER,
            ProbeEvent::AddressError { attempted, .. } => attempted.master = MASTER,
        }
        event
    }

    fn cart_enabled(&self) -> bool {
        self.board.is_gg() || self.state.io.memory_control & 0x40 == 0
    }

    fn wram_enabled(&self) -> bool {
        !self.wram.is_empty() && self.state.io.memory_control & 0x10 == 0
    }

    fn bios_enabled(&self) -> bool {
        self.bios.is_some() && self.state.io.memory_control & 8 == 0
    }

    fn read_memory(&self, target: Target, addr: u16) -> u8 {
        if target == Target::Wram && self.wram_enabled() {
            self.wram.bytes()[usize::from(addr) & (self.wram.len() - 1)]
        } else {
            read_media(
                self.board,
                self.bios,
                self.cartridge,
                &self.state.io,
                addr,
                self.at,
            )
        }
    }

    // Only the CPU read effect drives the SMS1 open-bus latch (U-0440).
    fn latch_memory_read(&mut self, byte: u8) {
        if self.board.has_reset_button() {
            self.state.io.last_memory_read = byte;
        }
    }

    fn read(&mut self, target: Target, req: &CycleReq) -> u8 {
        match target {
            Target::Cartridge | Target::Wram => self.read_memory(target, address(req)),
            Target::Handheld => {
                let port = req.addr.to_le_bytes()[0];
                if let Some(link) = &mut self.link
                    && (1..=5).contains(&port)
                {
                    let data = link.endpoint.peek(port, link.delivered);
                    if port == 4 {
                        link.endpoint.consume_rx(link.error_clear);
                    }
                    data
                } else {
                    self.state.io.read_gg(port)
                }
            }
            Target::PadEven | Target::PadOdd => {
                let odd = target == Target::PadOdd;
                if self.board.is_discrete_ti() {
                    let byte = self.state.io.sg_pads()[usize::from(odd)];
                    return if odd && self.cartridge.board().cont_low() {
                        byte & !0x10
                    } else {
                        byte
                    };
                }
                let local = self.state.io.read_pad(self.board, odd, self.at);
                self.link
                    .as_ref()
                    .map_or(local, |link| link.endpoint.pad(odd, local, link.delivered))
            }
            Target::VCounter => self.vdp.sega_mut().read_v_counter(),
            Target::HLatch => self.vdp.sega_mut().read_h_counter(),
            Target::VdpData => self.vdp.sega_mut().read_data(),
            Target::VdpControl => self.vdp.sega_mut().read_status(),
            Target::FmControl => {
                // U-0445: provisional C-Sync divider, one increment per raster line.
                let line = (self.at - self.state.reset_at)
                    / (super::DOT_TICKS * u64::from(super::DOTS_PER_LINE));
                let sync = ((line >> 4) & 0x80) | ((line >> 1) & 0x40) | ((line << 2) & 0x20);
                self.state.io.fm_control | sync.to_le_bytes()[0]
            }
            Target::Open => self.state.io.open_bus(self.board),
            Target::Acknowledge
            | Target::MemoryControl
            | Target::PinControl
            | Target::Psg
            | Target::FmData => 0xff,
            Target::ScIo => unreachable!("SC strobes use independent responders"),
        }
    }

    fn strobes_shutter(&self, addr: u16) -> bool {
        !self.board.is_gg() && !self.board.is_discrete_ti() && (0xfff8..=0xfffb).contains(&addr)
    }

    fn write(&mut self, target: Target, req: &CycleReq) {
        let value = req.data.to_le_bytes()[0];
        match target {
            Target::Cartridge | Target::Wram => {
                let address = address(req);
                if self.strobes_shutter(address) {
                    self.state.io.shutter = Some(if value & 1 == 0 {
                        super::ShutterEye::Right
                    } else {
                        super::ShutterEye::Left
                    });
                }
                if self.bios_enabled()
                    && let 0xfffd..=0xffff = address
                {
                    self.state.io.bios_pages[usize::from(address - 0xfffd)] = value;
                }
                let wram = target == Target::Wram && self.wram_enabled();
                let cart = self.cart_enabled();
                store_and_strobe(
                    wram.then_some(&mut *self.wram),
                    cart.then_some(&mut *self.cartridge),
                    address,
                    value,
                    self.at,
                    self.board.ticks_per_second(),
                );
            }
            Target::FmControl => self.state.io.fm_control = value & 3,
            Target::MemoryControl => self.state.io.memory_control = value,
            Target::PinControl => {
                if self.state.io.write_control(value, self.at) {
                    self.vdp.sega_mut().latch_h_counter();
                }
            }
            Target::Handheld => {
                let port = req.addr.to_le_bytes()[0];
                if let Some(link) = &mut self.link
                    && (1..=5).contains(&port)
                {
                    link.endpoint.write(port, value);
                } else {
                    self.state.io.write_gg(port, value);
                }
            }
            Target::VdpData => self.vdp.sega_mut().write_data(value),
            Target::VdpControl => self.vdp.sega_mut().write_control(value),
            // The composition advances sound and presents PSG and FM writes.
            _ => (),
        }
    }

    pub(super) fn settle_irq(&mut self) {
        let level = u8::from(match &self.vdp {
            BoardVideo::Sega(vdp) => vdp.irq_asserted(),
            BoardVideo::Ti(vdp) => vdp.irq_asserted(),
        });
        if level != self.state.irq.level {
            self.state.irq.drive(
                &TIMEBASE,
                &self.board.irq_receiver(),
                level,
                Time::md(self.at),
            );
            if X::OBSERVED {
                self.trace_video(VDP_IRQ_RESOURCE, 0, u32::from(level));
            }
        }
    }

    pub(super) fn run_cpu(&mut self, cpu: &mut Z80) {
        let inputs = Z80Inputs {
            int: self
                .state
                .irq
                .sample(&TIMEBASE, &self.board.irq_receiver(), self.at),
            // The pair settles new request levels after both CPUs have
            // sampled this tick. Any edge in this image precedes the sample.
            nmi: self
                .link
                .as_ref()
                .map_or(self.state.io.pause, |link| link.endpoint.nmi),
            ..Z80Inputs::default()
        };
        // A sample on the edge that moved /INT still sees the previous
        // level. Take a fresh sample at the next CPU phase in that case.
        if !X::OBSERVED
            && !X::STEPPED
            && !X::COUNTED
            && self.link.is_none()
            && inputs.int.level == self.state.irq.level
            && self.exec.policy().table_kind() == crate::TableKind::Fast
            && let BoardVideo::Sega(vdp) = &*self.vdp
        {
            let bound = self
                .exec
                .target()
                .min(self.state.reset_at.saturating_add(vdp.next_irq_check()))
                .min(self.state.host[0].map_or(u64::MAX, |change| change.at))
                .min(self.state.transaction.pending_effect().unwrap_or(u64::MAX));
            // `step` already processed a coincident dot and strobe. Only
            // extend its single-tick grant when the bound is in the future.
            self.until = self.until.max(bound);
        }
        let limit = Limit {
            until: self.until(),
            steps: self.exec.steps(),
        };
        let stop = cpu.run(self, &inputs, limit);
        debug_assert_eq!(stop, Stop::Bound);
    }
}

fn ti_stop(error: ti::Error, at: u64) -> (Time, &'static str) {
    let evidence = match error {
        ti::Error::DeadlineOverflow => "Discrete TI VDP deadline overflow",
        ti::Error::Past => unreachable!("board drove the TI VDP out of order"),
    };
    (Time::md(at), evidence)
}

impl<X: Exec, const MASTER: u8> Bus for SmsBus<'_, '_, X, MASTER> {
    const OBSERVED: bool = X::OBSERVED;
    const COUNT_STEPS: bool = X::COUNTED;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        debug_assert_eq!(req.master, CPU);
        debug_assert!((self.at..self.until).contains(&req.request.edge));
        debug_assert_eq!(self.state.transaction.phase(), top_bus::RecordPhase::Idle);
        let target = Target::decode(self.board, req);
        let (timing, clocks) = cycle_timing(self.board, req);
        if !X::OBSERVED
            && let Some(effect) = timing.effect.filter(|&at| at < self.until)
        {
            match req.kind {
                // M1 supplies the byte before the input sample. The Z80
                // still schedules that sample, including opcode extensions.
                CycleKind::Fetch => {
                    let byte = self.read_memory(target, address(req));
                    self.latch_memory_read(byte);
                    return Access::Done(Cycle {
                        grant: timing.grant,
                        sample: timing.sample,
                        effect,
                        end: timing.end.expect("closed SMS cycle"),
                        data: u32::from(byte),
                        status: CycleStatus::Ok,
                    });
                }
                // These sample first. Keep the grant until `finish`.
                CycleKind::Read => {}
                CycleKind::Write if !self.strobes_shutter(address(req)) => {}
                _ => self.until = effect,
            }
        }
        let mut record = Transaction::posted(*req);
        assert!(record.grant(target as u16, timing, clocks));
        self.state.transaction = record;
        self.exec.reserve(
            resource::<MASTER>(BUS_RESOURCE),
            &Reservation {
                master: MASTER,
                seq: req.seq,
                grant: Time::md(timing.grant),
                end: timing.end.map(Time::md),
            },
        );
        self.exec.count(|c| {
            c.masters[usize::from(MASTER)].cycles += 1;
            c.masters[usize::from(MASTER)].grants += 1;
            let arbiter = match (&self.link, MASTER) {
                (Some(_), CPU) => ArbiterId::GgSeatA,
                (Some(_), _) => ArbiterId::GgSeatB,
                (None, _) => ArbiterId::Main,
            };
            c.buses[arbiter as usize].grants += 1;
        });
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if !self.state.transaction.granted(master, seq) {
            return Finish::Pending;
        }
        // The core can ask early, even beyond the bound. Leave those
        // grants intact for the scheduler, including at an exclusive cut.
        if !X::OBSERVED
            && let Some(effect) = self.state.transaction.pending_effect()
            && effect < self.until
        {
            self.at = effect;
            self.apply_effect().expect("standalone memory cycle");
        }
        let record = &mut self.state.transaction;
        let req = *record.req();
        let target = record.target();
        let Some(cycle) = record.retire() else {
            return Finish::Pending;
        };
        debug_assert_eq!(cycle.effect, self.at);
        if X::OBSERVED {
            self.exec.event(
                MASTER,
                &Event::Cycle {
                    seq,
                    target: resource::<MASTER>(target),
                    kind: req.kind,
                    addr: req.addr,
                    data: cycle.data,
                    status: cycle.status,
                    request: req.request.edge,
                    grant: cycle.grant,
                    effect: cycle.effect,
                    end: cycle.end,
                },
            );
        }
        Finish::Done(cycle)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        // BUS1 never drives RESET or BUSREQ.
        self.state.transaction.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.state.transaction.granted(master, seq)
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }

    fn until(&self) -> u64 {
        self.until
    }

    fn step(&mut self) {
        self.exec
            .count(|c| c.masters[usize::from(MASTER)].steps += 1);
    }

    fn instruction_retired(&mut self, at: u64) {
        if let Some(link) = &mut self.link {
            link.endpoint.instruction_retired(at);
        }
    }

    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.set_interrupt_acceptance(MASTER, accepted);
    }

    fn committed(&mut self, at: u64) {
        self.exec.note_commit(MASTER, at);
    }

    fn boundary_horizon(&self) -> u64 {
        self.exec.target()
    }

    fn retain_boundary(&mut self, master: u8, at: u64, handler_pc: Option<u32>) {
        debug_assert_eq!(master, CPU);
        self.exec.announce_boundary(MASTER, at, handler_pc);
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if !Self::OBSERVED {
            return;
        }
        if !self.exec.stopping()
            || !matches!(
                event,
                ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. }
            )
        {
            self.exec.probe(&Self::seat_probe(*event));
        }
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        self.exec
            .probe_committed(&Self::seat_probe(*event), Some(commit));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        Sms, SmsExt, SmsStateExt, System, TABLE,
        owner::KEY,
        tests::{Entry, Trace, hash, read_mem, run, write_mem},
    };
    use super::*;
    use crate::{Inspect, Play, Rewind, TableKind};
    use alloc::{vec, vec::Vec};
    use top_cart::sms::{Board, SegaWiring, SramSize};
    use top_state::StateError;

    const SMS: SmsBoard = SmsBoard::Sms2ExportNtsc;
    const GG: SmsBoard = SmsBoard::GameGear3155378Ntsc;

    fn boot(board: SmsBoard, rom: &[u8]) -> System<Sms> {
        System::sms_direct_boot(board, rom.into(), 1.try_into().unwrap()).unwrap()
    }

    fn patterned_rom(pages: u8) -> Vec<u8> {
        (0..pages).flat_map(|page| [page; 0x4000]).collect()
    }

    fn test_bus(system: &mut System<Sms>, verify: impl FnOnce(&mut SmsBus<'_, '_, Play>)) {
        let board = system.sms_board();
        let mut play = Play;
        let mut exec = Execution::new_reference(&mut play, Time::md(1), &TABLE);
        system.access(&KEY).drive(|m| {
            verify(&mut SmsBus::new(
                (board, m.bios.as_ref()),
                &mut m.cartridge,
                &mut m.wram,
                &mut m.bus,
                &mut m.vdp,
                &mut exec,
                0,
            ));
        });
    }

    fn sample(bus: &mut SmsBus<'_, '_, Play>, addr: u16) -> u8 {
        let req = CycleReq {
            kind: CycleKind::Read,
            addr: u32::from(addr),
            ..CycleReq::default()
        };
        bus.read(Target::decode(bus.board, &req), &req)
    }

    fn strobe(bus: &mut SmsBus<'_, '_, Play>, kind: CycleKind, addr: u16, value: u8) {
        let req = CycleReq {
            kind,
            addr: u32::from(addr),
            data: u32::from(value),
            ..CycleReq::default()
        };
        bus.write(Target::decode(bus.board, &req), &req);
    }

    fn store(bus: &mut SmsBus<'_, '_, Play>, addr: u16, value: u8) {
        strobe(bus, CycleKind::Write, addr, value);
    }

    fn memory_control(bus: &mut SmsBus<'_, '_, Play>, value: u8) {
        strobe(bus, CycleKind::IoWrite, 0x3e, value);
    }

    #[test]
    fn exact_mapper_strobes_are_distinct_from_wram_aliases() {
        let mut system = boot(SMS, &patterned_rom(8));
        test_bus(&mut system, |bus| {
            assert_eq!(sample(bus, 0xfffc), 0xf0);
            store(bus, 0xdffc, 8);
            assert_eq!(sample(bus, 0x8000), 2);
            for (register, slot, before, page) in [
                (0xfffd, 0x0400, 0, 3),
                (0xfffe, 0x4000, 1, 4),
                (0xffff, 0x8000, 2, 5),
            ] {
                let alias = register - 0x2000;
                store(bus, alias, 7);
                assert_eq!(sample(bus, register), 7);
                assert_eq!(sample(bus, slot), before);
                store(bus, register, page);
                assert_eq!(sample(bus, alias), page);
                assert_eq!(sample(bus, slot), page);
            }
            assert_eq!(sample(bus, 0x03ff), 0);
        });
    }

    #[test]
    fn memory_control_gates_wram_and_selected_cart_independently() {
        let rom = patterned_rom(8);
        for board in [SMS, GG] {
            let mut system = boot(board, &rom);
            test_bus(&mut system, |bus| {
                memory_control(bus, 0x40);
                store(bus, 0xffff, 5);
                assert_eq!(sample(bus, 0x8000), if board == GG { 5 } else { 0xff });
                assert_eq!(sample(bus, 0xffff), 5);
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0x8000), if board == GG { 5 } else { 2 });
                memory_control(bus, 0x10);
                store(bus, 0xffff, 7);
                assert_eq!(sample(bus, 0x8000), 7);
                assert_eq!(sample(bus, 0xffff), 0xff);
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0xffff), 5);

                store(bus, 0xfffc, 8);
                store(bus, 0x8000, 0x66);
                memory_control(bus, 0x40);
                store(bus, 0x8000, 0x99);
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0x8000), if board == GG { 0x99 } else { 0x66 });
            });
        }
    }

    #[test]
    fn firmware_overlay_arbitrates_by_board_and_leaves_gg_upper_cartridge_visible() {
        let payload = vec![0x5a; 0x8000];
        let firmware = vec![0xa5; 0x400];
        for (board, both_selected) in [(SMS, 0), (SmsBoard::Sms1ExportNtsc, 0x5a), (GG, 0xa5)] {
            let bios = SmsBios::new(board, firmware.clone().into()).unwrap();
            let mut system = System::sms_boot_with_firmware(
                board,
                payload.clone().into(),
                None,
                None,
                Some(bios),
                1.try_into().unwrap(),
            )
            .unwrap();
            test_bus(&mut system, |bus| {
                assert_eq!(sample(bus, 0), 0xa5);
                assert_eq!(sample(bus, 0x03ff), 0xa5);
                assert_eq!(sample(bus, 0x0400), if board.is_gg() { 0x5a } else { 0xff });
                memory_control(bus, 0);
                assert_eq!(sample(bus, 0), both_selected);
                assert_eq!(sample(bus, 0x0400), 0x5a);
                memory_control(bus, 8);
                assert_eq!(sample(bus, 0), 0x5a);
            });
        }
    }

    #[test]
    fn sms1_open_bus_changes_only_at_cpu_read_effects() {
        use super::super::Z;

        let board = SmsBoard::Sms1ExportNtsc;
        let program = [0x3e, 0xa5, 0x76]; // LD A,$A5; HALT.
        let mut exact = boot(board, &program);
        test_bus(&mut exact, |bus| {
            assert_eq!(sample(bus, 1), 0xa5);
            assert_eq!(bus.state.io.open_bus(board), 0xff);
        });
        let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut slot = exact.slot();
        // The opcode and operand take effect two and seven clocks from reset.
        // Restart Play so a previous cut cannot force a retained grant.
        for (cut, byte) in [
            (2 * Z, 0xff),
            (2 * Z + 1, 0x3e),
            (7 * Z, 0x3e),
            (7 * Z + 1, 0xa5),
        ] {
            let mut play = boot(board, &program);
            let mut play_slot = play.slot();
            run(&mut play, &mut Play, cut, &mut play_slot);
            run(&mut exact, &mut inspect, cut, &mut slot);
            assert_eq!(play.machine().bus.io.open_bus(board), byte, "cut {cut}");
            assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        }
    }

    #[test]
    fn upper_ram_uses_pre_strobe_responders_and_wram_read_priority() {
        let mut system = boot(SMS, &patterned_rom(8));
        test_bus(&mut system, |bus| {
            store(bus, 0xfffc, 0x18);
            assert_eq!(sample(bus, 0xbffc), 0xff); // Enable write saw no upper SRAM.
            assert_eq!(sample(bus, 0xfffc), 0x18);
            memory_control(bus, 0x10);
            assert_eq!(sample(bus, 0xfffc), 0xff);
            store(bus, 0xdffc, 0x63);
            assert_eq!(sample(bus, 0x9ffc), 0x63);
            assert_eq!(sample(bus, 0xbffc), 0xff); // SRAM has no 8 KiB alias.
            store(bus, 0xc120, 0x4d);

            memory_control(bus, 0);
            assert_eq!(sample(bus, 0xc120), 0xf0);
            assert_eq!(sample(bus, 0x8120), 0x4d);
            store(bus, 0xc120, 0x55);
            assert_eq!(sample(bus, 0xc120), 0x55);
            assert_eq!(sample(bus, 0x8120), 0x55);
            store(bus, 0xfffc, 8);
            assert_eq!(sample(bus, 0xdffc), 8);
            assert_eq!(sample(bus, 0xbffc), 8); // Disable write still reached SRAM.
        });
    }

    #[test]
    fn mapper_latches_and_sram_replay_across_write_cuts() {
        let mut rom = vec![];
        write_mem(&mut rom, 0xfffc, 0x19); // Pending +24, SRAM in both windows.
        write_mem(&mut rom, 0x8000, 0x32);
        write_mem(&mut rom, 0xfffe, 5); // Apply shift to all slots.
        read_mem(&mut rom, 0x4000, 0);
        write_mem(&mut rom, 0xfffc, 0x08); // Different pending shift, leave +24 applied.
        read_mem(&mut rom, 0x4000, 1);
        write_mem(&mut rom, 0xfffd, 3); // Apply pending shift zero.
        read_mem(&mut rom, 0x4000, 2);
        rom.push(0x76);
        let mut payload = patterned_rom(32);
        payload[..rom.len()].copy_from_slice(&rom);
        let mut whole = boot(SMS, &payload);
        let mut whole_slot = whole.slot();
        let mut expected = Inspect::trace(Trace::default(), TableKind::Fast);
        let end = 240 * super::super::Z;
        run(&mut whole, &mut expected, end, &mut whole_slot);
        assert_eq!(&whole.sms_wram()[0x100..0x103], &[29, 29, 5]);
        assert_eq!(whole.sms_battery_save().unwrap().bytes[0], 0x32);
        let events: Vec<_> = expected
            .obs
            .0
            .iter()
            .filter_map(|entry| match entry {
                Entry::Event(Event::Cycle {
                    kind: CycleKind::Write,
                    addr,
                    grant,
                    effect,
                    ..
                }) if (0xfffc..=0xffff).contains(addr) => Some((*grant, *effect)),
                _ => None,
            })
            .collect();
        assert_eq!(events.len(), 4);
        for (grant, effect) in events {
            let mut split = boot(SMS, &payload);
            let mut recovery = split.slot();
            let mut saved = split.slot();
            let mut actual = Inspect::trace(Trace::default(), TableKind::Exact);
            for cut in [grant - 1, grant, grant + 1, effect - 1, effect] {
                run(&mut split, &mut actual, cut, &mut recovery);
            }
            let at_cut = hash(&mut split);
            split.save(&mut saved).unwrap();
            let mark = actual.obs.mark();
            run(&mut split, &mut actual, effect + 1, &mut recovery);
            run(&mut split, &mut actual, end, &mut recovery);
            assert_eq!(actual.obs.0, expected.obs.0);
            assert_eq!(hash(&mut split), hash(&mut whole));

            split.load(&mut saved).unwrap();
            assert_eq!(hash(&mut split), at_cut);
            actual.obs.rewind(&mark);
            run(&mut split, &mut actual, end, &mut recovery);
            assert_eq!(actual.obs.0, expected.obs.0);
            assert_eq!(hash(&mut split), hash(&mut whole));
        }
    }

    #[test]
    fn codemasters_sram_and_latches_survive_file_and_positional_restore() {
        let payload = patterned_rom(8);
        let load = |wiring| {
            System::sms_boot_cartridge(
                SMS,
                payload.clone().into(),
                Some(wiring),
                None,
                2.try_into().unwrap(),
            )
            .unwrap()
        };
        let mut saved = load(Board::codemasters(true));
        test_bus(&mut saved, |bus| {
            store(bus, 0x4000, 4);
            store(bus, 0x4000, 0x80);
            store(bus, 0x8000, 5);
            store(bus, 0xa011, 0x6a);
        });
        let mut tools = saved.sms_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let length = saved.sms_save_file(&mut file, &mut tools).unwrap();
        let mut scratch = saved.state_scratch();
        let mut positional = vec![0; saved.sms_positional_len()];
        saved.sms_encode(&mut positional, &mut scratch).unwrap();

        let mut file_restore = load(Board::codemasters(true));
        file_restore
            .sms_load_file(&file[..length], &mut tools)
            .unwrap();
        let mut positional_restore = load(Board::codemasters(true));
        positional_restore
            .sms_decode(&positional, &mut scratch)
            .unwrap();
        for system in [&mut file_restore, &mut positional_restore] {
            test_bus(system, |bus| {
                assert_eq!(sample(bus, 0x4000), 4);
                assert_eq!(sample(bus, 0x8000), 5);
                assert_eq!(sample(bus, 0xa011), 0x6a);
            });
        }
        let mut other_board = load(Board::codemasters(false));
        let mut other_tools = other_board.sms_file_tools().unwrap();
        assert!(
            other_board
                .sms_load_file(&file[..length], &mut other_tools)
                .is_err()
        );
    }

    #[test]
    fn battery_reopen_keys_system_full_payload_and_sram_geometry() {
        let mut payload = patterned_rom(8);
        let mut first = boot(SMS, &payload);
        test_bus(&mut first, |bus| {
            store(bus, 0xfffc, 0x0c);
            store(bus, 0x8423, 0x5c);
        });
        let save = first.sms_battery_save().unwrap();
        assert_eq!(save.bytes[0x4423], 0x5c);
        assert_eq!(save.bytes.len(), 0x8000);
        let load = |board, payload: &[u8], wiring| {
            System::sms_boot_cartridge(
                board,
                payload.into(),
                wiring,
                Some(save),
                2.try_into().unwrap(),
            )
        };
        let mut reopened = load(SMS, &payload, None).unwrap();
        assert_eq!(reopened.sms_battery_save().unwrap().key, save.key);
        test_bus(&mut reopened, |bus| {
            assert_eq!(sample(bus, 0x8423), 2);
            store(bus, 0xfffc, 0x0c);
            assert_eq!(sample(bus, 0x8423), 0x5c);
        });
        let gg = boot(GG, &payload);
        assert_ne!(gg.sms_battery_save().unwrap().key, save.key);
        assert_eq!(load(GG, &payload, None).err(), Some(StateError::Identity));
        let smaller = Board::sega(SegaWiring::Pages3, Some(SramSize::KiB16));
        assert_eq!(
            load(SMS, &payload, Some(smaller)).err(),
            Some(StateError::Identity)
        );
        *payload.last_mut().unwrap() ^= 1;
        assert_eq!(load(SMS, &payload, None).err(), Some(StateError::Identity));
    }
}
