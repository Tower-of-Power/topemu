// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
#[cfg(test)]
use top_bus::Flow;
use top_bus::av::{AudioSink, FrameSink};
use top_bus::{Observer, ProbeEvent, SourceId};
use top_state::Slot;
use top_time::{DomainId, Time};

use crate::exec::{
    Boundaries, DebugHistory, Execution, Hit, Pass, RunMark, device_errors, flatten,
    match_announced, site_order, take_ties,
};
use crate::{Composition, Inspect, Rewind, RuleMatch, RunOutcome, StopRequest, StopSite, System};

use super::{Md, MdMachine};

type Matches<R> = Vec<RuleMatch<R>>;

struct PassResult<R> {
    cut: u64,
    hits: Vec<Hit<Matches<R>>>,
    boundaries: Boundaries,
    fault: Option<(u64, top_vdp::RenderError)>,
    provisional: bool,
    check_equality: bool,
    irq_at: [Option<Time>; crate::exec::MAX_MASTERS],
    audit_error: Option<crate::AuditError>,
}

pub(super) mod activity;
pub(crate) use activity::M68kPhaseRegisters;

/// Why a read-only debugger storage operand has no byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PeekError {
    UnsupportedSpace,
    Unmapped,
    DevicePort,
    PartiallyDriven,
}

impl MdMachine {
    fn debug_bus_byte(
        &self,
        route: super::decode::Route,
        req: &top_bus::CycleReq,
        at: Time,
        storage_only: bool,
    ) -> Result<u8, PeekError> {
        use super::decode::Target;
        let cart = self.chips.cart.native().expect("native MD cartridge");
        let index = route.address as usize;
        match route.target {
            Target::SoundRam => self.sound_ram().get(index & 0x1fff).copied(),
            Target::WorkRam => self.work_ram().get(index & 0xffff).copied(),
            Target::TmssRom => self.island.board.firmware_byte(index),
            Target::Cartridge if storage_only && cart.debug_port(route.address) => {
                return Err(PeekError::DevicePort);
            }
            Target::Cartridge => {
                let driven = cart.read_driven(
                    &top_bus::CycleReq {
                        addr: route.address,
                        ..*req
                    },
                    at,
                );
                match driven.mask {
                    0xff => Some(driven.data.to_le_bytes()[0]),
                    0 => None,
                    _ => return Err(PeekError::PartiallyDriven),
                }
            }
            Target::Open | Target::Float | Target::SoundFloat => None,
            _ => return Err(PeekError::DevicePort),
        }
        .ok_or(PeekError::Unmapped)
    }

    pub(crate) fn debug_expansion_byte(
        &self,
        master: crate::MasterSlot,
        address: u32,
        at: Time,
        cd: crate::mcd::Boot,
        adapter: (&crate::x32::map::Map, crate::x32::map::CartridgeSlot),
        expansion: impl FnOnce(crate::x32::decode::MdSelect, u32, &top_bus::CycleReq) -> Option<u8>,
    ) -> Option<u8> {
        use super::scheduler::Devices;
        use crate::x32::{decode::MdSelect, map::Select};
        let limit = match master {
            crate::MasterSlot::M68000 => 0xff_ffff,
            crate::MasterSlot::Z80 => 0xffff,
            _ => return None,
        };
        if address > limit {
            return None;
        }
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            kind: top_bus::CycleKind::Read,
            ..Default::default()
        };
        let route = self.island.board.route(&req);
        match route.expansion_select(&req, Some(cd), Some(adapter)) {
            MdSelect::Host | MdSelect::X32(Select::Host) => self
                .debug_bus_byte(self.chips.route(route, &req), &req, at, true)
                .ok(),
            select => expansion(select, route.address, &req),
        }
    }

    pub(crate) fn debug_md_pc(&self, master: crate::MasterSlot, owed: bool) -> Option<u32> {
        match master {
            crate::MasterSlot::M68000 => self
                .island
                .main
                .debug_location(owed)
                .map(|pc| pc & 0xff_ffff),
            crate::MasterSlot::Z80 => self.island.sound.debug_location(owed).map(u32::from),
            _ => None,
        }
    }

    pub(crate) fn debug_main_pc(&self) -> u32 {
        self.island.main.debug_pc() & 0xff_ffff
    }
}

impl System<Md> {
    /// The native cartridge's ROM image, independent of the current mapping.
    #[must_use]
    pub fn debug_cart_rom(&self) -> Option<&[u8]> {
        Some(self.machine.sys.chips.cart.native()?.debug_rom())
    }

    /// The native cartridge's SRAM, when fitted.
    #[must_use]
    pub fn debug_cart_sram(&self) -> Option<&[u8]> {
        self.machine.sys.chips.cart.native()?.debug_sram()
    }

    /// Resolve a CPU memory view to its physical RAM byte at the current cut.
    #[must_use]
    pub fn debug_ram_offset(
        &self,
        master: crate::MasterSlot,
        address: u32,
    ) -> Option<(top_bus::MdRam, u16)> {
        use super::{decode::Target, scheduler::Devices};
        let limit = match master {
            crate::MasterSlot::M68000 => 0xff_ffff,
            crate::MasterSlot::Z80 => 0xffff,
            _ => return None,
        };
        let sys = &self.machine.sys;
        let board = &sys.island.board;
        if board.pbc || address > limit {
            return None;
        }
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        let route = sys.chips.route(board.route(&req), &req);
        match route.target {
            Target::WorkRam => Some((
                top_bus::MdRam::Work,
                u16::try_from(route.address & 0xffff).ok()?,
            )),
            Target::SoundRam => Some((
                top_bus::MdRam::Sound,
                u16::try_from(route.address & 0x1fff).ok()?,
            )),
            _ => None,
        }
    }

    /// One fully driven byte of a CPU's logical storage view at the current cut.
    /// Decoding uses the same bank, boot and device selects as a live request.
    #[must_use]
    pub fn debug_byte(&self, master: crate::MasterSlot, address: u32) -> Option<u8> {
        self.debug_byte_inner(master, address, false).ok()
    }

    /// One fully driven storage byte for a debugger expression at this cut.
    /// Uses the current logical mapping, including the Z80 bank.
    ///
    /// # Errors
    /// Refuses device ports, unsupported spaces and missing/partially driven bytes.
    pub fn debug_storage_byte(
        &self,
        master: crate::MasterSlot,
        address: u32,
    ) -> Result<u8, PeekError> {
        self.debug_byte_inner(master, address, true)
    }

    fn debug_byte_inner(
        &self,
        master: crate::MasterSlot,
        address: u32,
        storage_only: bool,
    ) -> Result<u8, PeekError> {
        use super::scheduler::Devices;
        let limit = match master {
            crate::MasterSlot::M68000 => 0xff_ffff,
            crate::MasterSlot::Z80 => 0xffff,
            _ => return Err(PeekError::UnsupportedSpace),
        };
        if address > limit {
            return Err(PeekError::Unmapped);
        }
        let sys = &self.machine.sys;
        let board = &sys.island.board;
        if let super::pbc::Media::Pbc(media) = &sys.chips.cart {
            if master != crate::MasterSlot::Z80 {
                return Err(PeekError::UnsupportedSpace);
            }
            let req = top_bus::CycleReq {
                master: master as u8,
                addr: address,
                kind: top_bus::CycleKind::Read,
                size: top_bus::Size::Byte,
                ..Default::default()
            };
            return Ok(media.read(board.route(&req), &board.sound));
        }
        let req = top_bus::CycleReq {
            master: master as u8,
            addr: address,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        let route = sys.chips.route(board.route(&req), &req);
        sys.debug_bus_byte(route, &req, self.cut(), storage_only)
    }

    /// Sample a PBC Z80 I/O address at the current cut without a strobe.
    /// This leaves the buffered data, command phase and IRQ sources intact.
    #[must_use]
    pub fn debug_z80_port(&self, port: u16) -> Option<u8> {
        let sys = &self.machine.sys;
        if !sys.island.board.pbc {
            return None;
        }
        let req = top_bus::CycleReq {
            master: super::SOUND,
            addr: u32::from(port),
            kind: top_bus::CycleKind::IoRead,
            size: top_bus::Size::Byte,
            ..Default::default()
        };
        Some(sys.chips.peek_pbc_port(sys.island.board.route(&req).target))
    }

    /// The current or pending 68000 instruction at a debugger instruction cut.
    #[must_use]
    pub fn main_debug_pc(&self) -> u32 {
        self.machine.sys.island.main.debug_pc() & 0xff_ffff
    }

    /// Instruction at the cut, including an end announced beyond it (Q54).
    #[must_use]
    pub fn debug_location(&self, master: crate::MasterSlot) -> Option<u32> {
        let owed = self.receipts.epoch == self.debug_epoch
            && self.receipts.boundaries[master as usize * 2].is_some();
        self.machine.sys.debug_md_pc(master, owed)
    }

    /// Run an armed, exclusive interval using session-owned recovery and
    /// equality-check storage. Publish the retained video and audio once.
    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<MdMachine>,
        at_ceiling: &mut Slot<MdMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if target.domain != DomainId::Md || target.edge < from.edge {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
            .and_then(|()| at_ceiling.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = exec.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                exec.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.resume.clear();
            }
        }
        self.validate_receipts();
        self.stage_output();
        if let Some(output) = &mut self.machine.sys.chips.output {
            output.capture_palette(video.wants_palette());
        }
        let entry = RunMark::take(exec);
        let outcome = self.run_armed(exec, target, recovery, at_ceiling, &entry);
        let outcome = match outcome {
            RunOutcome::AuditError(_) | RunOutcome::StateError(_) => {
                self.machine.begin_provisional();
                entry.restore(exec);
                match top_state::load(&mut self.machine, recovery) {
                    Ok(()) => outcome,
                    Err(error) => RunOutcome::StateError(error),
                }
            }
            _ => outcome,
        };
        self.publish_output(&outcome, video, audio);
        outcome
    }

    fn run_armed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<MdMachine>,
        at_ceiling: &mut Slot<MdMachine>,
        entry: &RunMark<O::Mark>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut().edge;
        let mut announced = match_announced(exec, &self.receipts.boundaries, target.edge, entry);
        let ceiling = exec
            .future
            .iter()
            .chain(&announced)
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        let mut discovery = self.probe_pass(exec, from, ceiling, Pass::Armed, self.receipts.irq_at);
        if let Some(error) = discovery.audit_error {
            return RunOutcome::AuditError(error);
        }
        let cut = Time::md(discovery.cut);
        let mut ties = Vec::new();
        if discovery.provisional {
            take_ties(&mut discovery.hits, cut.edge, &mut ties);
            entry.restore(exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            let retained =
                self.probe_pass(exec, from, cut.edge, Pass::Retain, self.receipts.irq_at);
            if let Some(error) = retained.audit_error {
                return RunOutcome::AuditError(error);
            }
            discovery.hits = retained.hits;
            discovery.boundaries = retained.boundaries;
            discovery.irq_at = retained.irq_at;
            discovery.check_equality = retained.check_equality;
        }

        self.machine.set_cut(cut);
        if discovery.check_equality && cut.edge != u64::MAX {
            if let Err(error) = self.save(at_ceiling) {
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(exec);
            let output = self.machine.sys.chips.output.take();
            let mut instant =
                self.probe_pass(exec, cut.edge, cut.edge + 1, Pass::Ties, discovery.irq_at);
            mark.restore(exec);
            if let Err(error) = top_state::load(&mut self.machine, at_ceiling) {
                return RunOutcome::StateError(error);
            }
            self.machine.sys.chips.output = output;
            if let Some(error) = instant.audit_error {
                return RunOutcome::AuditError(error);
            }
            take_ties(&mut instant.hits, cut.edge, &mut ties);
            if let Some(fault) = instant.fault.filter(|fault| fault.0 == cut.edge) {
                discovery.fault = Some(fault);
            }
        }

        // A future boundary is matched anew when another command can
        // reach it. This also handles a rule armed after its commit.
        discovery.hits.retain(|hit| match hit.site {
            StopSite::Probe(ProbeEvent::InsnEnd { .. }) | StopSite::HandlerEntry { .. } => {
                hit.cut.edge <= cut.edge
            }
            _ => true,
        });
        let activity = if ties
            .iter()
            .chain(&discovery.hits)
            .chain(&exec.future)
            .any(|hit| needs_activity(hit, cut))
        {
            match self.edge_activity(from, cut, recovery, at_ceiling) {
                Ok(activity) => Some(activity),
                Err(error) => return RunOutcome::StateError(error),
            }
        } else {
            None
        };
        exec.future.append(&mut discovery.hits);
        take_ties(&mut exec.future, cut.edge, &mut ties);
        take_ties(&mut announced, cut.edge, &mut ties);
        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            cut,
            admissions: self.debug_admissions,
        });
        if cut.edge != from {
            exec.resume.clear();
        }
        self.receipts
            .retain(&discovery.boundaries, discovery.irq_at, cut);
        let stops = self.sort_stops(ties, cut, activity.as_ref());
        if let Some((_, error)) = discovery.fault.filter(|fault| fault.0 == cut.edge) {
            RunOutcome::DeviceStopped {
                cut,
                errors: device_errors(error),
                stops,
            }
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    fn sort_stops<R>(
        &self,
        ties: Vec<Hit<Matches<R>>>,
        cut: Time,
        activity: Option<&[crate::MasterActivity; 2]>,
    ) -> Vec<StopRequest<R>> {
        let mut stops = flatten(ties, |hit| {
            let SourceId::Master(id) = hit.source else {
                return None;
            };
            if needs_activity(hit, cut) {
                activity?.get(usize::from(id)).cloned()
            } else {
                None
            }
        });
        stops.sort_by_key(|stop| {
            let source = match stop.source {
                SourceId::Master(id) => (0, u16::from(Md::master_rank(&self.machine.sys, id))),
                SourceId::Device(id) => (1, id),
                SourceId::Stage(id) => (2, id),
                SourceId::Host => (3, 0),
            };
            (
                source,
                stop.at.edge,
                site_order(stop.site),
                stop.occurrence,
                stop.rule_id,
            )
        });
        stops.dedup_by(|a, b| {
            (a.source, a.at, a.site, a.occurrence, a.rule_id)
                == (b.source, b.at, b.site, b.occurrence, b.rule_id)
        });
        stops
    }

    fn probe_pass<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        from: u64,
        target: u64,
        pass: Pass,
        irq_at: [Option<Time>; crate::exec::MAX_MASTERS],
    ) -> PassResult<R>
    where
        O: Observer<Reason = Matches<R>>,
    {
        if O::RULE_EVENTS
            && exec.table == crate::TableKind::Fast
            && exec.steps == core::num::NonZeroU32::MAX
        {
            return self.probe_pass_policy(
                &mut crate::exec::FastInspect(exec),
                from,
                target,
                pass,
                irq_at,
            );
        }
        self.probe_pass_policy(exec, from, target, pass, irq_at)
    }

    fn probe_pass_policy<X: crate::Exec, R>(
        &mut self,
        exec: &mut X,
        from: u64,
        target: u64,
        pass: Pass,
        irq_at: [Option<Time>; crate::exec::MAX_MASTERS],
    ) -> PassResult<R>
    where
        X::Obs: Observer<Reason = Matches<R>>,
    {
        let mut run = Execution::new(exec, target, Md::table(exec.table_kind()));
        run.pass = pass;
        run.from = from;
        run.irq_at = irq_at;
        run.with_matches();
        if X::Obs::RULE_EVENTS
            && matches!(pass, Pass::Armed | Pass::Retain)
            && self.receipts.epoch == self.debug_epoch
            && let Some(observer) = run.exec.observer()
        {
            for fact in self
                .receipts
                .boundaries
                .iter()
                .flatten()
                .filter(|b| b.at.edge >= from)
                .filter_map(|b| b.handler_fact())
            {
                observer.md_announced_handler(&fact);
            }
        }
        self.machine.begin_provisional();
        Md::run(&mut self.machine.sys, &mut run, from);
        let original = run.stop_at;
        let mut cut = original;
        if X::Obs::RULE_EVENTS && matches!(pass, Pass::Armed | Pass::Retain) {
            let hits = &mut run.requests;
            cut = run
                .exec
                .observer()
                .expect("rule observer")
                .md_finish(
                    Time::md(from),
                    Time::md(original),
                    |source, at, occurrence, kind, reason| {
                        hits.push(Hit {
                            site: StopSite::Observed { kind },
                            source: match source {
                                top_bus::observe::SOURCE_M68000 => SourceId::Master(0),
                                top_bus::observe::SOURCE_Z80 => SourceId::Master(1),
                                device => SourceId::Device(device),
                            },
                            at,
                            occurrence,
                            cut: Time::md(at.edge + 1),
                            reason,
                            pending: false,
                        });
                    },
                )
                .edge;
        }
        PassResult {
            cut,
            hits: run.requests,
            boundaries: run.boundaries,
            fault: run.device_stop,
            provisional: cut < original
                || run.device_stop.is_some()
                || run.through.is_some_and(|edge| edge >= cut),
            check_equality: run.frontier_at_target,
            irq_at: run.irq_at,
            audit_error: run.audit_error,
        }
    }
}

fn needs_activity<R>(hit: &Hit<R>, cut: Time) -> bool {
    hit.cut.edge == cut.edge
        && hit.at.edge.checked_add(1) == Some(cut.edge)
        && matches!(hit.source, SourceId::Master(0 | 1))
        && !matches!(hit.site, StopSite::Observed { .. })
}

#[cfg(test)]
#[path = "../../tests/support/debugger.rs"]
mod tests;
