// SPDX-License-Identifier: MPL-2.0
//! Two independent CPU buses on one board, with shared effects ordered by the
//! scheduler (ADR-0021 "What happens at one tick").

use super::{
    MAIN, NeoGeoConfig, SOUND, later,
    memory::{Controls, Memory, private_main, private_sound, wait_clocks},
};
use crate::ngcd::NeoBusObserve;
use crate::profile::Hooks;
use crate::{ArbiterId, Exec, Execution, Resource};
use top_bus::observe::{NeoPcContext, RegisterSample};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, CycleStatus, Event, Finish, Observer, ProbeEvent,
    RecordPhase, Reservation, SampleAt, Timing, Transaction,
};
use top_time::NeoGeoTimebase;

/// Grant, sample, effect and end edges of one cycle, and its charged clocks.
pub(super) fn cycle_timing(grid: NeoGeoTimebase, req: &CycleReq) -> (Timing, u32) {
    let (period, clocks) = if req.master == MAIN {
        let base = if req.kind == CycleKind::Pin { 0 } else { 4 };
        (
            grid.m68000(),
            base + u32::from(req.extra_clocks) + wait_clocks(req),
        )
    } else {
        // Z80 data-timed M1 and IACK cycles supply the byte before the
        // final-T input sample. Other accesses strobe at the cycle end.
        let base = match req.kind {
            CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
            CycleKind::Iack => 6,
            _ => 3,
        };
        (grid.z80(), base + u32::from(req.extra_clocks))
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

/// Borrow only the other CPU. The running CPU lends its own registers
/// from inside the instruction boundary, before dispatch.
#[derive(Clone, Copy)]
pub(super) enum Peer<'a> {
    Main(&'a top_m68000::M68000),
    Sound(&'a top_z80::Z80),
}

pub(super) struct Port<'a, 'e, X: Exec> {
    exec: &'a mut Execution<'e, X>,
    until: u64,
    master: u8,
    peer: Peer<'a>,
    grid: NeoGeoTimebase,
    decode: bool,
    result_seq: Option<u32>,
    controls: &'a mut Controls,
    memory: &'a mut Memory,
    config: &'a NeoGeoConfig,
}

impl<'a, 'e, X: Exec> Port<'a, 'e, X> {
    pub(super) fn new(
        exec: &'a mut Execution<'e, X>,
        until: u64,
        peer: Peer<'a>,
        grid: NeoGeoTimebase,
        controls: &'a mut Controls,
        memory: &'a mut Memory,
        config: &'a NeoGeoConfig,
    ) -> Self {
        let decode = Self::DECODE_EVIDENCE
            && exec
                .policy_mut()
                .observer()
                .is_some_and(|o| o.wants_physical_evidence() && o.wants_physical_decode());
        Self {
            decode,
            exec,
            until,
            master: match peer {
                Peer::Sound(_) => MAIN,
                Peer::Main(_) => SOUND,
            },
            peer,
            grid,
            result_seq: None,
            controls,
            memory,
            config,
        }
    }

    fn registers(
        &mut self,
        sample: RegisterSample,
        cpus: impl FnOnce() -> (RegisterSample, RegisterSample, u32, u32),
    ) {
        if !Self::RULE_REGISTERS {
            return;
        }
        let Some(observer) = self.exec.policy_mut().observer() else {
            return;
        };
        observer.neo_pc_registers(sample, || {
            let (main, sound, usp, ssp) = cpus();
            let index = self.controls.active_slot();
            let cart = &self.controls.slots[index];
            NeoPcContext {
                main,
                sound,
                usp,
                ssp,
                slot: self.controls.displays.active_slot(),
                cartridge_vectors: self.controls.regs.latch.cartridge_vectors(),
                p_bank: cart.pwin.bank(),
                p_bank_base: cart.p_base(
                    self.config.protection_at(index),
                    self.config.p_len_at(index),
                ),
                z80_banks: cart.banks.banks(),
            }
        });
    }

    fn private_access(&mut self, req: &CycleReq) -> Option<u32> {
        let _scope = self
            .exec
            .policy()
            .hooks()
            .scope(crate::profile::Stage::BusDecode);
        if self.master == MAIN {
            private_main(self.memory, self.controls, self.config, req)
        } else {
            private_sound(self.memory, self.controls, self.config, req)
        }
    }
}

impl<X: Exec> Bus for Port<'_, '_, X> {
    const OBSERVED: bool = X::OBSERVED;
    const COUNT_STEPS: bool = X::COUNTED;
    const STACK_BOUNDARIES: bool = X::OBSERVED && X::Obs::STACK_BOUNDARIES;
    const RULE_REGISTERS: bool = X::OBSERVED && X::Obs::RULE_EVENTS;

    const DECODE_EVIDENCE: bool = X::OBSERVED && X::Obs::ENABLED && X::Obs::PHYSICAL_EVIDENCE;

    fn decode_sequence(&self) -> Option<u32> {
        self.result_seq
    }

    fn wants_decode_evidence(&self) -> bool {
        self.decode
    }

    fn decode_evidence(&mut self, event: top_bus::observe::DecodeEvent) {
        // Observed ports run one tick at a time (ADR-0021). The Z80
        // reports a program byte synchronously inside take_result.
        let at = self.exec.time(self.until - 1);
        if let Some(observer) = self.exec.policy_mut().observer() {
            observer.physical_decode(at, event);
        }
    }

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
        let Peer::Sound(sound) = self.peer else {
            return;
        };
        self.registers(sample, || (sample, sound.state().regs.sample(), usp, ssp));
    }

    fn pc_registers(&mut self, sample: RegisterSample) {
        let Peer::Main(main) = self.peer else { return };
        self.registers(sample, || {
            let regs = main.registers();
            (
                regs.sample(Some(main.debug_pc() & 0xff_ffff)),
                sample,
                regs.usp,
                regs.ssp,
            )
        });
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        debug_assert_eq!(req.master, self.master);
        debug_assert!(req.request.edge < self.until);
        let index = usize::from(self.master);
        debug_assert_eq!(self.controls.records[index].phase(), RecordPhase::Idle);
        let (timing, clocks) = cycle_timing(self.grid, req);
        // Keep a receipt for ties and cuts. A private cycle whose effect
        // lands inside this window completes without one: RAM and ROM cannot
        // see a later device edge, and the other CPU has not run yet.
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
        if timing.end.is_none() {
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
        // An earlier device edge can leave a private grant open. Finish it
        // here only after any earlier sample and strictly before the new
        // bound. Shared effects return to step_devices.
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
        if self.decode {
            self.result_seq = Some(seq);
        }
        Finish::Done(cycle)
    }

    fn abandon(&mut self, _master: u8, at: u64) -> u64 {
        // Board resets cancel the whole receipt before either CPU runs.
        // CPU-initiated Pin cycles are bus strobes.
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
