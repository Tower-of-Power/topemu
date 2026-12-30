// SPDX-License-Identifier: MPL-2.0
use super::gate::{self, Gate, Port, Unknown};
use crate::md::MdPass;
use crate::{Exec, Execution, Observer};
use core::num::NonZeroU64;
use top_bus::{
    Access, AsyncIn, Bus, CycleKind, CycleReq, CycleStatus, EdgeRule, Filter, Finish, Limit,
    Master, Receiver, Receiving, RecordPhase, SampleAt, Size, Stop, Timing, Transaction,
};
use top_m68000::{Config, Inputs, M68000};
use top_mcd::word;
use top_state::{MemBlock, MemClass, MemId, Stateful, pod_struct};
use top_time::{ClockDef, DomainId, DomainTimebase, Ratio, Time};

pub(super) const SUB: u8 = 3;
/// Identifier of the Sub CPU in [`Exec::activity`]. Its scheduler slot is taken
/// by another master in the combined machine, so it has its own number there.
pub(crate) const SUB_ACTIVITY: u8 = 7;
/// Without a combined history, a stop at a Sub CPU instruction cuts before a
/// commit at the same edge.
pub(crate) const SUB_PROBE_RULES: crate::ProbeRules = crate::ProbeRules {
    instruction_before_same_edge_commit: true,
    ..crate::ProbeRules::ORDINARY
};
pub(super) const CLOCK: ClockDef = ClockDef {
    domain: DomainId::Cd,
    period: NonZeroU64::new(super::SUB_PERIOD as u64).unwrap(),
    phase: 0,
    cost: Ratio::IDENTITY,
};
pub(super) const CONFIG: Config = Config {
    master: SUB,
    clock: CLOCK,
};
pub(super) const IPL: Receiver = Receiver {
    clock: CLOCK,
    filter: Filter::EqualSamples,
    edge_rule: EdgeRule::Into(7),
};

pub(super) const fn cd(edge: u64) -> Time {
    Time {
        domain: DomainId::Cd,
        edge,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Lines {
    pub reset: AsyncIn,
    pub decided: u64,
    pub awaiting_release: bool,
    pub stopped: bool,
    pub ipl: Receiving<1>,
    pub word_mode: word::Mode,
    pub arbitration: Option<u64>,
}

pod_struct!(Lines {1 => reset: AsyncIn, 2 => decided: u64, 3 => awaiting_release: bool, 4 => stopped: bool, 5 => ipl: Receiving<1>, 6 => word_mode:word::Mode, 7 => arbitration:Option<u64>});

pub(super) struct Island {
    pub diagnostics: crate::diagnostics::Ring,
    pub pac: Option<crate::mld::Bridge>,
    pub pac_cache: Option<alloc::boxed::Box<super::play::PacCache>>,
    pub cpu: M68000,
    pub cdc: super::cdc::Cdc,
    pub buffer: MemBlock,
    pub wave: MemBlock,
    pub pcm: super::pcm::Pcm,
    pub stream: super::Stream,
    pub cdd: super::cdd::Cdd,
    pub inserted: Option<u32>,
    pub ram: MemBlock,
    pub word: MemBlock,
    pub bram: MemBlock,
    pub bram_generation: u64,
    pub lines: Lines,
    pub gate: Gate,
    pub cycle: Transaction,
}

impl Lines {
    pub(super) const fn ipl_time(&self) -> Time {
        self.ipl.changed_at
    }
}

impl Island {
    pub fn new(toc: &super::CdToc, time: &DomainTimebase) -> Self {
        let mut result = Self {
            diagnostics: crate::diagnostics::Ring::default(),
            pac: None,
            pac_cache: None,
            cdc: super::cdc::Cdc::power(),
            buffer: MemBlock::new(
                MemId {
                    path: *b"scd ",
                    key: 3,
                },
                MemClass::Volatile,
                16384,
            ),
            wave: MemBlock::new(
                MemId {
                    path: *b"scd ",
                    key: 4,
                },
                MemClass::Volatile,
                65536,
            ),
            pcm: super::pcm::Pcm::POWER,
            bram: super::bram::power(),
            bram_generation: 0,
            stream: super::Stream::power(),
            cdd: super::cdd::Cdd::power(toc),
            inserted: None,
            cpu: M68000::power_on(CONFIG, crate::cpu_identity::initial_main(), 0),
            ram: MemBlock::new(
                MemId {
                    path: *b"scd ",
                    key: 1,
                },
                MemClass::Volatile,
                512 * 1024,
            ),
            word: MemBlock::new(
                MemId {
                    path: *b"scd ",
                    key: 2,
                },
                MemClass::Volatile,
                256 * 1024,
            ),
            lines: Lines {
                word_mode: word::Mode::POWER,
                arbitration: None,
                reset: AsyncIn {
                    level: 1,
                    edge_id: 1,
                    since: 0,
                    released: None,
                },
                decided: 0,
                awaiting_release: false,
                stopped: false,
                ipl: Receiving::new(0, cd(0), IPL.filter),
            },
            gate: Gate::POWER,
            cycle: Transaction::default(),
        };
        // Cold assertion is already captured. Spend its decision before exposing
        // the powered-on machine, without entering the vector-fetch program.
        let mut play = crate::Play;
        let mut exec = Execution::new(&mut play, 1, &super::FAST);
        let mut port = SubBus::<_, false> {
            exec: &mut exec,
            time,
            at: 0,
            bound: 1,
            record: &mut result.cycle,
            lines: &mut result.lines,
            profile: super::WordRamProfile::default(),
            mode: result.gate.word,
            stamp_end: None,
            held: true,
            exact: true,
        };
        let inputs = Inputs {
            reset: port.lines.reset,
            ..Inputs::default()
        };
        result
            .cpu
            .run(&mut port, &inputs, Limit { until: 1, steps: 1 });
        assert!(result.cpu.held_in_reset() && result.lines.awaiting_release);
        result
    }

    fn pcm_port<X: Exec>(
        &mut self,
        exec: &mut Execution<X>,
        req: &CycleReq,
        edge: u64,
        strict: bool,
    ) -> Result<u16, Unknown> {
        #[cfg(not(feature = "serial-measurement"))]
        let _ = &exec;
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            exec.exec
                .cd_measurement(cd(edge), crate::measurement::CdWork::PcmAccess);
        }
        self.pcm
            .access(req, edge, strict, self.cpu.registers().irc, &mut self.wave)
            .map_err(|_| Unknown::PcmWave)
    }

    fn drive_register(
        &mut self,
        address: u32,
        req: &CycleReq,
        edge: u64,
        config: &super::CdConfig,
        strict: bool,
    ) -> Result<u16, Unknown> {
        let first = config
            .drive
            .align_up(DomainTimebase::new(config.epoch), cd(edge));
        let value = self.cdd.register(address & 0x1fe, req, first, strict)?;
        if address & 0x1fe == 0x34 && req.kind.is_write() {
            self.cdd.note_fader(&mut self.diagnostics);
            self.stream.fade = if self.stream.gain == self.cdd.gain_target {
                None
            } else {
                first.checked_next_multiple_of(top_time::DriveClock::SAMPLE_EDGES)
            };
        }
        Ok(value)
    }
    pub fn cpu_image(&self) -> top_m68000::Scalars {
        let mut state = M68000::scalar_seed(crate::cpu_identity::initial_main(), 0);
        self.cpu.save_scalars(&mut state);
        state
    }

    fn check_gate_write(&self, address: u32, req: &CycleReq) -> Result<(), Unknown> {
        // `crates/top-mcd/src/gate.rs` §14.1: only the odd byte's interval phase remains
        // diagnostic; word and even-byte reloads are measured.
        if address == 0xf8031 && req.size == Size::Byte && req.kind.is_write() {
            return Err(Unknown::TimerPhase);
        }
        if address & !1 == 0xf8000 && req.strobes().1 && req.kind.is_write() && req.data & 1 == 0 {
            return Err(Unknown::ResetFanout);
        }
        if address & !1 == 0xf8002
            && req.kind.is_write()
            && self.gate.word.pending_mode_change(req.data)
        {
            return Err(Unknown::WordRam);
        }
        if address & !1 == 0xf8002
            && req.kind.is_write()
            && self.gate.graphics.active()
            && (req.data & 5 != 0
                || u32::from(self.gate.word.stamp_priority()) != (req.data >> 3) & 3)
        {
            return Err(Unknown::WordRam);
        }
        Ok(())
    }

    fn reset_pcm<X: Exec>(&mut self, exec: &mut Execution<X>, edge: u64, order: u8) {
        self.pcm.reset(&mut self.wave);
        let mut events = exec.cd_events();
        if events.observed() {
            for addr in 0..65536 {
                events.apply(
                    crate::Storage::CdWaveRam,
                    &top_bus::Apply {
                        source: top_bus::SourceId::Master(SUB),
                        class: top_bus::Class::Change,
                        at: cd(edge),
                        order,
                        addr,
                        written: 0,
                        sampled: 0,
                        status: CycleStatus::Ok,
                    },
                );
            }
        }
    }

    fn reset_peripherals<const PAC: bool, X: Exec>(
        &mut self,
        exec: &mut Execution<X>,
        edge: u64,
        order: u8,
        config: &super::CdConfig,
    ) {
        self.reset_pcm(exec, edge, order);
        self.cdc.peripheral_reset();
        exec.cd_events().cdc_reset(edge);
        if PAC {
            let at = config
                .drive
                .align_up(DomainTimebase::new(config.epoch), cd(edge));
            self.cdd = super::cdd::Cdd::power_pac(at);
            self.pac.as_mut().unwrap().transport.delivery_side = None;
        } else {
            self.cdd.reset(config.media(self.inserted));
        }
        self.stream = super::Stream::power();
    }

    #[allow(clippy::too_many_lines)] // One arm per Sub bus target.
    pub fn effect<const PAC: bool, X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        edge: u64,
        strict: bool,
        order: u8,
        config: &super::CdConfig,
    ) -> Result<(), Unknown> {
        if self.cycle.pending_effect() != Some(edge) {
            return Ok(());
        }
        let req = *self.cycle.req();
        let mut word_view = None;
        let data = match req.kind {
            CycleKind::Iack => {
                let level = u8::try_from((req.addr >> 1) & 7).unwrap();
                self.diagnostics.sub_iack(level);
                self.gate.iack(level)
            }
            CycleKind::Pin => return Err(Unknown::ResetFanout),
            _ => {
                let address = crate::mld::sub_address::<PAC>(req.addr);
                if strict {
                    self.check_gate_write(address, &req)?;
                }
                let word = match address {
                    address if PAC && crate::mld::WINDOW.contains(&address) => {
                        let incoming = if req.kind.is_write() {
                            0
                        } else {
                            self.cpu.registers().irc
                        };
                        let when = cd(edge);
                        let edge = config
                            .drive
                            .align_up(DomainTimebase::new(config.epoch), cd(edge));
                        super::play::pac_access(
                            self.pac.as_mut().unwrap(),
                            &mut self.pac_cache,
                            &mut self.stream,
                            &req,
                            incoming,
                            crate::mld::Access {
                                side: config.side(self.inserted),
                                edge,
                                when,
                            },
                        )
                    }
                    0..=0x7ffff => self.gate.prg(Port::Sub, &req, &mut self.ram)?,
                    0x80000..=0xdffff => {
                        if strict && self.lines.arbitration.is_some() {
                            return Err(if self.gate.graphics.active() {
                                Unknown::WordRam
                            } else {
                                Unknown::Refresh
                            });
                        }
                        if strict && !self.lines.word_mode.same_view(self.gate.word) {
                            return Err(Unknown::WordRam);
                        }
                        let mode = self.lines.word_mode;
                        let old = mode.access(Port::Sub, &req, &mut self.word)?;
                        if X::OBSERVED {
                            word_view = Some((mode, Port::Sub, old));
                        }
                        old
                    }
                    0xe0000..=0xeffff => super::bram::access(
                        &mut self.bram,
                        &mut self.bram_generation,
                        &req,
                        strict,
                    )?,
                    0xf0000..=0xf7fff => self.pcm_port(exec, &req, edge, strict)?,
                    0xf8004..=0xf800b => {
                        let was = self.cdc.irq();
                        let before = exec.cd_events().cdc_view(&self.cdc);
                        let result =
                            self.cdc
                                .register(Port::Sub, address & 0x1fe, &req, edge, strict)?;
                        if let Some(before) = before {
                            exec.cd_events().cdc_port(
                                &before,
                                &self.cdc,
                                (Port::Sub, address & 0x1fe),
                                &req,
                                cd(edge),
                            );
                        }
                        if !was && self.cdc.irq() {
                            self.gate.drive_irq |= 32;
                        }
                        result
                    }
                    0xf8068..=0xf8069 | 0xf8100..=0xf81ff if !req.kind.is_write() => {
                        self.gate.read_subcode(address & 0x1fe, strict)?
                    }
                    0xf8034..=0xf804b => {
                        self.drive_register(address, &req, edge, config, strict)?
                    }
                    0xf8058..=0xf8067 => self.gate.graphics.register(
                        address & 0x1fe,
                        &req,
                        edge,
                        self.gate.word.can_start_stamp(strict),
                        strict,
                    )?,
                    0xf8000..=0xf81ff => {
                        if address & !1 == 0xf8000
                            && req.kind.is_write()
                            && req.strobes().1
                            && req.data & 1 == 0
                        {
                            self.reset_peripherals::<PAC, _>(exec, edge, order, config);
                        }
                        let offset = address & 0x1fe;
                        let value = gate::register_sub::<PAC>(
                            &mut self.gate,
                            offset,
                            &req,
                            edge,
                            &mut self.pac,
                        )?;
                        if offset == 2 && req.kind.is_write() && self.diagnostics.enabled() {
                            gate::note_word_ram(&self.gate, &mut self.diagnostics);
                        }
                        value
                    }
                    0xf8200..=0xfffff => return Err(Unknown::Reserved),
                    _ => return Err(Unknown::BusEffect),
                };
                if req.size == Size::Byte {
                    u32::from(word.to_be_bytes()[(req.addr & 1) as usize])
                } else {
                    u32::from(word)
                }
            }
        };
        if X::OBSERVED {
            let timing = self.cycle.timing();
            exec.cd_events().event(
                SUB,
                &top_bus::Event::Cycle {
                    seq: req.seq,
                    target: 0,
                    kind: req.kind,
                    addr: req.addr,
                    data,
                    status: CycleStatus::Ok,
                    request: req.request.edge,
                    grant: timing.grant,
                    effect: edge,
                    end: timing.end.expect("priced Sub grant"),
                },
            );
        }
        exec.cd_events()
            .sub_origin(self, &req, edge, data, word_view.map(|(_, _, old)| old));
        super::observe::<PAC, _>(exec, &req, cd(edge), data, order, word_view);
        assert!(self.cycle.apply_effect(data, CycleStatus::Ok));
        Ok(())
    }

    /// A dormant CPU can cross clocks without entering the instruction engine.
    /// The caller clips this certificate at every Main effect or change of pins.
    pub fn can_skip(&self) -> bool {
        // The CPU samples the old IPL on the filter's change edge.
        // An asserted level can still wake STOP on the following edge.
        (self.cpu.held_in_reset() && !self.gate.released
            || self.lines.stopped && self.gate.released && self.gate.level() == 0)
            && self.lines.reset.level == u8::from(!self.gate.released)
            // A coincident CPU poll still sees the previous filtered level.
            && (!self.lines.stopped || self.cpu.now() > self.lines.ipl.seen_at)
            && self.lines.ipl.seen == self.gate.level()
            && self.lines.ipl.taps[0] == self.gate.level()
            && self.lines.ipl.level == self.gate.level()
            && self.cycle.phase() == RecordPhase::Idle
            && (!self.gate.granted || self.gate.requested || !self.gate.released)
    }
    pub fn skip(&mut self, t: &DomainTimebase, last: u64) {
        self.cpu.skip_to(last);
        self.lines.ipl.advance(t, &IPL, cd(last));
    }
    pub fn drive_ipl(&mut self, t: &DomainTimebase, at: Time) {
        let level = self.gate.level();
        if self.lines.ipl.level != level {
            self.lines.ipl.drive(t, &IPL, level, at);
        }
    }

    pub fn step<const PAC: bool, X: Exec>(
        &mut self,
        time: &DomainTimebase,
        edge: u64,
        exec: &mut Execution<'_, X>,
        profile: super::WordRamProfile,
    ) {
        let exact = exec.exact();
        let asserted = u8::from(!self.gate.released);
        let wants_bus = self.gate.requested || asserted != 0;
        if !wants_bus {
            self.gate.granted = false;
        } else if !self.lines.stopped && self.cycle.phase() != RecordPhase::Granted {
            self.gate.granted = true;
        }
        let reset = &mut self.lines.reset;
        if asserted != reset.level {
            reset.level = asserted;
            if asserted == 0 {
                reset.released = Some(edge);
            } else {
                reset.edge_id += 1;
                reset.since = edge;
                reset.released = None;
            }
        }
        self.lines.ipl.advance(time, &IPL, cd(edge));
        let inputs = Inputs {
            reset: *reset,
            ipl: self.lines.ipl.sample(time, &IPL, edge),
        };
        let bound = edge.saturating_add(1);
        let mut port = SubBus::<_, PAC> {
            exec,
            time,
            at: edge,
            bound,
            record: &mut self.cycle,
            lines: &mut self.lines,
            profile,
            mode: self.gate.word,
            stamp_end: self.gate.graphics.occupied_until(),
            held: self.gate.granted,
            exact,
        };
        // Exact spends one stop point per entry. A phase at the same edge
        // remains eligible, including a result owed to the caller.
        let stop = loop {
            let debug = if X::OBSERVED {
                port.exec.exec.activity(SUB_ACTIVITY)
            } else {
                None
            };
            let before = debug.map(|_| crate::md::M68kPhaseRegisters::sample(&self.cpu));
            let stop = self.cpu.run(
                &mut port,
                &inputs,
                Limit {
                    until: bound,
                    steps: if exact { 1 } else { u32::MAX },
                },
            );
            if let Some(before) = before
                && let Some(activity) = port.exec.exec.activity(SUB_ACTIVITY)
            {
                before.record(&self.cpu, activity);
            }
            if !exact || stop != Stop::Bound || self.cpu.now() >= bound {
                break stop;
            }
        };
        debug_assert!(!port.lines.awaiting_release || self.cpu.held_in_reset());
        if stop == Stop::Dormant {
            self.cpu.skip_to(edge);
        }
        // The Sony/Funai STOP probe also denies a request combined with
        // reset. Retain the refusal while the original request is present.
        port.lines.stopped = (port.lines.stopped && wants_bus)
            || (stop == Stop::Dormant && !self.cpu.held_in_reset());
    }
}

struct SubBus<'a, 'b, X: Exec, const PAC: bool> {
    exec: &'a mut Execution<'b, X>,
    time: &'a DomainTimebase,
    at: u64,
    bound: u64,
    record: &'a mut Transaction,
    lines: &'a mut Lines,
    profile: super::WordRamProfile,
    mode: word::Mode,
    stamp_end: Option<u64>,
    held: bool,
    exact: bool,
}

impl<X: Exec, const PAC: bool> Bus for SubBus<'_, '_, X, PAC> {
    const OBSERVED: bool = X::OBSERVED;
    const RULE_REGISTERS: bool = X::OBSERVED && X::Obs::RULE_EVENTS;
    const STACK_BOUNDARIES: bool = X::OBSERVED && X::Obs::STACK_BOUNDARIES;
    fn stack_boundary(&mut self, event: top_bus::observe::StackBoundary) {
        if let Some(observer) = self.exec.exec.observer() {
            // The Sub has no Z80 bank selector. Use its combined master ID.
            observer.md_stack(SUB_ACTIVITY, event, 0);
        }
    }
    const INSTRUCTION_BYTES: bool = X::OBSERVED && X::Obs::MD_BYTES;
    fn instruction_bytes(&mut self, address: u32, bytes: &[u8]) {
        if Self::INSTRUCTION_BYTES {
            self.exec
                .cd_events()
                .instruction_bytes(SUB_ACTIVITY, self.at, address, bytes);
        }
    }
    const COUNT_STEPS: bool = X::COUNTED;
    fn step(&mut self) {
        self.exec.cd_events().count(SUB, |c| c.steps += 1);
    }
    fn probe(&mut self, event: &top_bus::ProbeEvent) {
        if X::OBSERVED {
            self.exec.cd_events().probe(event, None, self.time);
        }
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.exec.cd_wants_pc_registers(master, pc)
    }
    fn pc_registers(&mut self, registers: top_bus::observe::RegisterSample) {
        self.exec.cd_events().pc_registers(registers);
    }
    fn committed(&mut self, at: u64) {
        self.exec.cd_events().committed(SUB, at);
    }
    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.cd_events().interrupt_at(SUB, accepted);
    }
    fn probe_reset(&mut self, master: u8, decision: u64, free: u64) {
        if X::OBSERVED {
            self.exec.cd_events().probe(
                &top_bus::ProbeEvent::Accept {
                    master,
                    at: decision,
                    kind: top_bus::InputKind::Reset,
                },
                Some(free),
                self.time,
            );
        }
    }
    fn boundary_horizon(&self) -> u64 {
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            return 0;
        }
        self.exec.cd_boundary_horizon(self.at)
    }
    fn boundary(&mut self, master: u8, at: u64, pc: Option<u32>, commit: u64) {
        #[cfg(feature = "serial-measurement")]
        if pc.is_none() && X::MEASURE {
            self.exec
                .exec
                .cd_measurement(cd(at), crate::measurement::CdWork::SubInstruction);
        }
        if X::OBSERVED || X::STEPPED {
            let commit = if X::OBSERVED { commit } else { self.at };
            self.exec.cd_events().probe(
                &pc.map_or(top_bus::ProbeEvent::InsnEnd { master, at }, |pc| {
                    top_bus::ProbeEvent::HandlerEntry { master, pc, at }
                }),
                Some(commit),
                self.time,
            );
        }
    }
    fn cycle(&mut self, req: &CycleReq) -> Access {
        if self.record.phase() == RecordPhase::Idle {
            *self.record = Transaction::posted(*req);
        }
        assert_eq!(self.record.req(), req);
        if self.record.phase() == RecordPhase::Posted {
            if self.held {
                return Access::Posted;
            }
            let clocks = 4 + u32::from(req.extra_clocks);
            let end = self.at.saturating_add(4 * u64::from(clocks));
            let word = matches!(crate::mld::sub_address::<PAC>(req.addr), 0x80000..=0xdffff)
                && !matches!(req.kind, CycleKind::Pin | CycleKind::Iack);
            let wait = word && self.mode.sub_wait(crate::mld::sub_address::<PAC>(req.addr));
            self.lines.word_mode = self.mode;
            let select = if word && !wait {
                self.profile
                    .select(self.stamp_end.unwrap_or(0).max(self.at))
            } else {
                self.at
            };
            self.lines.arbitration = (select > self.at).then_some(select);
            let stamp_wait =
                word && !wait && self.stamp_end.is_some_and(|release| release > self.at);
            let end = if stamp_wait {
                end.max(select.saturating_add(1).next_multiple_of(4))
            } else {
                end.saturating_add((select - self.at).next_multiple_of(4))
            };
            let timing = Timing {
                grant: self.at,
                sample: SampleAt::None,
                effect: (!wait).then_some(end),
                end: (!wait).then_some(end),
            };
            assert!(self.record.grant(0, timing, clocks));
            let mut events = self.exec.cd_events();
            events.count(SUB, |c| {
                c.grants += 1;
                c.cycles += 1;
            });
            if X::OBSERVED {
                events.grant(
                    crate::Resource::CdSubBus,
                    top_bus::Reservation {
                        master: SUB,
                        seq: req.seq,
                        grant: cd(timing.grant),
                        end: timing.end.map(cd),
                    },
                );
            }
            #[cfg(feature = "serial-measurement")]
            if X::MEASURE {
                self.exec
                    .exec
                    .cd_measurement(cd(self.at), crate::measurement::CdWork::SubCycle);
                if stamp_wait {
                    self.exec
                        .exec
                        .cd_measurement(cd(self.at), crate::measurement::CdWork::StampWait);
                }
            }
        }
        Access::Granted(self.record.timing())
    }
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        debug_assert!(self.record.granted(master, seq));
        self.record.retire().map_or(Finish::Pending, Finish::Done)
    }
    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.lines.decided = self.lines.reset.edge_id;
        self.lines.awaiting_release = true;
        let end = self.record.abandon();
        if self.record.phase() == RecordPhase::Idle {
            // No outstanding strobe can use a cancelled Word RAM select.
            self.lines.arbitration = None;
        }
        end.unwrap_or(at).max(at)
    }
    fn dismiss(&mut self, _: u8, _: u64) {
        self.lines.decided = self.lines.reset.edge_id;
    }
    fn exit_reset(&mut self, master: u8, at: u64) {
        debug_assert_eq!(master, SUB);
        debug_assert!(at < self.until());
        self.lines.awaiting_release = false;
    }
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.record.granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.bound
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }
    fn fold_start(&self) -> bool {
        !self.exact
    }
}
