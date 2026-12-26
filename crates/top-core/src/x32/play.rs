// SPDX-License-Identifier: MPL-2.0
//! Unobserved B/3 executor. Records remain the serial driver's pending actions.
use super::{
    Access, Bus, Cycle, CycleReq, CycleStatus, Exec, Execution, Finish, Limit, Master, MemBlock,
    NEVER, ProbeEvent, ProcessorRequest, ProcessorTime, Receipt, RecordPhase, Retry, SLOTS,
    SampleAt, Sh2Pair, Stop, Storage, Timing, Transaction, board_request, inline_sdram_offset, io,
    pair_timing, processor_request, sdram_data, sdram_offset, storage, target_timing,
};
use crate::x32::{S32xMachine, devices, input, map, pwm, video};

// B0 is a compile-only carry-over. Do not enable until B1 equalizes leaves.
pub(in crate::x32) const PLAY_LEAD: bool = false;

fn count<X: Exec>(exec: &Execution<'_, X>, name: &'static str, value: u64) {
    #[cfg(feature = "x32-bench")]
    if X::STRUCTURAL {
        exec.structural(crate::structural::Record::Count(name, value));
    }
    #[cfg(test)]
    if name == "play.windows" {
        exec.path_hit(crate::exec::SchedulerPath::X32PlayWindow);
    }
    let _ = (exec, name, value);
}

struct Targets<'a> {
    mirror: &'a mut Transaction,
    video: &'a mut video::Video,
    receiver: &'a mut input::Receiver,
    pwm: &'a mut pwm::Pwm,
    fifo: &'a mut super::super::dreq::Fifo,
    map: &'a mut map::Map,
}
impl Targets<'_> {
    fn owns(&self, req: &CycleReq) -> bool {
        self.receiver.fm(req)
    }
    fn milestone(&self, at: u64) -> u64 {
        self.video
            .drain_edge()
            .min(self.video.fill_edge())
            .min(self.video.calendar_latch_edge(at))
            .min(self.video.calendar_switch_edge(at))
            .min(devices::sh_ready::<true>(
                self.video,
                self.mirror,
                self.map.irq.fm,
                self.receiver,
                at,
            ))
    }
    fn generators(&self, at: u64) -> u64 {
        self.receiver.views.iter().fold(
            self.receiver
                .deadline()
                .min(self.video.calendar_raster_edge(at)),
            |edge, view| edge.min(view.pwm.deadline()).min(view.raster.edge(at)),
        )
    }
    fn service<X: Exec>(&mut self, pair: &mut Sh2Pair, at: u64, exec: &Execution<'_, X>) {
        let drain = self.video.drain_edge() == at;
        let service = devices::advance::<true, true, _>(
            &mut devices::State {
                video: self.video,
                pwm: self.pwm,
                fifo: self.fifo,
                receiver: self.receiver,
            },
            self.map,
            self.mirror,
            at,
            false,
            |_, _| (),
        );
        if let Some((req, end)) = service.resolved {
            let slot = usize::from(req.master) - super::super::M_MASTERS;
            assert!(pair.records[slot].resolve_open(end, end, SampleAt::None));
            let mut port = PlayPort::new(
                &mut pair.records,
                &mut pair.sdram,
                at + 1,
                0,
                0,
                false,
                None,
            );
            pair.cpu[slot].synchronize_external(&mut port, &processor_request(req));
            count(exec, "play.device.ready", 1);
        }
        for (hit, name) in [
            (drain, "play.device.drain"),
            (service.fill == at, "play.device.fill"),
            (service.latch == at, "play.device.latch"),
            (service.switch == at, "play.device.swap"),
            (service.first.is_some(), "play.device.first-word"),
        ] {
            if hit {
                count(exec, name, 1);
            }
        }
    }
    fn access(&mut self, req: &CycleReq, at: u64) -> u32 {
        if video::long_vdp(req) {
            let first = self.video.regs.half.take().expect("first Play VDP word");
            let second = CycleReq {
                addr: req.addr + 2,
                size: top_bus::Size::Word,
                data: req.data & 0xffff,
                ..*req
            };
            return u32::from(first.data) << 16 | self.access(&second, at);
        }
        let effect = devices::access::<true>(
            &mut devices::State {
                video: self.video,
                pwm: self.pwm,
                fifo: self.fifo,
                receiver: self.receiver,
            },
            self.map,
            req,
            at,
            None,
        );
        debug_assert!(effect.audio.is_none());
        effect.data
    }
}
fn local(target: Storage, owns: bool) -> bool {
    matches!(
        target,
        Storage::X32Sdram | Storage::X32Sh2Io | Storage::X32BootRom | Storage::X32OpenBus
    ) || owns
        && matches!(
            target,
            Storage::X32DrawPage | Storage::X32Cram | Storage::X32VdpRegisters
        )
}
fn post_counter(req: &CycleReq, target: Storage) -> &'static str {
    if super::super::dreq::Fifo::sh(req) {
        return "play.leave.post.fifo";
    }
    if pwm::Pwm::sh(req) {
        return "play.leave.post.pwm";
    }
    match target {
        Storage::X32Cartridge => "play.leave.post.cart",
        Storage::X32Comm => "play.leave.post.comm",
        Storage::X32AdapterControl => "play.leave.post.control",
        _ => "play.leave.post.video-not-owner",
    }
}

fn grant_count<X: Exec>(
    exec: &Execution<'_, X>,
    target: Storage,
    resumed: bool,
    direct: bool,
    fill: bool,
) {
    let name = match (direct, resumed, target, fill) {
        (true, true, _, _) => "play.grant.resumed.sdram",
        (true, false, _, _) => "play.grant.direct.sdram",
        (_, _, Storage::X32Sdram, true) => "play.grant.carried.sdram-fill",
        (_, _, Storage::X32Sdram, false) => "play.grant.carried.sdram",
        (_, _, Storage::X32Sh2Io, _) => "play.grant.carried.io",
        (_, _, Storage::X32BootRom, _) => "play.grant.carried.boot",
        (_, _, Storage::X32OpenBus, _) => "play.grant.carried.open",
        (_, _, Storage::X32DrawPage, _) => "play.grant.carried.page",
        (_, _, Storage::X32Cram, _) => "play.grant.carried.cram",
        _ => "play.grant.carried.vdp",
    };
    count(exec, name, 1);
    count(exec, "pair.grants", 1);
    if direct {
        count(exec, "play.completed.private", 1);
        count(exec, "pair.private.completed", 1);
    }
    #[cfg(feature = "x32-bench")]
    if X::STRUCTURAL {
        exec.structural(crate::structural::Record::Grant(target as u16));
    }
}

/// Hot bus operations borrow no Execution or generic serial port.
struct PlayPort<'a> {
    records: &'a mut [Transaction; SLOTS],
    ram: &'a mut MemBlock,
    bound: u64,
    peer: u64,
    release: u64,
    cache: bool,
    receipt: Option<Receipt>,
    direct: u64,
    escape: bool,
}
impl<'a> PlayPort<'a> {
    fn new(
        records: &'a mut [Transaction; SLOTS],
        ram: &'a mut MemBlock,
        bound: u64,
        peer: u64,
        release: u64,
        cache: bool,
        receipt: Option<Receipt>,
    ) -> Self {
        Self {
            records,
            ram,
            bound,
            peer,
            release,
            cache,
            receipt,
            direct: 0,
            escape: false,
        }
    }
}
impl Bus<ProcessorTime> for PlayPort<'_> {
    const OBSERVED: bool = false;
    fn cycle(&mut self, local: &ProcessorRequest) -> Access {
        let req = &board_request(*local);
        if let Some(Receipt::Grant(key, timing)) = self.receipt
            && key == Retry::new(req, timing.grant)
        {
            self.receipt = None;
            return Access::Granted(timing);
        }
        let slot = usize::from(req.master) - super::super::M_MASTERS;
        if self.records[slot].granted(req.master, req.seq) {
            return Access::Granted(self.records[slot].timing());
        }
        let idle = self.records.iter().all(|r| r.phase() == RecordPhase::Idle);
        if idle
            && req.request.edge >= self.release
            && req.request.edge < self.peer
            && let Some(offset) = inline_sdram_offset(req, self.cache)
        {
            let timing = pair_timing(req, None, req.request.edge);
            let end = timing.end.unwrap();
            // No pending hold may disappear at a handoff to the serial driver.
            if end < self.bound && end <= self.peer {
                let data = sdram_data(self.ram, *req, offset as usize);
                self.release = end;
                self.direct += 1;
                return Access::Done(Cycle {
                    grant: timing.grant,
                    effect: end,
                    end,
                    sample: timing.sample,
                    data,
                    status: CycleStatus::Ok,
                });
            }
        }
        if self.records[slot].phase() == RecordPhase::Idle {
            self.records[slot] = Transaction::posted(*req);
        }
        Access::Posted
    }
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        if let Some(Receipt::Effect(key, cycle)) = self.receipt
            && key.master == master
            && key.seq == seq
            && key.at < self.bound
        {
            self.receipt = None;
            Finish::Done(cycle)
        } else {
            Finish::Pending
        }
    }
    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.escape = true;
        self.bound = self.bound.min(at + 1);
        self.records[usize::from(master) - super::super::M_MASTERS]
            .abandon()
            .unwrap_or(at)
            .max(at)
    }
    fn dismiss(&mut self, _: u8, at: u64) {
        self.escape = true;
        self.bound = self.bound.min(at + 1);
    }
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.records[usize::from(master) - super::super::M_MASTERS].granted(master, seq)
    }
    fn until(&self) -> u64 {
        self.bound
    }
    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal)
    }
    fn probe(&mut self, _: &ProbeEvent) {}
}

impl Sh2Pair {
    fn play_slice<X: Exec>(
        &mut self,
        chip: usize,
        span: (u64, u64),
        release: &mut u64,
        receipt: Option<Receipt>,
        resumed: bool,
        exec: &Execution<'_, X>,
    ) -> bool {
        let (bound, peer) = span;
        let before = self.cpu[chip].retired();
        let mut port = PlayPort::new(
            &mut self.records,
            &mut self.sdram,
            bound,
            peer,
            *release,
            self.cpu[chip].state().cache.ccr & 1 != 0,
            receipt,
        );
        let _chip_scope =
            crate::profile::Hooks::scope(exec.exec.hooks(), crate::profile::Stage::XChip);
        let stop = self.cpu[chip].run(
            &mut port,
            &self.lines[chip].inputs(),
            Limit {
                until: bound,
                steps: u32::MAX,
            },
        );
        *release = (*release).max(port.release);
        let direct = port.direct;
        let escape = port.escape;
        count(exec, "play.slices", 1);
        count(
            exec,
            if self.records[chip].phase() == RecordPhase::Posted {
                "play.bound.own-post"
            } else {
                "play.bound.horizon"
            },
            1,
        );
        let retired = self.cpu[chip].retired() - before;
        count(
            exec,
            if chip == 0 {
                "play.retired.master"
            } else {
                "play.retired.slave"
            },
            retired,
        );
        count(
            exec,
            if chip == 0 {
                "master.retired"
            } else {
                "slave.retired"
            },
            retired,
        );
        for _ in 0..direct {
            grant_count(exec, Storage::X32Sdram, resumed, true, false);
        }
        self.dormant[chip] = stop == Stop::Dormant;
        escape
    }

    #[allow(clippy::too_many_lines)] // Keep collection, effect and grant order together.
    fn play_window<X: Exec>(
        &mut self,
        exec: &Execution<'_, X>,
        from: u64,
        mut end: u64,
        horizon: &'static str,
        targets: &mut Targets<'_>,
    ) -> u64 {
        let _pair_scope =
            crate::profile::Hooks::scope(exec.exec.hooks(), crate::profile::Stage::XPair);
        let mut release = from;
        let mut positions = self.cpu_frontiers();
        let mut dma = self.dma_frontiers(from);
        let mut watchdog = self.watchdog_deadlines();
        let mut retained = None;
        let mut worked = false;
        let mut leave;
        let mut floor = from;
        loop {
            debug_assert_eq!(positions, self.cpu_frontiers());
            let calendar = dma
                .into_iter()
                .chain(watchdog)
                .min()
                .unwrap()
                .min(self.input_frontier());
            let (ready, select, free) = self.bus_frontiers();
            let is_outward = |slot: usize| {
                let r = &self.records[slot];
                !local(
                    storage(
                        r.req(),
                        slot,
                        self.fixture,
                        self.boot_len,
                        self.cartridge_slot,
                    ),
                    targets.owns(r.req()),
                )
            };
            let ready = ready.filter(|key| !is_outward(key.slot()));
            let outward_first = self.records.iter().enumerate().any(|(i, r)| {
                r.phase() == RecordPhase::Posted && r.req().request.edge == select && is_outward(i)
            });
            let select = if outward_first {
                NEVER
            } else {
                select.max(release)
            };
            let device = if targets.receiver.sh_owners().iter().any(|v| *v) {
                targets.milestone(floor)
            } else {
                NEVER
            };
            let running = positions[0].min(positions[1]);
            let at = running
                .min(ready.map_or(select, |r| r.at))
                .min(device)
                .min(calendar);
            if at >= end || at == NEVER {
                count(exec, horizon, 1);
                leave = end;
                break;
            }
            leave = at;
            if calendar <= at {
                count(
                    exec,
                    if dma.contains(&at) {
                        "play.leave.dma-start"
                    } else if watchdog.contains(&at) {
                        "play.leave.watchdog"
                    } else {
                        "play.leave.line-input"
                    },
                    1,
                );
                break;
            }
            if self
                .dormant
                .iter()
                .enumerate()
                .any(|(i, d)| *d && positions[i] <= at)
            {
                count(exec, "play.leave.dormant", 1);
                break;
            }
            if targets.receiver.failed() {
                count(exec, "play.leave.receiver-failed", 1);
                break;
            }
            floor = floor.max(at);
            if device == at {
                targets.service(self, at, exec);
                end = end.min(targets.generators(at + 1));
                worked = true;
                continue;
            }
            if let Some(key) = ready.filter(|r| r.at == at) {
                let slot = key.slot();
                let req = *self.records[slot].req();
                let target = storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot);
                if !local(target, targets.owns(&req)) {
                    count(exec, "play.leave.bus-held", 1);
                    break;
                }
                let data = match target {
                    Storage::X32Sdram => sdram_data(
                        &mut self.sdram,
                        req,
                        sdram_offset(slot, &req, self.fixture) as usize,
                    ),
                    Storage::X32Sh2Io => req.data,
                    Storage::X32BootRom => self.boot[slot][(req.addr & !0x2000_0000) as usize..]
                        [..req.size as usize]
                        .iter()
                        .fold(0, |v, b| (v << 8) | u32::from(*b)),
                    Storage::X32OpenBus => u32::MAX >> ((4 - req.size as u32) * 8),
                    _ => {
                        let data = targets.access(&req, at);
                        assert!(targets.mirror.apply_effect(data, CycleStatus::Ok));
                        targets.mirror.retire().unwrap();
                        data
                    }
                };
                let status = if target == Storage::X32OpenBus {
                    CycleStatus::OpenBus
                } else {
                    CycleStatus::Ok
                };
                assert!(self.records[slot].apply_effect(data, status));
                let cycle = self.records[slot].retire().unwrap();
                count(exec, "play.completed.private", 1);
                count(exec, "pair.private.completed", 1);
                release = release.max(cycle.end);
                end = end.min(targets.generators(at + 1));
                let bound = if io(&req) { at + 1 } else { end };
                let peer = positions[slot ^ 1];
                if self.play_slice(
                    slot,
                    (bound, peer),
                    &mut release,
                    Some(Receipt::Effect(key, cycle)),
                    false,
                    exec,
                ) {
                    count(exec, "play.leave.reset", 1);
                    break;
                }
                positions = self.cpu_frontiers();
                if io(&req) {
                    dma = self.dma_frontiers(at);
                    watchdog = self.watchdog_deadlines();
                }
                retained = (self.cpu[slot].state().fill_beat().is_some_and(|b| b != 0)
                    && self.records[slot].phase() == RecordPhase::Posted)
                    .then_some(slot);
                worked = true;
            } else if running == at {
                let chip = usize::from(positions[1] < positions[0]);
                if self.play_slice(
                    chip,
                    (end.min(calendar), positions[chip ^ 1]),
                    &mut release,
                    None,
                    false,
                    exec,
                ) {
                    count(exec, "play.leave.reset", 1);
                    break;
                }
                positions = self.cpu_frontiers();
                worked = true;
            }
            // Collect the complete same-edge group before choosing a winner.
            let (_, posted, _) = self.bus_frontiers();
            let g = posted.max(release);
            if g >= end {
                continue;
            }
            if positions.iter().any(|p| *p < g) {
                continue;
            }
            for chip in 0..2 {
                if positions[chip] == g && !self.dormant[chip] {
                    self.play_slice(chip, (g + 1, 0), &mut release, None, false, exec);
                    positions = self.cpu_frontiers();
                    worked = true;
                }
            }
            let Some(key) = self.grant_frontier(g, retained.take()) else {
                continue;
            };
            let slot = key.slot();
            let req = *self.records[slot].req();
            let target = storage(&req, slot, self.fixture, self.boot_len, self.cartridge_slot);
            if !local(target, targets.owns(&req)) {
                if positions.into_iter().min().unwrap() == NEVER || !free {
                    count(exec, post_counter(&req, target), 1);
                    break;
                }
                continue;
            }
            let timing = pair_timing(&req, None, g);
            if req.request.edge == g
                && inline_sdram_offset(&req, self.cpu[slot].state().cache.ccr & 1 != 0).is_some()
                && timing.end.unwrap() < end
                && timing.end.unwrap() <= positions[slot ^ 1]
                && self.records[slot ^ 1].phase() == RecordPhase::Idle
            {
                self.records[slot] = Transaction::default();
                self.play_slice(
                    slot,
                    (end, positions[slot ^ 1]),
                    &mut release,
                    None,
                    true,
                    exec,
                );
            } else {
                let fill = self.cpu[slot].state().fill_beat();
                let timing = if video::selects(req.addr, true) {
                    Timing {
                        grant: g,
                        effect: None,
                        end: None,
                        sample: SampleAt::None,
                    }
                } else {
                    target_timing(&req, fill, g, target)
                };
                assert!(self.records[slot].grant(target as u16, timing, 1));
                if video::selects(req.addr, true) {
                    *targets.mirror = self.records[slot];
                }
                grant_count(exec, target, false, false, fill.is_some());
                self.play_slice(
                    slot,
                    (end, 0),
                    &mut release,
                    Some(Receipt::Grant(key, timing)),
                    false,
                    exec,
                );
                release = release.max(timing.end.unwrap_or(g));
            }
            positions = self.cpu_frontiers();
            worked = true;
        }
        if worked {
            count(exec, "play.windows", 1);
        }
        // Phase-1 stop edge; B1 must catch up MD before any serial handover.
        leave.min(end).max(from)
    }
}

impl<const SCI: bool, const GRID: bool, const PEER: bool> S32xMachine<SCI, GRID, PEER> {
    #[allow(clippy::too_many_lines)] // Retain the complete admission/horizon inventory together for B1.
    pub(in crate::x32) fn play_lead<X: Exec>(&mut self, exec: &Execution<'_, X>, from: u64) -> u64 {
        count(exec, "play.attempts", 1);
        let decline = if X::OBSERVED
            || X::STEPPED
            || X::COUNTED
            || exec.exact()
            || self.config.strict
            || exec.device_stop.is_some()
        {
            Some("play.decline.execution")
        } else if !GRID || SCI || !self.slot.island.pair.released || self.slot.island.pair.fixture {
            Some("play.decline.profile")
        } else if self.slot.island.pair.records[2..]
            .iter()
            .any(|r| r.phase() != RecordPhase::Idle)
        {
            Some("play.decline.dmac")
        } else if self.slot.island.pair.outward.is_some()
            || self.slot.island.pair.returned.is_some()
        {
            Some("play.decline.exchange")
        } else if self
            .slot
            .island
            .pair
            .records
            .iter()
            .any(|r| r.is_abandoned() || r.phase() == RecordPhase::Effected)
        {
            Some("play.decline.abandoned")
        } else if (0..2).any(|i| {
            self.slot.island.pair.cpu[i]
                .external_reset_pending(&self.slot.island.pair.lines[i].inputs())
        }) {
            Some("play.decline.reset")
        } else {
            None
        };
        if let Some(name) = decline {
            count(exec, name, 1);
            return from;
        }
        let (end, horizon) = [
            (exec.target, "play.leave.horizon.target"),
            (input::boundary(from), "play.leave.horizon.grid"),
            (
                self.slot.island.receiver.deadline(),
                "play.leave.horizon.receiver",
            ),
            (
                self.slot.island.receiver.views[0].pwm.deadline(),
                "play.leave.horizon.pwm.master",
            ),
            (
                self.slot.island.receiver.views[1].pwm.deadline(),
                "play.leave.horizon.pwm.slave",
            ),
            (
                self.slot.island.receiver.views[0].raster.edge(from),
                "play.leave.horizon.raster.master",
            ),
            (
                self.slot.island.receiver.views[1].raster.edge(from),
                "play.leave.horizon.raster.slave",
            ),
            (
                self.slot.island.video.calendar_raster_edge(from),
                "play.leave.horizon.raster",
            ),
            (
                self.slot.island.fifo.deadline().unwrap_or(NEVER),
                "play.leave.horizon.fifo",
            ),
            (
                self.slot
                    .link
                    .irq_edges
                    .iter()
                    .flatten()
                    .copied()
                    .min()
                    .unwrap_or(NEVER),
                "play.leave.horizon.submitted",
            ),
            (
                self.md.census_reset_deadline(),
                "play.leave.horizon.host-reset",
            ),
            (
                self.slot.island.pair.input_frontier(),
                "play.leave.horizon.line-input",
            ),
        ]
        .into_iter()
        .min_by_key(|&(at, _)| at)
        .unwrap();
        if self
            .slot
            .island
            .pair
            .cpu_frontiers()
            .into_iter()
            .min()
            .unwrap()
            >= end
        {
            count(exec, "play.decline.no-room", 1);
            return from;
        }
        let mut targets = Targets {
            mirror: &mut self.slot.link.pair_comm_cycle,
            video: &mut self.slot.island.video,
            receiver: &mut self.slot.island.receiver,
            pwm: &mut self.slot.island.pwm,
            fifo: &mut self.slot.island.fifo,
            map: &mut self.slot.link.map,
        };
        self.slot
            .island
            .pair
            .play_window(exec, from, end, horizon, &mut targets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::{CycleKind, Size};
    use top_state::{MemClass, MemId};
    use top_time::Time;

    fn write() -> CycleReq {
        CycleReq {
            master: crate::MasterSlot::MasterSh2 as u8,
            seq: 1,
            addr: super::super::SDRAM_BASE,
            size: Size::Word,
            kind: CycleKind::Write,
            data: 0x1234,
            request: Time::md(7),
            fc: 0,
            refresh: None,
            extra_clocks: 0,
        }
    }

    #[test]
    fn direct_sdram_keeps_the_first_stop_end_and_peer_rules() {
        let req = write();
        let end = pair_timing(&req, None, req.request.edge).end.unwrap();
        for (bound, peer, direct) in [
            (end, end, false),
            (end + 1, end - 1, false),
            (end + 1, end, true),
        ] {
            let mut records = [Transaction::default(); SLOTS];
            let mut ram = MemBlock::new(
                MemId {
                    path: *b"TEST",
                    key: 0,
                },
                MemClass::Volatile,
                16,
            );
            let mut port = PlayPort::new(&mut records, &mut ram, bound, peer, 0, true, None);
            let access = port.cycle(&processor_request(req));
            assert_eq!(matches!(access, Access::Done(_)), direct);
            assert_eq!(port.direct, u64::from(direct));
            assert_eq!(port.records[0].phase() == RecordPhase::Posted, !direct);
            assert_eq!(
                &port.ram.bytes()[..2],
                if direct { &[0x12, 0x34] } else { &[0, 0] }
            );
        }
    }

    #[test]
    fn effect_receipt_is_bounded_and_delivered_once() {
        let req = write();
        let timing = pair_timing(&req, None, req.request.edge);
        let at = timing.end.unwrap();
        let key = Retry::new(&req, at);
        let cycle = Cycle {
            grant: timing.grant,
            effect: at,
            end: at,
            sample: SampleAt::None,
            data: req.data,
            status: CycleStatus::Ok,
        };
        let mut records = [Transaction::default(); SLOTS];
        let mut ram = MemBlock::new(
            MemId {
                path: *b"TEST",
                key: 0,
            },
            MemClass::Volatile,
            16,
        );
        let mut port = PlayPort::new(
            &mut records,
            &mut ram,
            at,
            0,
            0,
            false,
            Some(Receipt::Effect(key, cycle)),
        );
        assert_eq!(port.finish(req.master, req.seq), Finish::Pending);
        port.bound = at + 1;
        assert_eq!(port.finish(req.master, req.seq), Finish::Done(cycle));
        assert_eq!(port.finish(req.master, req.seq), Finish::Pending);
    }
}
