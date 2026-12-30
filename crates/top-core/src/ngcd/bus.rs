// SPDX-License-Identifier: MPL-2.0
//! Two independent CPU buses, shared board effects ordered by the scheduler.
use super::{
    Grid, HYPOTHESIS_SOURCE, MAIN, NgcdMachine, SOUND, VRAM_HYPOTHESIS,
    board::{Controls, Memory, PROGRAM},
    dma::{self, Dma, Start},
    later,
    telemetry::NeoBusObserve,
};
use crate::neogeo::condition::{Cpus, Peer};
use crate::{
    ArbiterId, Exec, Execution, Resource,
    profile::{Hooks, Stage},
};
use top_bus::observe::{NeoMapping, NeoPcContext, RegisterSample};
use top_bus::{
    Access, Apply, Bus, Class, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish, HackId,
    Observer, ProbeEvent, RecordPhase, Reservation, SampleAt, Size, SourceId, Timing, Transaction,
};

pub(super) fn cycle_timing(req: &CycleReq) -> (Timing, u32) {
    let (period, clocks) = if req.master == MAIN {
        let base = if req.kind == CycleKind::Pin { 0 } else { 4 };
        (Grid::M68000, base + u32::from(req.extra_clocks))
    } else {
        // Z80 data-timed M1 and IACK cycles supply the byte before the
        // final-T input sample. Other accesses strobe at the cycle end.
        let base = match req.kind {
            CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
            CycleKind::Iack => 6,
            _ => 3,
        };
        (Grid::Z80, base + u32::from(req.extra_clocks))
    };
    let period = u64::from(period.get());
    let grant = req.request.edge;
    let end = later(grant, period * u64::from(clocks));
    let timing = if end == u64::MAX {
        Timing {
            grant,
            sample: if req.master == SOUND {
                SampleAt::Open
            } else {
                SampleAt::None
            },
            effect: None,
            end: None,
        }
    } else {
        let sample = if req.master == SOUND {
            SampleAt::At(end - period)
        } else {
            SampleAt::None
        };
        let effect =
            if req.master == SOUND && matches!(req.kind, CycleKind::Fetch | CycleKind::Iack) {
                end - 2 * period
            } else {
                end
            };
        Timing {
            grant,
            sample,
            effect: Some(effect),
            end: Some(end),
        }
    };
    (timing, clocks)
}

const fn resource(master: u8) -> u16 {
    if master == MAIN {
        Resource::Main as u16
    } else {
        Resource::Sound as u16
    }
}

pub(super) fn capturing<X: Exec>(exec: &mut Execution<'_, X>) -> bool {
    X::OBSERVED
        && X::Obs::ENABLED
        && X::Obs::PHYSICAL_EVIDENCE
        && exec.observe(|obs| obs.wants_physical_evidence()) == Some(true)
}

impl NgcdMachine {
    #[allow(clippy::too_many_lines)] // One cycle: DMA start, both buses, the effect and its probes.
    pub(super) fn effect<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        master: u8,
        at: u64,
    ) -> Option<CycleReq> {
        let index = usize::from(master);
        let record = &self.controls.records[index];
        if record.pending_effect() != Some(at) {
            return None;
        }
        let req = *record.req();
        let hooks = exec.policy().hooks();
        if master == MAIN && self.immediate_vram(req, at) {
            if self.stop_without_hypothesis(exec, at, VRAM_HYPOTHESIS) {
                return None;
            }
            self.controls.video_hacks_fired |= 1;
            if X::OBSERVED {
                exec.event(
                    MAIN,
                    &Event::HardwareHypothesis {
                        id: VRAM_HYPOTHESIS,
                        at,
                    },
                );
            }
        }
        let capture = capturing(exec);
        if master == MAIN && Dma::is_start(&req) {
            let _scope = hooks.scope(Stage::NgcdDma);
            let start = Dma::prepare(&self.controls, self.memory.video.bank());
            let provenance = exec
                .wants_neo_bus()
                .then(|| start.provenance(&self.controls));
            let transfer = exec.wants_neo_bus().then(|| start.telemetry()).flatten();
            if matches!(start, Start::Transfer(_))
                && self.stop_without_hypothesis(exec, at, dma::HYPOTHESIS)
            {
                return None;
            }
            debug_assert_eq!(record.timing().end, Some(at));
            let receipt = if capture
                && start.telemetry().is_some_and(|(target, _, _)| {
                    exec.observe(|obs| obs.wants_ngcd_dma(target)) == Some(true)
                }) {
                start.receipt(&self.controls)
            } else {
                None
            };
            let event = start.commit(&mut self.memory, &mut self.controls, at);
            if let Some(receipt) = receipt {
                let time = exec.time(at);
                exec.observe(|obs| receipt.capture(&self.memory, obs, time));
            }
            self.telemetry_cd_dma(exec, provenance, at);
            self.telemetry_dma(exec, transfer, at);
            if X::OBSERVED
                && let Some(event) = event
            {
                exec.event(MAIN, &event);
            }
        }
        let vram = if capture
            && master == MAIN
            && req.kind.is_write()
            && req.addr & 0xff_ffff == 0x3c_0002
            && exec.observe(|obs| obs.wants_neo_writers()) == Some(true)
        {
            self.memory.video.vram_write_address()
        } else {
            None
        };
        let clears_buffer = capture
            && master == MAIN
            && req.kind.is_write()
            && req.addr & 0xf0_0000 == 0xf0_0000
            && matches!(
                (req.size, req.addr & 0x1ff),
                (Size::Byte, 0x103) | (Size::Word, 0x102)
            )
            && self.controls.decoder.reset_selected();
        let nmi_mark = self.telemetry_nmi_mark(exec);
        let (data, status) = if master == MAIN {
            let _scope = hooks.scope(match req.addr & 0xff_ffff {
                0x3c_0000..=0x3c_000f | 0x40_0000..=0x7f_ffff => Stage::LspcTiming,
                0xe0_0000..=0xef_ffff => Stage::NgcdDma,
                _ => Stage::BusDecode,
            });
            let was_enabled = self.controls.irq.decoder_enabled();
            let polling = self.config.options.speed == super::CdSpeed::Max
                && !req.kind.is_write()
                && !self.controls.decoder.irq_enabled()
                && !self.controls.decoder.ready_for_sector();
            let result = self.memory.main_bus(
                &mut self.controls,
                self.config.profile,
                &req,
                at,
                self.audio.mixer.cdda(),
            );
            if !was_enabled && self.controls.irq.decoder_enabled() {
                self.decoder_reopened(at);
            } else if polling && self.controls.decoder.ready_for_sector() {
                self.polling_acknowledged(at);
            }
            result
        } else {
            let _scope = hooks.scope(match (req.kind, req.addr.to_le_bytes()[0]) {
                (CycleKind::IoRead | CycleKind::IoWrite, 4..=7) => Stage::Ym2610,
                _ => Stage::BusDecode,
            });
            self.memory
                .sound_bus(&mut self.controls, &mut self.audio.chip, &req)
        };
        // Both writes are ordered here, main before sound, even on ties.
        // Sound reads have a fixed map. Forward those at the CPU's After
        // below, immediately following any Z80 decode association.
        if capture && !(master == SOUND && matches!(req.kind, CycleKind::Fetch | CycleKind::Read)) {
            let time = exec.time(at);
            exec.observe(|obs| {
                if let Some(address) = vram {
                    let [lo, hi, ..] = data.to_le_bytes();
                    let value =
                        u16::from_be_bytes([if req.size == Size::Word { hi } else { lo }, lo]);
                    obs.neo_vram_write(time, address, value);
                }
                if clears_buffer {
                    obs.ngcd_buffer(time, None);
                }
                self.memory
                    .capture(&self.controls, obs, &req, time, (data, status));
            });
        }
        self.telemetry_effect(exec, &req, (data, status), nmi_mark, at);
        let record = &mut self.controls.records[index];
        record.mark_sample_taken();
        assert!(record.apply_effect(data, status));
        exec.apply(
            resource(master),
            &Apply {
                source: SourceId::Master(master),
                class: if req.kind.is_write() {
                    Class::Change
                } else {
                    Class::Sample
                },
                at: exec.time(at),
                order: master,
                addr: req.addr,
                written: req.data,
                sampled: data,
                status,
            },
        );
        if X::OBSERVED && exec.stopping() {
            let event = ProbeEvent::After {
                master,
                addr: req.addr,
                size: req.size,
                pc: None,
                kind: req.kind,
                data,
                at,
            };
            if X::Obs::RULE_EVENTS {
                exec.observe(|obs| {
                    obs.neo_access_registers(&event, || {
                        let cpus = Cpus::at_effect(&self.main, &self.sound, &self.audio.chip);
                        rule_context(&cpus, &self.controls, &self.memory, at)
                    });
                });
            }
            exec.probe(&event);
        }
        Some(req)
    }

    fn stop_without_hypothesis<X: Exec>(
        &self,
        exec: &mut Execution<'_, X>,
        at: u64,
        id: HackId,
    ) -> bool {
        if self.hypotheses.used(id) {
            return false;
        }
        exec.stop_device(
            at,
            HYPOTHESIS_SOURCE,
            top_vdp::RenderError::DisabledHacks(crate::VideoHacks::STRICT.with(id, true)),
        );
        true
    }

    fn immediate_vram(&self, req: CycleReq, at: u64) -> bool {
        let addr = req.addr as usize & 0xff_ffff;
        let write = req.kind.is_write();
        let word = req.size == Size::Word;
        if req.kind == CycleKind::Pin || req.kind == CycleKind::Iack {
            return false;
        }
        if !(0x3c_0000..=0x3c_000e).contains(&addr) || addr & 1 != 0 || !word && !write {
            return false;
        }
        let [lo, hi, ..] = req.data.to_le_bytes();
        let value = u16::from_be_bytes([if word { hi } else { lo }, lo]);
        self.memory
            .video
            .needs_immediate_vram(addr & 15, write, value, at)
    }
}

fn rule_context(cpus: &Cpus<'_>, controls: &Controls, memory: &Memory, at: u64) -> NeoPcContext {
    let cd = controls.debug_controller();
    cpus.context(
        &memory.video,
        at,
        (controls.sound.command(), controls.sound.result()),
        NeoMapping::Cd {
            upload_area: cd.upload_area,
            sprite_bank: cd.sprite_bank,
            pcm_bank: cd.pcm_bank,
            requests: cd.requests,
            dma_mode: controls.dma.mode_word(),
            dma_status: cd.dma_status,
            dma_active: cd.release_edge.is_some(),
            irq_mask: cd.cd_mask,
            irq_pending: cd.irq_pending,
            irq_status: cd.irq_status,
        },
    )
}

pub(super) struct Port<'a, 'e, X: Exec> {
    exec: &'a mut Execution<'e, X>,
    until: u64,
    master: u8,
    peer: Peer<'a>,
    controls: &'a mut Controls,
    memory: &'a mut Memory,
    capture: bool,
    returned: Option<CycleReq>,
}

impl<'a, 'e, X: Exec> Port<'a, 'e, X> {
    pub(super) fn new(
        exec: &'a mut Execution<'e, X>,
        until: u64,
        peer: Peer<'a>,
        controls: &'a mut Controls,
        memory: &'a mut Memory,
    ) -> Self {
        Self {
            capture: capturing(exec),
            returned: None,
            exec,
            until,
            master: match peer {
                Peer::Sound(..) => MAIN,
                Peer::Main(..) => SOUND,
            },
            peer,
            controls,
            memory,
        }
    }

    fn registers(&mut self, sample: RegisterSample, usp: u32, ssp: u32) {
        if !Self::RULE_REGISTERS {
            return;
        }
        let Some(observer) = self.exec.policy_mut().observer() else {
            return;
        };
        if let (
            true,
            RegisterSample::M68k {
                pc: Some(pc),
                address,
                ..
            },
        ) = (self.capture, sample)
        {
            observer.ngcd_program(pc, address[0], self.memory.ram[PROGRAM].bytes());
        }
        observer.neo_pc_registers(sample, || {
            rule_context(
                &self.peer.at_start(sample, usp, ssp),
                self.controls,
                self.memory,
                self.until - 1,
            )
        });
    }

    fn private_access(&mut self, req: &CycleReq) -> Option<u32> {
        let _scope = self.exec.policy().hooks().scope(Stage::BusDecode);
        match (self.master, req.kind) {
            (MAIN, CycleKind::Pin | CycleKind::Iack) => None,
            (MAIN, _) => self.memory.main_memory(self.controls, req),
            (SOUND, CycleKind::Fetch | CycleKind::Read | CycleKind::Write) => {
                Some(u32::from(self.memory.sound_ram(req)))
            }
            _ => None,
        }
    }
}

impl<X: Exec> Bus for Port<'_, '_, X> {
    const OBSERVED: bool = X::OBSERVED;
    const COUNT_STEPS: bool = X::COUNTED;
    const DECODE_EVIDENCE: bool = X::OBSERVED && X::Obs::ENABLED && X::Obs::PHYSICAL_EVIDENCE;

    fn wants_decode_evidence(&self) -> bool {
        self.capture
    }

    fn decode_sequence(&self) -> Option<u32> {
        self.returned.map(|req| req.seq)
    }

    fn decode_evidence(&mut self, event: top_bus::observe::DecodeEvent) {
        // Observed execution always runs one edge at a time (run_cpus).
        let at = self.exec.time(self.until - 1);
        self.exec.observe(|obs| obs.physical_decode(at, event));
    }

    const STACK_BOUNDARIES: bool = X::OBSERVED && X::Obs::STACK_BOUNDARIES;
    const RULE_REGISTERS: bool = X::OBSERVED && X::Obs::RULE_EVENTS;

    fn stack_boundary(&mut self, event: top_bus::observe::StackBoundary) {
        // Neither CPU banks its stack, so the bank slot of the shared channel is zero.
        if let Some(observer) = self.exec.policy_mut().observer() {
            observer.md_stack(self.master, event, 0);
        }
    }

    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        Self::RULE_REGISTERS && self.exec.policy().wants_pc_registers(master, pc)
    }

    fn m68k_pc_registers(&mut self, sample: RegisterSample, usp: u32, ssp: u32) {
        self.registers(sample, usp, ssp);
    }

    fn pc_registers(&mut self, sample: RegisterSample) {
        self.registers(sample, 0, 0);
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        debug_assert_eq!(req.master, self.master);
        debug_assert!(req.request.edge < self.until);
        let index = usize::from(self.master);
        debug_assert_eq!(self.controls.records[index].phase(), RecordPhase::Idle);
        if self.master == MAIN && self.controls.dma.release.is_some() && req.kind != CycleKind::Pin
        {
            self.controls.records[index] = Transaction::posted(*req);
            return Access::Posted;
        }
        let (timing, clocks) = cycle_timing(req);
        // Keep a receipt for ties and cuts. M1 can return its data with
        // the final-T sample still owed. Ordinary Z80 cycles sample first.
        if super::batched::<X>()
            && let (Some(effect), Some(end)) = (timing.effect, timing.end)
            && effect < self.until
            && (self.master == MAIN || req.kind == CycleKind::Fetch)
            && let Some(data) = self.private_access(req)
        {
            return Access::Done(Cycle {
                grant: timing.grant,
                sample: timing.sample,
                effect,
                end,
                data,
                status: CycleStatus::Ok,
            });
        }
        let record = &mut self.controls.records[index];
        *record = Transaction::posted(*req);
        if super::batched::<X>() && timing.end.is_none() {
            // Terminal overflow leaves an open receipt with no retry edge.
            self.until = timing.grant;
        }
        let resource = resource(self.master);
        assert!(record.grant(resource, timing, clocks));
        self.exec.reserve(
            resource,
            &Reservation {
                master: self.master,
                seq: req.seq,
                grant: self.exec.time(timing.grant),
                end: timing.end.map(|edge| self.exec.time(edge)),
            },
        );
        self.exec.count(|c| {
            let master = &mut c.masters[usize::from(self.master)];
            master.cycles += 1;
            master.grants += 1;
            let arbiter = if req.master == MAIN {
                ArbiterId::Main
            } else {
                ArbiterId::Sound
            };
            c.buses[arbiter as usize].grants += 1;
        });
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let index = usize::from(master);
        let record = &self.controls.records[index];
        debug_assert!(record.granted(master, seq));
        let req = *record.req();
        // An earlier device edge or cut can leave a private grant open.
        // Finish it here only after any earlier sample and strictly before
        // the new bound. Shared effects always return to step_devices.
        if super::batched::<X>()
            && record
                .pending_effect()
                .is_some_and(|effect| effect < self.until)
            && let Some(data) = self.private_access(&req)
        {
            let record = &mut self.controls.records[index];
            record.mark_sample_taken();
            assert!(record.apply_effect(data, CycleStatus::Ok));
        }
        let record = &mut self.controls.records[index];
        let Some(cycle) = record.retire() else {
            return Finish::Pending;
        };
        debug_assert!(cycle.effect < self.until);
        if self.capture && master == SOUND && matches!(req.kind, CycleKind::Fetch | CycleKind::Read)
        {
            self.returned = Some(req);
        }
        self.exec.event(
            master,
            &Event::Cycle {
                seq,
                target: resource(master),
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
        Finish::Done(cycle)
    }

    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        // Asynchronous board and sound resets cancel the whole receipt
        // before either CPU runs. CPU-initiated Pin cycles are bus strobes.
        self.controls.records[usize::from(self.master)]
            .abandon()
            .unwrap_or(at)
            .max(at)
    }

    fn dismiss(&mut self, _master: u8, _at: u64) {}

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.controls.records[usize::from(master)].granted(master, seq)
    }

    fn until(&self) -> u64 {
        self.until.min(self.exec.target())
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }

    fn step(&mut self) {
        self.exec
            .count(|c| c.masters[usize::from(self.master)].steps += 1);
    }

    fn z80_nmi_accepted(&mut self, sample: u64, edge: u64) {
        self.exec.accepted_nmi(sample, edge, self.until - 1);
    }

    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.set_interrupt_acceptance(self.master, accepted);
    }

    fn committed(&mut self, at: u64) {
        self.exec.note_commit(self.master, at);
    }

    fn boundary_horizon(&self) -> u64 {
        self.exec.target()
    }

    fn retain_boundary(&mut self, master: u8, at: u64, handler_pc: Option<u32>) {
        self.exec.announce_boundary(master, at, handler_pc);
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if !Self::OBSERVED {
            return;
        }
        if let (ProbeEvent::After { at, data, .. }, Some(req)) = (*event, self.returned.take()) {
            let time = self.exec.time(at);
            self.exec.observe(|obs| {
                self.memory
                    .capture(self.controls, obs, &req, time, (data, CycleStatus::Ok));
            });
        }
        if !self.exec.stopping()
            || !matches!(
                event,
                ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. }
            )
        {
            self.exec.probe(event);
        }
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        self.exec.probe_committed(event, Some(commit));
    }
}
