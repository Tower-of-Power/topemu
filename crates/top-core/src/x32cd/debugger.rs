// SPDX-License-Identifier: MPL-2.0
//! Exact stops use the joint timeline. The MD window is only a projection of a cut.

use alloc::vec::Vec;
use top_bus::{
    Flow, ProbeEvent, SourceId, av,
    observe::{MdCartByte, StoreId, mars, mcd},
};
use top_state::{Slot, StateError, Synced};
use top_time::{DomainId, DomainTimebase, Time, Timebase};

use super::{Machine, Profile, S32xCd, ids};
use crate::exec::{
    DebugHistory, Hit, JointReceipts, Pass, Receipt, RunMark, flatten, site_order, take_ties_by,
};
use crate::md::{MdPass, OWNER_KEY};
use crate::{
    Composition, Exec, Execution, Inspect, Observer, Rewind, RuleMatch, RunFault, RunOutcome,
    StopSite, System,
};

type Matches<R> = Vec<RuleMatch<R>>;

enum Fault {
    Device(crate::DeviceStop),
    Cd(RunFault),
}

struct Scan<R> {
    hits: Vec<Hit<Matches<R>>>,
    receipts: JointReceipts,
    fault: Option<(Time, Fault)>,
    ceiling: Time,
}

impl S32xCd {
    /// Keep the common MD stores and the entire CD namespace. Only the
    /// adapter's own stores move, as a block after physical Word RAM.
    #[must_use]
    pub const fn adapter_store(id: StoreId) -> StoreId {
        if id.0 < mars::SDRAM.0 || id.0 > mars::ARRAY[1].0 {
            id
        } else {
            StoreId(id.0 - mars::SDRAM.0 + mcd::WORD.0 + 1)
        }
    }

    #[must_use]
    pub const fn adapter_byte(byte: MdCartByte) -> MdCartByte {
        match byte {
            MdCartByte::Storage(id, offset) => MdCartByte::Storage(Self::adapter_store(id), offset),
            other => other,
        }
    }

    /// Translate a core master ID to the debugger's source namespace (source 0 is VDP).
    #[must_use]
    pub const fn debugger_source(master: u8) -> Option<u8> {
        ids::session_source(master)
    }
}

impl System<S32xCd> {
    /// Physical stores for a stopped Exact capture, independent of CPU views.
    #[must_use]
    pub fn debug_x32cd_store(&self, id: StoreId) -> Option<&[u8]> {
        let m = self.machine();
        match id {
            mars::PROGRAM => self.debug_cart_rom(),
            mars::WORK => Some(self.work_ram()),
            mars::SOUND => Some(self.sound_ram()),
            mars::SRAM => m.md.debug_cart_sram(),
            mcd::BIOS => Some(m.config.cd.debug_bios()),
            mcd::PRG => Some(self.cd_prg_ram()),
            mcd::BRAM => Some(self.export_cd_bram()),
            mcd::PCM => Some(m.expansion.island.debug_pcm_ram()),
            mcd::WORD => Some(self.debug_word_ram()),
            mcd::BACKUP
                if matches!(
                    self.debug_mars_mapper(),
                    Some(top_cart::Mapper::CdBackup(_))
                ) =>
            {
                Some(self.export_save())
            }
            _ if id.0 > mcd::WORD.0 => {
                let local = StoreId(id.0 - S32xCd::adapter_store(mars::SDRAM).0 + mars::SDRAM.0);
                m.slot
                    .island
                    .debug_adapter_store(local, m.config.overlay.as_slice())
            }
            _ => None,
        }
    }

    /// Framebuffer writes that wait in the adapter's VDP, oldest first.
    #[must_use]
    pub fn debug_x32cd_frame_queue(&self) -> [Option<crate::S32xBufferedView>; 4] {
        self.machine().slot.island.debug_frame_queue()
    }

    /// Parallel save wiring for physical byte interchange.
    #[must_use]
    pub fn debug_parallel_save(&self) -> Option<top_cart::ParallelSave> {
        match self.machine().md.cartridge_board().ok()?.save {
            top_cart::Save::Parallel(save) => Some(save),
            _ => None,
        }
    }

    #[must_use]
    pub fn debug_mars_mapper(&self) -> Option<top_cart::Mapper> {
        self.machine()
            .md
            .cartridge_board()
            .ok()
            .map(|board| board.mapper)
    }

    /// Application order for combined masters at the same instant.
    #[must_use]
    pub fn debug_md_rank(&self, master: u8) -> u8 {
        S32xCd::master_rank(self.machine(), master)
    }

    /// Install the session's enabled cheat patches on the MD
    /// cartridge ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support {
            rom: self
                .access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.md.set_cheats(patches)),
            ram: true,
        }
    }

    /// Apply one field of cheat RAM writes to MD-side RAM at the
    /// current cut. Returns true when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine().md.cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self
                .access(&crate::md::OWNER_KEY)
                .patch_page(id, page, &bytes)
                .unwrap_or(false);
        }
        changed
    }

    /// Registers and instruction address at the current cut of either 68000.
    #[must_use]
    pub fn debug_68k(&self, sub: bool) -> (crate::M68kRegisters, Option<u32>, u32) {
        use crate::MasterSlot;
        let m = self.machine();
        let receipts = self.joint_receipts();
        if sub {
            let owed = receipts.second_instruction_end_announced(0);
            (
                m.expansion.island.debug_sub_registers(),
                m.expansion.island.debug_sub_pc(owed),
                m.expansion.island.debug_raw_sub_pc(),
            )
        } else {
            let owed = receipts.reference().instruction_end_announced(0);
            (
                m.md.main_registers(),
                m.md.debug_md_pc(MasterSlot::M68000, owed),
                m.md.debug_main_pc(),
            )
        }
    }

    /// Z80 registers and instruction address at the current cut.
    #[must_use]
    pub fn debug_z80(&self) -> (crate::Z80Registers, Option<u32>) {
        let md = &self.machine().md;
        let owed = self.receipts().instruction_end_announced(1);
        (
            md.sound_registers(),
            md.debug_md_pc(crate::MasterSlot::Z80, owed),
        )
    }

    /// Architectural SH-2 state at the current cut.
    #[must_use]
    pub fn debug_sh_registers(&self) -> [top_sh7604::Scalars; 2] {
        self.machine().slot.island.debug_sh_registers()
    }

    /// Lanes of an aligned SH-2 cartridge longword, `None` outside the window.
    #[must_use]
    pub fn debug_sh_cart(&self, address: u32) -> Option<[MdCartByte; 4]> {
        let m = self.machine();
        let lanes = m.slot.island.debug_sh_cart(&m.md, address)?;
        Some(lanes.map(S32xCd::adapter_byte))
    }

    /// Physical lane in the joint CDL dictionary. Translate the adapter
    /// only after the bus select has given disc boot its precedence.
    #[must_use]
    pub fn debug_symbol_byte(&self, master: u8, address: u32) -> Option<MdCartByte> {
        use crate::x32::{decode::MdSelect, map::Select};
        let m = self.machine();
        let cd = &m.expansion.island;
        let island = &m.slot.island;
        if master == 7 {
            return cd.debug_symbol_byte(&m.config.cd, true, address);
        }
        if master >= 3 {
            return island
                .debug_sh_symbol(&m.md, master, address)
                .map(S32xCd::adapter_byte);
        }
        m.md.debug_symbol_byte(
            master,
            address,
            Some(m.config.cd.boot()),
            Some((&m.slot.link.map, m.config.slot)),
            |select, at| match select {
                MdSelect::CdBios | MdSelect::CdPort => {
                    cd.debug_symbol_byte(&m.config.cd, false, at)
                }
                MdSelect::X32(Select::Adapter) => {
                    island.debug_adapter_symbol(at).map(S32xCd::adapter_byte)
                }
                _ => None,
            },
        )
    }

    /// Read mapped storage without asserting any device strobes.
    #[must_use]
    pub fn debug_cpu_byte(&self, master: u8, address: u32) -> Option<u8> {
        use crate::MasterSlot;
        use crate::x32::{decode::MdSelect, map::Select};
        let m = self.machine();
        match master {
            0 | 1 => m.md.debug_expansion_byte(
                if master == 0 {
                    MasterSlot::M68000
                } else {
                    MasterSlot::Z80
                },
                address,
                self.next_md_tick(),
                m.config.cd.boot(),
                Some((&m.slot.link.map, m.config.slot)),
                |select, address, req| match select {
                    MdSelect::CdBios | MdSelect::CdPort => {
                        m.expansion.island.debug_main_byte(&m.config.cd, address)
                    }
                    MdSelect::X32(Select::Cartridge(offset)) => {
                        m.md.peek_sh_cart(req, offset, self.next_md_tick().edge)
                            .ok()
                            .map(|value| value.to_le_bytes()[0])
                    }
                    MdSelect::X32(Select::Adapter) => {
                        m.slot.island.debug_video_byte(address, false)
                    }
                    _ => None,
                },
            ),
            3 | 4 => m
                .slot
                .island
                .debug_sh_storage(&m.md, self.next_md_tick().edge, master, address)
                .or_else(|| m.slot.island.debug_video_byte(address, true)),
            7 => m.expansion.island.debug_sub_byte(address),
            _ => None,
        }
    }

    /// Byte offset in physical Word RAM, independent of the current bank and owner.
    #[must_use]
    pub fn debug_word_byte(&self, offset: usize) -> Option<u8> {
        self.debug_word_ram().get(offset).copied()
    }

    /// Physical Word RAM before bank selection and cell mapping.
    #[must_use]
    pub fn debug_word_ram(&self) -> &[u8] {
        self.machine().expansion.island.debug_word_ram()
    }

    /// Z80 storage independent of the current bus grant.
    #[must_use]
    pub fn sound_ram(&self) -> &[u8] {
        self.machine().md.sound_ram()
    }

    /// Physical SDRAM independent of either SH-2 cache.
    #[must_use]
    pub fn sdram(&self) -> &[u8] {
        self.machine().slot.island.debug_sdram()
    }

    /// Physical page zero or one, independent of the draw/display selection.
    #[must_use]
    pub fn debug_framebuffer(&self, page: usize) -> Option<&[u8]> {
        self.machine().slot.island.debug_framebuffer(page)
    }

    /// The shared 32X palette in bus byte order.
    #[must_use]
    pub fn debug_palette(&self) -> &[u8] {
        self.machine().slot.island.debug_palette()
    }

    /// The full Mode 1 image. A disc boot has no cartridge program.
    #[must_use]
    pub fn debug_cart_rom(&self) -> Option<&[u8]> {
        let md = &self.machine().md;
        if let Some(pro) = md.pro() {
            return pro.debug_program();
        }
        md.debug_cart_rom().filter(|rom| !rom.is_empty())
    }

    /// Compare a reported stop cut with an MD field target on the joint timeline.
    #[must_use]
    pub fn debug_same_instant(&self, a: Time, b: Time) -> bool {
        self.debug_cmp(a, b).is_eq()
    }

    /// Order two instants of any CPU on the joint timeline, without rounding.
    #[must_use]
    pub fn debug_cmp(&self, a: Time, b: Time) -> core::cmp::Ordering {
        self.machine().config.cd.timebase().cmp(a, b)
    }

    /// First MD tick at or after an instant of any CPU.
    #[must_use]
    pub fn debug_md_time(&self, at: Time) -> Time {
        let timebase = self.machine().config.cd.timebase();
        Time::md(timebase.align_up(&crate::mcd::MD, at))
    }

    /// Run an armed Exact debugger command. Both slots must belong to this machine.
    /// Output sinks receive only the retained exclusive interval.
    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        equality: &mut Slot<Machine>,
        video: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        self.run_stoppable_video(exec, target, recovery, equality, video, audio, None)
            .0
    }

    /// Run an armed Exact command with optional MD and MARS layer sinks.
    #[allow(clippy::too_many_arguments)] // The retained prefix has three video sinks.
    pub fn run_stoppable_video<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        equality: &mut Slot<Machine>,
        video: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
        layers: Option<(&mut dyn av::FrameSink, &mut dyn av::FrameSink)>,
    ) -> (RunOutcome<R>, Option<crate::AdapterObservation>)
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut();
        let t = self.machine.sys.config.cd.timebase();
        if S32xCd::reference_bounds(&self.machine.sys, from, target).is_none() {
            return (RunOutcome::InvalidTarget, None);
        }
        if !exec.stopping
            || self.machine.sys.config.profile != Profile::Exact
            || !S32xCd::admits(&self.machine.sys, exec, exec.table_kind())
        {
            return (RunOutcome::InvalidPolicy, None);
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
            .and_then(|()| equality.check(&self.machine))
        {
            return (RunOutcome::StateError(error), None);
        }
        if t.cmp(from, target).is_eq() {
            return (RunOutcome::Reached(from), None);
        }
        if let Err(error) = self.save(recovery) {
            return (RunOutcome::StateError(error), None);
        }
        if let Some(history) = exec.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || !t.is_live(history.cut)
                || !t.cmp(history.cut, from).is_eq()
            {
                exec.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.resume.clear();
            }
        }
        let entry = RunMark::take(exec);
        let md_from = t.align_up(&crate::mcd::MD, from);
        self.machine.sys.slot.island.begin_capture(md_from);
        self.machine
            .sys
            .md
            .begin_output(crate::MdOutput::default(), true);

        let outcome = match self.run_armed(exec, target, recovery, equality, &entry) {
            Ok(outcome) => outcome,
            Err(error) => {
                entry.restore(exec);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                RunOutcome::StateError(error)
            }
        };
        let end = (!matches!(outcome, RunOutcome::StateError(_))).then(|| self.next_md_tick().edge);
        let sys = &mut self.machine.sys;
        let md = sys.md.publish_output(&outcome, &mut (), audio);
        let missing = sys.slot.island.finish_capture(end, md, video, layers);
        (outcome, missing)
    }

    /// Preserve one-use waivers across a new stop at the same physical instant.
    pub fn replace_debug_resume<R>(
        &self,
        resume: &mut crate::ResumeSet,
        stops: &[crate::StopRequest<R>],
    ) {
        resume.replace_in(stops, Some(self.machine.sys.config.cd.timebase()));
    }

    fn run_armed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        equality: &mut Slot<Machine>,
        entry: &RunMark<O::Mark>,
    ) -> Result<RunOutcome<R>, StateError>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut();
        let t = self.machine.sys.config.cd.timebase();
        let entry_receipts = self.joint_receipts();
        let mut announced = matching_receipts(exec, &entry_receipts, from, target, t);
        entry.restore(exec);
        let ceiling = exec
            .future_hits()
            .iter()
            .chain(&announced)
            .fold(target, |ceiling, hit| earlier(t, ceiling, hit.cut));
        let mut retained = scan(
            &mut self.machine,
            exec,
            from,
            ceiling,
            Pass::Scan,
            &entry_receipts,
        );
        let cut = retained
            .hits
            .iter()
            .fold(retained.ceiling, |cut, hit| earlier(t, cut, hit.cut));
        let compare = |at| t.cmp(at, cut);
        let mut ties = Vec::new();
        let mut fault = retained.fault.take().filter(|(at, _)| compare(*at).is_eq());
        if t.cmp(cut, ceiling).is_lt() || fault.is_some() {
            take_ties_by(&mut retained.hits, &mut ties, compare);
            entry.restore(exec);
            top_state::load(&mut self.machine, recovery)?;
            retained = scan(
                &mut self.machine,
                exec,
                from,
                cut,
                Pass::Retain,
                &entry_receipts,
            );
            // Replaying the same exclusive prefix cannot encounter an earlier fault.
            if retained.fault.is_some() {
                return Err(StateError::InvalidScalar);
            }
        }

        self.machine.set_cut(cut);
        if let Some(mut instant) = self.scan_equality(exec, equality, &retained.receipts)? {
            take_ties_by(&mut instant.hits, &mut ties, compare);
            fault = fault.or_else(|| instant.fault.filter(|(at, _)| compare(*at).is_eq()));
        }

        take_ties_by(&mut announced, &mut ties, compare);
        take_ties_by(&mut retained.hits, &mut ties, compare);
        let activity = if ties
            .iter()
            .chain(
                exec.future_hits()
                    .iter()
                    .filter(|hit| compare(hit.cut).is_eq()),
            )
            .any(|hit| needs_activity(t, hit, from, cut))
        {
            Some(self.edge_activity(from, cut, recovery, equality)?)
        } else {
            None
        };
        // A post-event may be committed before a fractional horizon but stop at
        // the next MD tick. Earlier boundary announcements are matched afresh.
        exec.future_hits().extend(
            retained
                .hits
                .into_iter()
                .filter(|hit| compare(hit.at).is_lt()),
        );
        take_ties_by(exec.future_hits(), &mut ties, compare);
        if compare(from).is_lt() {
            exec.resume.clear();
        }
        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            cut,
            admissions: self.debug_admissions,
        });
        let published = self
            .access(&OWNER_KEY)
            .accept_joint_receipts(&retained.receipts);
        assert!(published, "receipts of the published cut");
        let stops = ordered_stops(ties, self.machine.sys.md.reverse_rank(), |hit| {
            if needs_activity(t, hit, from, cut)
                && let SourceId::Master(id) = hit.source
            {
                return activity.as_ref()?.get(usize::from(id)).cloned();
            }
            None
        });
        Ok(match fault.map(|(_, fault)| fault) {
            Some(Fault::Device(stop)) => RunOutcome::DeviceStopped {
                cut,
                errors: alloc::vec![(stop.source, stop.error)],
                stops,
            },
            Some(Fault::Cd(fault)) => fault.outcome(cut),
            None if stops.is_empty() => RunOutcome::Reached(cut),
            None => RunOutcome::Stopped { cut, stops },
        })
    }

    fn scan_equality<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        equality: &mut Slot<Machine>,
        receipts: &JointReceipts,
    ) -> Result<Option<Scan<R>>, StateError>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let cut = self.cut();
        let t = self.machine.sys.config.cd.timebase();
        let Some(next) = after_instant(t, cut) else {
            return Ok(None);
        };
        self.save(equality)?;
        let mark = RunMark::take(exec);
        let sys = &mut self.machine.sys;
        let md_output = sys.md.replace_output(None);
        let x_output = sys.slot.island.replace_capture(None);
        let instant = scan(&mut self.machine, exec, cut, next, Pass::Ties, receipts);
        mark.restore(exec);
        top_state::load(&mut self.machine, equality)?;
        let sys = &mut self.machine.sys;
        sys.md.replace_output(md_output);
        sys.slot.island.replace_capture(x_output);
        Ok(Some(instant))
    }

    fn edge_activity(
        &mut self,
        from: Time,
        cut: Time,
        recovery: &mut Slot<Machine>,
        equality: &mut Slot<Machine>,
    ) -> Result<[crate::MasterActivity; 10], StateError> {
        let t = self.machine.sys.config.cd.timebase();
        let edge = Time::md(t.align_up(&crate::mcd::MD, cut) - 1);
        let start = if t.cmp(edge, from).is_lt() {
            from
        } else {
            edge
        };
        self.save(equality)?;
        let sys = &mut self.machine.sys;
        let md_output = sys.md.replace_output(None);
        let x_output = sys.slot.island.replace_capture(None);
        top_state::load(&mut self.machine, recovery)?;
        if t.cmp(from, start).is_lt() {
            let mut plain = Inspect::trace(crate::Silent, crate::TableKind::Exact);
            self.activity_pass(&mut plain, from, start)?;
        }
        let mut edge = crate::x32::DebuggerEdge::default();
        self.activity_pass(&mut edge, start, cut)?;
        top_state::load(&mut self.machine, equality)?;
        let sys = &mut self.machine.sys;
        sys.md.replace_output(md_output);
        sys.slot.island.replace_capture(x_output);
        Ok(edge.into_activities())
    }

    fn activity_pass<X: Exec>(
        &mut self,
        policy: &mut X,
        from: Time,
        cut: Time,
    ) -> Result<(), StateError> {
        let t = self.machine.sys.config.cd.timebase();
        let md_at = t.align_up(&crate::mcd::MD, from);
        let target = t.align_up(&crate::mcd::MD, cut);
        let mut run = Execution::new(policy, target, S32xCd::table(crate::TableKind::Exact));
        self.machine.begin_provisional();
        self.machine
            .sys
            .advance(&mut run, md_at, cut)
            .map_err(|_| StateError::InvalidScalar)?;
        if run.device_stop.is_some() {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

pub(crate) fn earlier(t: DomainTimebase, a: Time, b: Time) -> Time {
    if t.cmp(a, b).is_gt() { b } else { a }
}

pub(crate) fn after_instant(t: DomainTimebase, at: Time) -> Option<Time> {
    [DomainId::Md, DomainId::Cd, DomainId::Drive]
        .into_iter()
        .map(|domain| {
            let clock = top_time::ClockDef {
                domain,
                ..crate::mcd::MD
            };
            Time {
                domain,
                edge: t.align_after(&clock, at),
            }
        })
        .filter(|&next| t.cmp(at, next).is_lt())
        .reduce(|a, b| earlier(t, a, b))
}

pub(crate) fn matching_receipts<O, R>(
    exec: &mut Inspect<O>,
    receipts: &JointReceipts,
    from: Time,
    target: Time,
    t: DomainTimebase,
) -> Vec<Hit<Matches<R>>>
where
    O: Observer<Reason = Matches<R>>,
{
    receipts
        .announcements()
        .filter(|b| t.cmp(b.at(), from).is_ge() && t.cmp(b.at(), target).is_le())
        .filter_map(|b| {
            if !O::ENABLED {
                return None;
            }
            let Flow::Stop(reason) = exec.obs.probe(&b.event(), false) else {
                return None;
            };
            let mut hit = b.hit(reason);
            if hit.pending {
                exec.resume
                    .filter(&mut hit.reason, hit.site, hit.at, hit.occurrence);
            }
            (!hit.reason.is_empty()).then_some(hit)
        })
        .collect()
}

fn scan<O, R>(
    machine: &mut Synced<Machine>,
    exec: &mut Inspect<O>,
    from: Time,
    target: Time,
    pass: Pass,
    receipts: &JointReceipts,
) -> Scan<R>
where
    O: Observer<Reason = Matches<R>> + Rewind,
{
    let t = machine.sys.config.cd.timebase();
    let md_from = t.align_up(&crate::mcd::MD, from);
    let md_target = t.align_up(&crate::mcd::MD, target);
    let run = Execution::new(exec, md_target, S32xCd::table(exec.table_kind()));
    let mut run = run.with_joint_matches::<S32xCd, _>(md_from, pass, receipts);
    if O::RULE_EVENTS && pass != Pass::Ties {
        for fact in receipts
            .reference()
            .announcements()
            .filter(|b| t.cmp(b.at(), from).is_ge())
            .filter_map(Receipt::handler_fact)
        {
            run.exec.obs.md_announced_handler(&fact);
        }
    }
    machine.begin_provisional();
    let advanced = t.cmp(from, target).is_lt();
    let cd_fault = advanced
        .then(|| machine.sys.advance(&mut run, md_from, target))
        .and_then(Result::err)
        .map(|(at, fault)| (at, Fault::Cd(fault)));
    let fault = run
        .device_stop
        .map(|stop| (stop.at, Fault::Device(stop)))
        .or(cd_fault);
    let mut ceiling = fault
        .as_ref()
        .map_or(target, |(at, _)| earlier(t, target, *at));
    if O::RULE_EVENTS && pass != Pass::Ties {
        let hits = &mut run.requests;
        let end = Time::md(t.align_up(&crate::mcd::MD, ceiling));
        let observed = run.exec.obs.md_finish(
            Time::md(md_from),
            end,
            |source, at, occurrence, kind, reason| {
                hits.push(Hit {
                    site: StopSite::Observed { kind },
                    source: match source {
                        top_bus::observe::SOURCE_M68000 => SourceId::Master(0),
                        top_bus::observe::SOURCE_Z80 => SourceId::Master(1),
                        device => SourceId::Device(device),
                    },
                    at,
                    cut: Time::md(at.edge.saturating_add(1)),
                    occurrence,
                    reason,
                    pending: false,
                });
            },
        );
        ceiling = earlier(t, ceiling, observed);
    }
    let mut report = run.finish_joint::<S32xCd>(&machine.sys);
    let mut receipts = receipts.clone();
    if advanced {
        let accepted =
            receipts.accept::<S32xCd>(&machine.sys, &report.pass.receipts, &report.second, target);
        assert!(accepted, "a pass announces on the joint timeline");
    }
    report.pass.hits.retain(|hit| !hit.reason.is_empty());
    Scan {
        hits: report.pass.hits,
        receipts,
        fault,
        ceiling,
    }
}

fn needs_activity<R>(t: DomainTimebase, hit: &Hit<R>, from: Time, cut: Time) -> bool {
    t.cmp(hit.at, from).is_ge()
        && matches!(hit.source, SourceId::Master(_))
        && !matches!(hit.site, StopSite::Observed { .. })
        && t.cmp(Time::md(t.align_after(&crate::mcd::MD, hit.at)), cut)
            .is_eq()
}

pub(crate) fn ordered_stops<R>(
    hits: Vec<Hit<Matches<R>>>,
    reverse: bool,
    activity: impl Fn(&Hit<Matches<R>>) -> Option<crate::MasterActivity>,
) -> Vec<crate::StopRequest<R>> {
    let mut stops = flatten(hits, |hit| {
        activity(hit).or_else(|| match hit.site {
            StopSite::Probe(
                ProbeEvent::After { addr, kind, .. }
                | ProbeEvent::AfterWithStatus { addr, kind, .. },
            ) => Some(crate::MasterActivity {
                access: Some(crate::IssuedAccess {
                    address: addr,
                    kind,
                    pending: false,
                }),
                ..Default::default()
            }),
            StopSite::Probe(ProbeEvent::Accept {
                kind: top_bus::InputKind::Interrupt,
                ..
            }) => Some(crate::MasterActivity {
                interrupt_accepted: true,
                ..Default::default()
            }),
            _ => None,
        })
    });
    let order = |stop: &crate::StopRequest<R>| {
        let rank = match stop.source {
            SourceId::Master(id) => (0, u16::from(crate::application_rank(id, reverse))),
            SourceId::Device(id) => (1, id),
            SourceId::Stage(id) => (2, id),
            SourceId::Host => (3, 0),
        };
        (
            rank,
            stop.at.edge,
            site_order(stop.site),
            stop.occurrence,
            stop.rule_id,
        )
    };
    stops.sort_by_key(order);
    let mut group = None;
    let mut seen = Vec::new();
    stops.retain(|stop| {
        // Equal sort keys are adjacent. Different sites can share one key,
        // so compare identities within the entire group.
        let key = order(stop);
        if group.replace(key) != Some(key) {
            seen.clear();
        }
        let identity = (stop.source, stop.at, stop.site);
        if seen.contains(&identity) {
            return false;
        }
        seen.push(identity);
        true
    });
    stops
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use top_bus::{Apply, Event};

    const SUB: u8 = 7;
    const SH: u8 = 3;

    #[derive(Default)]
    struct ProbeLog {
        probes: Vec<ProbeEvent>,
        resumed: Vec<ProbeEvent>,
        rules: Vec<(u64, ProbeEvent)>,
        step: Option<u8>,
    }

    impl Observer for ProbeLog {
        const ENABLED: bool = true;
        type Reason = Matches<ProbeEvent>;

        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}
        fn probe(&mut self, probe: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
            self.probes.push(*probe);
            if resumed {
                self.resumed.push(*probe);
                return Flow::Continue;
            }
            let mut matching: Matches<_> = self
                .rules
                .iter()
                .filter(|(_, rule)| match (*rule, *probe) {
                    (
                        ProbeEvent::Insn {
                            master: a, pc: p, ..
                        },
                        ProbeEvent::Insn {
                            master: b, pc: q, ..
                        },
                    ) => a == b && p == q,
                    _ => *rule == *probe,
                })
                .map(|&(rule_id, _)| RuleMatch {
                    rule_id,
                    reason: *probe,
                })
                .collect();
            if let ProbeEvent::InsnEnd { master, .. } = *probe
                && self.step == Some(master)
            {
                matching.push(RuleMatch {
                    rule_id: 50,
                    reason: *probe,
                });
            }
            if matching.is_empty() {
                Flow::Continue
            } else {
                Flow::Stop(matching)
            }
        }
    }

    impl Rewind for ProbeLog {
        type Mark = (usize, usize);
        fn mark(&mut self) -> Self::Mark {
            (self.probes.len(), self.resumed.len())
        }
        fn rewind(&mut self, &(probes, resumed): &Self::Mark) {
            self.probes.truncate(probes);
            self.resumed.truncate(resumed);
        }
    }

    fn cd(edge: u64) -> Time {
        Time {
            domain: DomainId::Cd,
            edge,
        }
    }

    fn power(reverse: bool, phase: u64) -> System<S32xCd> {
        let mut p = super::super::tests::pending_links_power();
        p.board.reverse_priority = reverse;
        let mut bios = p.firmware.cd.bytes().to_vec();
        let mut code = bios[0x400..0x410].to_vec(); // Release both SHs.
        code.extend([0x13, 0xfc, 0, 2, 0, 0xa1, 0x20, 1]); // Request the Sub bus.
        for (addr, data) in [
            (0x20000_u32, 0x0007_fff0_u32),
            (0x20004, 8),
            (0x20008, 0xc0c0_60fc), // MULU D0,D0; BRA.S back
            (0x2000c, 0x4e71_4e71),
        ] {
            code.extend([0x23, 0xfc]);
            code.extend(data.to_be_bytes());
            code.extend(addr.to_be_bytes());
        }
        code.extend([0x13, 0xfc, 0, 1, 0, 0xa1, 0x20, 1, 0x60, 0xfe]);
        bios[0x400..0x400 + code.len()].copy_from_slice(&code);
        p.firmware.cd = crate::CdBios::new(
            bios.into(),
            crate::CdRegion::Usa,
            crate::CdModel::Model1,
            crate::CdBiosStatus::Candidate,
        )
        .unwrap();
        // Keep both SHs issuing real instructions from their boot ROMs.
        for boot in [
            &mut p.firmware.adapter.master[..],
            &mut p.firmware.adapter.slave[..],
        ] {
            for instruction in boot[16..80].chunks_exact_mut(2) {
                instruction.copy_from_slice(&[0x00, 0x09]); // NOP
            }
            boot[80..84].copy_from_slice(&[0xaf, 0xde, 0x00, 0x09]); // BRA to 16, NOP
        }
        System::power_on_32xcd_with_phases(p, core::num::NonZeroU64::MIN, phase, 0).unwrap()
    }

    fn trace(system: &mut System<S32xCd>, target: Time) -> Vec<ProbeEvent> {
        let mut exec = Inspect::trace(ProbeLog::default(), crate::TableKind::Exact);
        assert_eq!(
            system.run_until(&mut exec, target, &mut system.slot()),
            RunOutcome::Reached(target)
        );
        exec.obs.probes
    }

    fn armed(rules: Vec<(u64, ProbeEvent)>) -> Inspect<ProbeLog> {
        let mut exec = Inspect::trace(
            ProbeLog {
                rules,
                ..ProbeLog::default()
            },
            crate::TableKind::Exact,
        );
        exec.stopping = true;
        exec
    }

    fn run(
        system: &mut System<S32xCd>,
        exec: &mut Inspect<ProbeLog>,
        target: Time,
    ) -> (Time, Vec<crate::StopRequest<ProbeEvent>>) {
        let mut recovery = system.slot();
        let mut equality = system.slot();
        match system.run_stoppable(exec, target, &mut recovery, &mut equality, &mut (), &mut ()) {
            RunOutcome::Stopped { cut, stops } => (cut, stops),
            other => panic!("expected a stop, got {other:?}"),
        }
    }

    const fn pc(master: u8, pc: u32, at: u64) -> ProbeEvent {
        ProbeEvent::Insn { master, pc, at }
    }

    #[test]
    fn fractional_break_uses_exclusive_cd_cut_and_ignores_later_md_window() {
        let (phase, expected, ceiling) = (528, cd(3156), Time::md(10171));
        let probe = pc(SUB, 0xa, expected.edge);
        let sh = pc(SH, 58, ceiling.edge);
        let mut system = power(false, phase);
        let t = system.machine.sys.config.cd.timebase();
        assert!(t.cmp(expected, ceiling).is_lt());
        assert_eq!(t.align_up(&crate::mcd::MD, expected), ceiling.edge);
        let before = cd(expected.edge - 1);
        trace(&mut system, before);
        let mut exec = armed(vec![(1, probe), (2, sh)]);
        let (cut, stops) = run(&mut system, &mut exec, ceiling);
        assert_eq!(cut, expected);
        assert_eq!(system.cut(), cut);
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].at, expected);
        assert!(stops[0].pending);
        assert_eq!(stops[0].reason, probe);
        assert!(!exec.obs.probes.contains(&probe));
        let mut reference = power(false, phase);
        trace(&mut reference, before);
        trace(&mut reference, cut);
        let mut tools = system.hash_tools();
        assert_eq!(
            system.state_hash(&mut tools.0, &mut tools.1).unwrap(),
            reference.state_hash(&mut tools.0, &mut tools.1).unwrap()
        );
    }

    #[test]
    fn tied_sub_and_sh_order_and_resume_with_a_new_rule() {
        for reverse in [false, true] {
            let (at, md) = (cd(3732), Time::md(12026));
            let sub = pc(SUB, 0xa, at.edge);
            let sh = pc(SH, 32, md.edge);
            let mut system = power(reverse, 532);
            let t = system.machine.sys.config.cd.timebase();
            assert!(t.cmp(at, md).is_eq());
            let horizon = Time::md(md.edge + 1000);
            // Stop the command exactly at the common edge. None of the
            // reported instruction starts may escape the equality pass.
            let before = cd(at.edge - 1);
            trace(&mut system, before);
            let mut exec = armed(vec![(1, sub), (2, sh)]);
            let (cut, stops) = run(&mut system, &mut exec, at);
            assert_eq!(cut, at);
            let ids: Vec<_> = stops.iter().map(|stop| stop.source).collect();
            let ordered = if reverse { [SUB, SH] } else { [SH, SUB] };
            assert_eq!(ids, ordered.map(SourceId::Master));
            assert!(stops.iter().all(|stop| stop.pending));
            assert!(!exec.obs.probes.contains(&sub) && !exec.obs.probes.contains(&sh));
            system.replace_debug_resume(&mut exec.resume, &stops);
            exec.obs.rules.push((3, sub));
            let (cut, stops) = run(&mut system, &mut exec, horizon);
            assert_eq!(cut, at);
            assert_eq!(stops.iter().map(|s| s.rule_id).collect::<Vec<_>>(), [3]);
            system.replace_debug_resume(&mut exec.resume, &stops);
            let (later, stops) = run(&mut system, &mut exec, horizon);
            assert!(t.cmp(later, cut).is_gt());
            assert!(stops.iter().all(|stop| stop.at != at));
            assert!(exec.obs.resumed.contains(&sub) && exec.obs.resumed.contains(&sh));
        }
    }

    #[test]
    fn post_probe_survives_a_fractional_horizon_before_its_md_cut() {
        let mut reference = power(false, 0);
        let t = reference.machine.sys.config.cd.timebase();
        let native_cd = top_time::ClockDef {
            domain: DomainId::Cd,
            ..crate::mcd::MD
        };
        let (probe, mid, stop) = trace(&mut reference, Time::md(7000))
            .into_iter()
            .find_map(|probe| {
                let ProbeEvent::After { master: 0, at, .. } = probe else {
                    return None;
                };
                let mid = cd(t.align_after(&native_cd, Time::md(at)));
                let stop = Time::md(at + 1);
                t.cmp(mid, stop).is_lt().then_some((probe, mid, stop))
            })
            .unwrap();
        let mut system = power(false, 0);
        let mut exec = armed(vec![(1, probe)]);
        let mut recovery = system.slot();
        let mut equality = system.slot();
        assert_eq!(
            system.run_stoppable(
                &mut exec,
                mid,
                &mut recovery,
                &mut equality,
                &mut (),
                &mut ()
            ),
            RunOutcome::Reached(mid)
        );
        let (cut, stops) = run(&mut system, &mut exec, stop);
        assert_eq!(cut, stop);
        assert_eq!(stops[0].reason, probe);
        assert!(!stops[0].pending);
        assert_eq!(exec.obs.probes.iter().filter(|p| **p == probe).count(), 1);
        assert_eq!(S32xCd::debugger_source(2), Some(5));
    }

    #[test]
    fn sub_step_can_match_a_boundary_announced_before_attachment() {
        let mut system = power(false, 0);
        let mut plain = Inspect::trace(crate::Silent, crate::TableKind::Exact);
        let mut recovery = system.slot();
        let from = (0..6000)
            .step_by(4)
            .map(|edge| cd(edge + 1))
            .find(|&at| {
                assert_eq!(
                    system.run_until(&mut plain, at, &mut recovery),
                    RunOutcome::Reached(at)
                );
                system.receipts.cd.boundaries[0][0].is_some()
            })
            .expect("Sub announced a future retirement");
        let receipt = system.receipts.cd.boundaries[0][0].unwrap();
        assert!(receipt.at.edge > from.edge);
        let mut exec = armed(Vec::new());
        exec.obs.step = Some(SUB);
        let (cut, stops) = run(&mut system, &mut exec, receipt.at);
        assert_eq!(cut, receipt.at);
        assert_eq!(stops[0].reason, receipt.event());
        assert!(!stops[0].pending);
        assert!(!exec.obs.probes.contains(&receipt.event()));
        exec.obs.step = Some(SH);
        let (_, stops) = run(&mut system, &mut exec, Time::md(15_000));
        assert_eq!(stops[0].source, SourceId::Master(SH));
    }
    #[test]
    fn sh_step_matches_a_receipt_recorded_before_attachment() {
        let mut system = power(false, 0);
        let mut plain = Inspect::trace(crate::Silent, crate::TableKind::Exact);
        let mut recovery = system.slot();
        let receipt = (700..12000)
            .find_map(|edge| {
                let at = Time::md(edge);
                assert_eq!(
                    system.run_until(&mut plain, at, &mut recovery),
                    RunOutcome::Reached(at)
                );
                system.receipts.boundaries[usize::from(SH) * 2]
            })
            .expect("SH announced a retirement beyond the current cut");
        assert!(receipt.at.edge > system.cut().edge);
        let mut exec = armed(Vec::new());
        exec.obs.step = Some(SH);
        let (cut, stops) = run(&mut system, &mut exec, receipt.at);
        assert_eq!(cut, receipt.at);
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].reason, receipt.event());
        assert!(!exec.obs.probes.contains(&receipt.event()));
    }

    #[test]
    fn two_cd_hits_inside_one_md_horizon_stop_in_order() {
        let mut system = power(false, 528);
        let mut reference = power(false, 528);
        let horizon = Time::md(11_000);
        let before = cd(3155);
        trace(&mut reference, before);
        let probes = trace(&mut reference, horizon);
        let mut starts = probes
            .into_iter()
            .filter(|probe| matches!(probe, ProbeEvent::Insn { master: SUB, .. }));
        let first = starts.next().unwrap();
        let second = starts.next().unwrap();
        assert_ne!(first, second);

        trace(&mut system, before);
        let mut exec = armed(vec![(1, first), (2, second)]);
        let (first_cut, stops) = run(&mut system, &mut exec, horizon);
        assert_eq!(stops.iter().map(|s| s.reason).collect::<Vec<_>>(), [first]);
        system.replace_debug_resume(&mut exec.resume, &stops);
        let (second_cut, stops) = run(&mut system, &mut exec, horizon);
        assert_eq!(stops.iter().map(|s| s.reason).collect::<Vec<_>>(), [second]);
        assert!(
            system
                .machine
                .sys
                .config
                .cd
                .timebase()
                .cmp(first_cut, second_cut)
                .is_lt()
        );
    }

    #[test]
    fn stop_dedup_checks_all_identities_in_an_equal_order_group() {
        let at = cd(20);
        let hit = |addr| Hit {
            site: StopSite::Probe(ProbeEvent::Before {
                master: SUB,
                addr,
                kind: top_bus::CycleKind::Read,
                at: at.edge,
            }),
            source: SourceId::Master(SUB),
            at,
            cut: at,
            occurrence: 0,
            reason: vec![RuleMatch {
                rule_id: 1,
                reason: addr,
            }],
            pending: true,
        };
        let stops = ordered_stops(vec![hit(4), hit(8), hit(4)], false, |_| None);
        assert_eq!(stops.iter().map(|s| s.reason).collect::<Vec<_>>(), [4, 8]);
    }

    /// The same shape as the Mega CD test
    /// `a_play_run_consumes_the_sub_boundary_a_stoppable_run_left`. A machine
    /// that can stop has the Exact profile, which refuses the Play policy, so
    /// each of its plain runs carries the observation bank.
    #[test]
    fn a_plain_run_consumes_the_sub_boundary_a_stoppable_run_left() {
        let mut system = power(false, 0);
        let mut edge = 0;
        let owed = loop {
            edge += 4;
            assert!(edge < 6_000, "no announcement found");
            let (mut recovery, mut equality) = (system.slot(), system.slot());
            let outcome = system.run_stoppable(
                &mut armed(Vec::new()),
                cd(edge + 1),
                &mut recovery,
                &mut equality,
                &mut (),
                &mut (),
            );
            assert_eq!(outcome, RunOutcome::Reached(cd(edge + 1)));
            if let Some(boundary) = system.receipts.cd.boundaries[0][0] {
                break boundary.at;
            }
        };
        let mut recovery = system.slot();
        let from = system.cut();
        assert_eq!(
            system.run_until(&mut crate::Play, owed, &mut recovery),
            RunOutcome::InvalidPolicy
        );
        assert_eq!(system.cut(), from);

        let mut plain = power(false, 0);
        trace(&mut plain, from);
        for at in (from.edge + 1..from.edge + 200).map(cd) {
            for system in [&mut system, &mut plain] {
                let mut exec = Inspect::trace(crate::Silent, crate::TableKind::Exact);
                let mut recovery = system.slot();
                assert_eq!(
                    system.run_until(&mut exec, at, &mut recovery),
                    RunOutcome::Reached(at)
                );
            }
            let kept = system.receipts.cd.boundaries[0][0].map(|b| b.at);
            assert_eq!(kept == Some(owed), at.edge < owed.edge, "{at:?}");
            assert_eq!(system.debug_68k(true).1, plain.debug_68k(true).1, "{at:?}");
        }
    }
}
