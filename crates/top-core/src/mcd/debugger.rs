// SPDX-License-Identifier: MPL-2.0
//! Inspection, exact stops and debugger writes for the Mega CD.
//!
//! A stoppable run uses the joint MD, CD and drive timeline, so a stop at a
//! Sub CPU instruction may fall between two MD ticks. Observers get the source
//! IDs of the combined machine: 0 main 68000, 1 Z80, 7 sub 68000. Word RAM
//! changes arrive as byte applications in physical RAM order.
//!
//! The stop logic reaches the machine through one driver entry, named in
//! [`CdMachine::advance_debugger`], so it does not depend on how the console
//! and the Mega CD are joined. That entry compiles the Mega CD board only: a
//! Sega PAC machine is refused. The timeline helpers are those of the 32X CD.
//!
//! Observers get probes, bus applications and register samples. MD rule facts
//! (`md_finish`, `md_announced_handler`) are not collected here.

use alloc::{collections::BTreeSet, vec::Vec};
use top_bus::av;
use top_state::{MemId, Slot, StateError, Stateful, Synced};
use top_time::{DomainTimebase, Time, Timebase};

use super::{CdBoard, CdMachine, MdCd, MegaCdUnit};
use crate::exec::{DebugHistory, Hit, JointReceipts, Pass, RunMark, take_ties_by};
use crate::md::{MdPass, OWNER_KEY};
use crate::md::{Shape, SlotSide, Tower, TowerOf};
use crate::x32::decode::MdSelect;
use crate::x32cd::debugger::{after_instant, earlier, matching_receipts, ordered_stops};
use crate::{
    Composition, DebugWriteMemoryError, Execution, Inspect, MasterSlot, Observer, Rewind,
    RuleMatch, RunFault, RunOutcome, System,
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

/// The sub 68000 in the debugger's source namespace.
const SUB: u8 = super::sub::SUB_ACTIVITY;

/// One backing byte of a RAM block.
type RamByte = (MemId, usize);
type CpuView<S, T> = fn(&System<TowerOf<S, MegaCdUnit>>, u8, u32) -> Option<T>;

impl CdMachine {
    /// The driver entry of every debugger pass. Naming the board here keeps the
    /// scheduler at one observed copy.
    fn advance_debugger<O: Observer>(
        &mut self,
        exec: &mut Execution<'_, Inspect<O>>,
        md_at: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        debug_assert_eq!(self.config.board, CdBoard::MegaCd);
        self.expansion.island.frame_cache = None;
        self.with_cd_bank(exec, self.md.reverse_rank(), |machine, exec| {
            machine.advance_board::<false, _>(exec, md_at, target)
        })
    }
}

impl super::CdIsland {
    pub(crate) fn debug_symbol_byte(
        &self,
        config: &super::CdConfig,
        sub: bool,
        address: u32,
    ) -> Option<top_bus::observe::MdCartByte> {
        use super::gate::Port;
        use top_bus::observe::{MdCartByte as Byte, mcd};
        let island = &self.c;
        let (mode, port, addr) = if sub {
            if address > 0xff_ffff {
                return None;
            }
            let addr = super::sub_address::<false>(address);
            match addr {
                0..=0x7_ffff => return Some(Byte::Storage(mcd::PRG, addr)),
                0x8_0000..=0xd_ffff => (island.sub_word_view(), Port::Sub, addr),
                _ => return None,
            }
        } else if config.boot.word_ram(address) {
            (island.gate.word, Port::Main, address)
        } else if config.boot.is_bios_aperture(address) {
            // The low half of the horizontal vector comes from the gate.
            return (address & 0x3_fffe != 0x72)
                .then_some(Byte::Storage(mcd::BIOS, address & 0x1_ffff));
        } else {
            let (_, offset) = island.debug_main_ram(config, address)?;
            return Some(Byte::Storage(mcd::PRG, u32::try_from(offset).ok()?));
        };
        let req = top_bus::CycleReq {
            addr,
            size: top_bus::Size::Byte,
            kind: top_bus::CycleKind::Read,
            ..Default::default()
        };
        let (_, lanes) = mode.observed(port, &req, 0);
        Some(Byte::Storage(mcd::WORD, lanes[0]?.offset))
    }
}

/// Physical Word RAM byte behind a CPU address in a view software can
/// select. `bank` is the 1M bank of that CPU, `None` the 2M view. The live
/// view takes no part.
#[must_use]
pub fn word_view_byte(sub: bool, bank: Option<bool>, address: u32) -> Option<u32> {
    use super::gate::Port;
    let port = if sub { Port::Sub } else { Port::Main };
    let offset = top_mcd::word::Mode::selectable(port, bank, address)?;
    u32::try_from(offset).ok()
}

impl System<MdCd> {
    /// Physical lane selected by the live gate and cartridge.
    #[must_use]
    pub fn debug_symbol_byte(
        &self,
        master: u8,
        address: u32,
    ) -> Option<top_bus::observe::MdCartByte> {
        let m = self.machine();
        let cd = &m.expansion.island;
        if master == SUB {
            return cd.debug_symbol_byte(&m.config, true, address);
        }
        m.md.debug_symbol_byte(
            master,
            address,
            Some(m.config.boot),
            None,
            |select, at| match select {
                MdSelect::CdBios | MdSelect::CdPort => cd.debug_symbol_byte(&m.config, false, at),
                _ => None,
            },
        )
    }

    /// Registers, instruction address and raw program counter of either 68000
    /// at the current cut.
    #[must_use]
    pub fn debug_68k(&self, sub: bool) -> (crate::M68kRegisters, Option<u32>, u32) {
        let m = self.machine();
        let receipts = self.joint_receipts();
        if sub {
            let owed = receipts.second_instruction_end_announced(0);
            (
                m.expansion.island.c.cpu.registers(),
                m.expansion
                    .island
                    .c
                    .cpu
                    .debug_location(owed)
                    .map(|pc| pc & 0xff_ffff),
                m.expansion.island.c.cpu.debug_pc() & 0xff_ffff,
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

    /// Physical stores for a stopped debugger image, independent of CPU windows.
    #[must_use]
    pub fn debug_cd_bios(&self) -> &[u8] {
        self.machine().config.debug_bios()
    }

    #[must_use]
    pub fn debug_pcm_ram(&self) -> &[u8] {
        self.machine().expansion.island.debug_pcm_ram()
    }

    #[must_use]
    pub fn debug_cart_rom(&self) -> Option<&[u8]> {
        self.machine()
            .md
            .debug_cart_rom()
            .filter(|bytes| !bytes.is_empty())
    }

    #[must_use]
    pub fn debug_cart_sram(&self) -> Option<&[u8]> {
        self.machine().md.debug_cart_sram()
    }

    /// Application order for combined CPU master IDs at a common instant.
    #[must_use]
    pub fn debug_md_rank(&self, master: u8) -> u8 {
        MdCd::master_rank(self.machine(), master)
    }

    /// Z80 registers and instruction address at the current cut.
    #[must_use]
    pub fn debug_z80(&self) -> (crate::Z80Registers, Option<u32>) {
        let md = &self.machine().md;
        let owed = self.receipts().instruction_end_announced(1);
        (md.sound_registers(), md.debug_md_pc(MasterSlot::Z80, owed))
    }

    /// Read mapped storage without asserting any device strobes. `master` is
    /// 0 for the main 68000, 1 for the Z80 and 7 for the sub 68000.
    #[must_use]
    pub fn debug_cpu_byte(&self, master: u8, address: u32) -> Option<u8> {
        let m = self.machine();
        if master == SUB {
            return m.expansion.island.c.debug_sub_byte(address);
        }
        m.md.debug_expansion_byte(
            md_slot(master)?,
            address,
            self.next_md_tick(),
            m.config.boot,
            None,
            |select, address, _| match select {
                MdSelect::CdBios | MdSelect::CdPort => {
                    m.expansion.island.c.debug_main_byte(&m.config, address)
                }
                _ => None,
            },
        )
    }

    /// Physical Word RAM in 2M order, independent of the current bank and owner.
    #[must_use]
    pub fn debug_word_ram(&self) -> &[u8] {
        self.machine().expansion.island.debug_word_ram()
    }

    #[must_use]
    pub fn debug_word_byte(&self, offset: usize) -> Option<u8> {
        self.debug_word_ram().get(offset).copied()
    }

    /// First MD tick at or after an instant of any CPU.
    #[must_use]
    pub fn debug_md_time(&self, at: Time) -> Time {
        Time::md(self.machine().config.timebase().align_up(&super::MD, at))
    }

    /// The RAM byte a CPU address selects now, if it selects RAM.
    pub(super) fn debug_ram_byte(&self, master: u8, address: u32) -> Option<RamByte> {
        let m = self.machine();
        if master == SUB {
            return m.expansion.island.c.debug_sub_ram(address);
        }
        m.md.debug_expansion_ram(
            md_slot(master)?,
            address,
            m.config.boot,
            None,
            |select, address| {
                (select == MdSelect::CdPort)
                    .then(|| m.expansion.island.c.debug_main_ram(&m.config, address))
                    .flatten()
            },
        )
    }

    /// Store bytes in RAM at the current cut, as a host edit outside the
    /// machine's time. `master` selects a CPU's address space as in
    /// [`Self::debug_cpu_byte`]. `None` selects physical Word RAM.
    ///
    /// The whole range is validated first. Only RAM that the CPU can reach now
    /// is admitted: work RAM, sound RAM, PRG RAM and Word RAM. The packed-pixel
    /// Word RAM view, backup RAM, ROM and device ports are refused. The PRG RAM
    /// write protection does not apply. Returns whether a byte changed.
    ///
    /// Between instructions the 68000 gets the edited prefetch window. At a
    /// shared-edge stop the first fetch may already be in flight. A compatible
    /// staged opcode can reuse it (debug-mutation §4.1.2). An incompatible
    /// instruction edit refuses the entire write across all three CPUs.
    ///
    /// # Errors
    /// Returns the refusal; nothing is applied on error.
    ///
    /// # Panics
    /// Panics only if a validated range disagrees with its own storage.
    pub fn debug_write_ram(
        &mut self,
        master: Option<u8>,
        address: u32,
        bytes: &[u8],
    ) -> Result<bool, DebugWriteMemoryError> {
        if self.state().canonical().is_err() {
            return Err(DebugWriteMemoryError::Provisional);
        }
        let mut writes: Vec<(RamByte, u8)> = Vec::with_capacity(bytes.len());
        let mut seen = BTreeSet::new();
        for (i, &value) in bytes.iter().enumerate() {
            let at = u32::try_from(i)
                .ok()
                .and_then(|i| address.checked_add(i))
                .ok_or(DebugWriteMemoryError::InvalidTarget)?;
            let target = match master {
                None => {
                    let word = &self.machine().expansion.island.c.word;
                    if at as usize >= word.bytes().len() {
                        return Err(DebugWriteMemoryError::InvalidTarget);
                    }
                    (word.id(), at as usize)
                }
                Some(master) => {
                    let limit = if master == MasterSlot::Z80 as u8 {
                        0xffff
                    } else {
                        0xff_ffff
                    };
                    if at > limit {
                        return Err(DebugWriteMemoryError::InvalidTarget);
                    }
                    self.debug_ram_byte(master, at)
                        .ok_or(DebugWriteMemoryError::Refused)?
                }
            };
            // Two mirrors of one byte in one range have no defined order.
            if !seen.insert((target.0.path, target.0.key, target.1)) {
                return Err(DebugWriteMemoryError::InvalidTarget);
            }
            writes.push((target, value));
        }

        apply_ram(self, &writes, Self::debug_ram_byte, Self::debug_cpu_byte)
    }

    /// Run an armed debugger command up to an exclusive target. Both slots must
    /// belong to this machine. The sinks receive only the retained interval,
    /// and `output` keeps its staging allocation between runs.
    ///
    /// Returns `InvalidPolicy` for a Sega PAC machine: only the Mega CD board
    /// has a stoppable run.
    #[allow(clippy::too_many_arguments)] // Two workspaces, one staging buffer and two sinks.
    pub fn run_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<CdMachine>,
        equality: &mut Slot<CdMachine>,
        output: &mut crate::MdOutput,
        video: &mut impl av::FrameSink,
        audio: &mut impl av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut();
        let t = self.machine.sys.config.timebase();
        if MdCd::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping || self.machine.sys.config.board != CdBoard::MegaCd {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
            .and_then(|()| equality.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if t.cmp(from, target).is_eq() {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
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
        output.ld = None;
        self.machine
            .sys
            .md
            .begin_output(core::mem::take(output), video.wants_palette());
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
        if let Some(mut staging) = self.machine.sys.md.publish_output(&outcome, video, audio) {
            staging.clear_staging();
            *output = staging;
        }
        outcome
    }

    /// Preserve one-use waivers across a new stop at the same physical instant.
    pub fn replace_debug_resume<R>(
        &self,
        resume: &mut crate::ResumeSet,
        stops: &[crate::StopRequest<R>],
    ) {
        resume.replace_in(stops, Some(self.machine.sys.config.timebase()));
    }

    fn run_armed<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<CdMachine>,
        equality: &mut Slot<CdMachine>,
        entry: &RunMark<O::Mark>,
    ) -> Result<RunOutcome<R>, StateError>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let from = self.cut();
        let t = self.machine.sys.config.timebase();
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
            t,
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
                t,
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
        // Bus and register activity at the stop edge needs a one-edge replay,
        // which only the 32X CD driver has. Access stops name their own cycle.
        let stops = ordered_stops(ties, self.machine.sys.md.reverse_rank(), |_| None);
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
        equality: &mut Slot<CdMachine>,
        receipts: &JointReceipts,
    ) -> Result<Option<Scan<R>>, StateError>
    where
        O: Observer<Reason = Matches<R>> + Rewind,
    {
        let cut = self.cut();
        let t = self.machine.sys.config.timebase();
        let Some(next) = after_instant(t, cut) else {
            return Ok(None);
        };
        self.save(equality)?;
        let mark = RunMark::take(exec);
        let output = self.machine.sys.md.replace_output(None);
        let instant = scan(&mut self.machine, t, exec, cut, next, Pass::Ties, receipts);
        mark.restore(exec);
        top_state::load(&mut self.machine, equality)?;
        self.machine.sys.md.replace_output(output);
        Ok(Some(instant))
    }
}

// A physical edit bypasses bus grants and gate-array write protection. Resolve
// CPU aliases only for prefetch safety, never to select the destination.
pub(crate) fn write_prg<S: SlotSide, C>(
    system: &mut System<TowerOf<S, MegaCdUnit>>,
    address: usize,
    bytes: &[u8],
    resolve: CpuView<S, RamByte>,
    peek: CpuView<S, u8>,
) -> Result<bool, DebugWriteMemoryError>
where
    (S, MegaCdUnit): Shape<Machine = Tower<S, MegaCdUnit, C>>,
    Tower<S, MegaCdUnit, C>: Stateful,
{
    if system.state().canonical().is_err() {
        return Err(DebugWriteMemoryError::Provisional);
    }
    let ram = &system.machine().expansion.island.c.ram;
    let range = ram
        .bytes()
        .get(address..)
        .and_then(|tail| tail.get(..bytes.len()))
        .ok_or(DebugWriteMemoryError::InvalidTarget)?;
    if range == bytes {
        return Ok(false);
    }
    let writes: Vec<_> = bytes
        .iter()
        .enumerate()
        .map(|(i, &byte)| ((ram.id(), address + i), byte))
        .collect();
    apply_ram(system, &writes, resolve, peek)
}

fn apply_ram<S: SlotSide, C>(
    system: &mut System<TowerOf<S, MegaCdUnit>>,
    writes: &[(RamByte, u8)],
    resolve: CpuView<S, RamByte>,
    peek: CpuView<S, u8>,
) -> Result<bool, DebugWriteMemoryError>
where
    (S, MegaCdUnit): Shape<Machine = Tower<S, MegaCdUnit, C>>,
    Tower<S, MegaCdUnit, C>: Stateful,
{
    // Resolve all three CPUs' aliases before any CPU or page changes.
    let changed_byte = |master, at| {
        let target = resolve(system, master, at)?;
        let &(_, value) = writes.iter().find(|(byte, _)| *byte == target)?;
        (peek(system, master, at) != Some(value)).then_some(value)
    };
    if system
        .machine()
        .md
        .debug_consumed_z80_bytes()
        .any(|at| changed_byte(MasterSlot::Z80 as u8, at).is_some())
    {
        return Err(DebugWriteMemoryError::Unavailable);
    }
    let main = system
        .machine()
        .md
        .debug_main_prefetch_edit(|at| changed_byte(0, at), |at| peek(system, 0, at))
        .map_err(|_| DebugWriteMemoryError::Unavailable)?;
    let sub = system
        .machine()
        .expansion
        .island
        .c
        .cpu
        .debug_prefetch_edit(|at| changed_byte(SUB, at), |at| peek(system, SUB, at))
        .map_err(|_| DebugWriteMemoryError::Unavailable)?;

    // The write barrier takes whole pages, so merge each page once.
    let mut pages: Vec<(MemId, usize)> = Vec::new();
    for &((id, offset), _) in writes {
        let page = (id, offset / top_state::PAGE);
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    let mut changed = false;
    for (id, page) in pages {
        let start = page * top_state::PAGE;
        let mut image = Vec::new();
        system.machine().blocks(|block| {
            if block.id() == id {
                let end = (start + top_state::PAGE).min(block.bytes().len());
                image = block.bytes()[start..end].to_vec();
            }
        });
        for &((at, offset), value) in writes {
            if at == id && offset / top_state::PAGE == page {
                image[offset - start] = value;
            }
        }
        changed |= system
            .access(&crate::md::OWNER_KEY)
            .patch_page(id, page, &image)
            .expect("validated RAM page");
    }
    if !changed {
        return Ok(false);
    }
    system.access(&crate::md::OWNER_KEY).edit_with(
        |_| DebugWriteMemoryError::Provisional,
        |m| {
            if let Some(edit) = &main {
                m.md.debug_refill_main(edit);
            }
            if let Some(edit) = &sub {
                m.expansion.island.c.cpu.debug_apply_prefetch_edit(edit);
            }
            Ok((true, true))
        },
    )
}

const fn md_slot(master: u8) -> Option<MasterSlot> {
    match master {
        0 => Some(MasterSlot::M68000),
        1 => Some(MasterSlot::Z80),
        _ => None,
    }
}

/// Run one provisional pass on the joint MD, CD and drive timeline.
fn scan<O, R>(
    machine: &mut Synced<CdMachine>,
    t: DomainTimebase,
    exec: &mut Inspect<O>,
    from: Time,
    target: Time,
    pass: Pass,
    receipts: &JointReceipts,
) -> Scan<R>
where
    O: Observer<Reason = Matches<R>> + Rewind,
{
    let md_from = t.align_up(&super::MD, from);
    let md_target = t.align_up(&super::MD, target);
    let table = MdCd::table(exec.table);
    let run = Execution::new(exec, md_target, table);
    let mut run = run.with_joint_matches::<MdCd, _>(md_from, pass, receipts);
    machine.begin_provisional();
    let advanced = t.cmp(from, target).is_lt();
    let cd_fault = advanced
        .then(|| machine.sys.advance_debugger(&mut run, md_from, target))
        .and_then(Result::err)
        .map(|(at, fault)| (at, Fault::Cd(fault)));
    let fault = run
        .device_stop
        .map(|stop| (stop.at, Fault::Device(stop)))
        .or(cd_fault);
    let ceiling = fault
        .as_ref()
        .map_or(target, |(at, _)| earlier(t, target, *at));
    let mut report = run.finish_joint::<MdCd>(&machine.sys);
    let mut receipts = receipts.clone();
    if advanced {
        let accepted =
            receipts.accept::<MdCd>(&machine.sys, &report.pass.receipts, &report.second, target);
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

#[cfg(test)]
mod tests {
    use super::super::bram_tests::build;
    use super::*;
    use crate::{Flow, MdOutput, Play, ProbeEvent, Silent, StopRequest, TableKind};
    use alloc::vec;

    const MAIN: u8 = 0;
    const LOOP: u32 = 0x100;

    /// Stops at one instruction address, or after one instruction.
    #[derive(Default)]
    struct Stops {
        at: Option<(u8, u32)>,
        step: Option<u8>,
    }

    impl Observer for Stops {
        const ENABLED: bool = true;
        type Reason = Matches<u32>;
        fn event(&mut self, _: u8, _: &top_bus::Event) {}
        fn apply(&mut self, _: u16, _: &top_bus::Apply) {}
        fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
            let hit = match *event {
                ProbeEvent::Insn { master, pc, .. } if self.at == Some((master, pc)) => pc,
                ProbeEvent::InsnEnd { master, .. } if self.step == Some(master) => 0,
                _ => return Flow::Continue,
            };
            if resumed {
                return Flow::Continue;
            }
            Flow::Stop(vec![RuleMatch {
                rule_id: 1,
                reason: hit,
            }])
        }
    }

    impl Rewind for Stops {
        type Mark = ();
        fn mark(&mut self) {}
        fn rewind(&mut self, (): &()) {}
    }

    /// Sub program: MULU D0,D0, a NOP and a branch back.
    ///
    /// MULU ends on internal clocks, so a stop at the NOP falls before it and
    /// is pending. The branch ends on its last fetch, on the edge where MULU
    /// starts, so a stop there falls just after the start.
    fn machine(id: u64) -> System<MdCd> {
        let mut system = build(&[0xc0, 0xc0, 0x4e, 0x71, 0x60, 0xfa], true, false, id);
        let target = Time::md(400_000);
        assert_eq!(
            system.run_until(&mut Play, target, &mut system.slot()),
            RunOutcome::Reached(target)
        );
        system
    }

    fn run(
        system: &mut System<MdCd>,
        exec: &mut Inspect<Stops>,
        target: Time,
    ) -> (Time, Vec<StopRequest<u32>>) {
        let mut recovery = system.slot();
        let mut equality = system.slot();
        match system.run_stoppable(
            exec,
            target,
            &mut recovery,
            &mut equality,
            &mut MdOutput::default(),
            &mut (),
            &mut (),
        ) {
            RunOutcome::Stopped { cut, stops } => (cut, stops),
            other => panic!("expected a stop, got {other:?}"),
        }
    }

    fn armed(obs: Stops) -> Inspect<Stops> {
        let mut exec = Inspect::trace(obs, TableKind::Fast);
        exec.stopping = true;
        exec
    }

    #[test]
    fn sub_breakpoint_stops_at_its_instruction_and_resumes_past_it() {
        let mut system = machine(1);
        let mut exec = armed(Stops {
            at: Some((SUB, LOOP + 2)),
            step: None,
        });
        let horizon = Time::md(system.cut().edge + 100_000);
        let (first, stops) = run(&mut system, &mut exec, horizon);
        assert_eq!(stops.len(), 1);
        assert_eq!(stops[0].reason, LOOP + 2);
        assert!(stops[0].pending);
        assert_eq!(system.debug_68k(true).1, Some(LOOP + 2));
        // The stop leaves the machine where a plain run to the same cut does.
        let mut plain = machine(2);
        assert_eq!(
            plain.run_until(
                &mut Inspect::trace(Silent, TableKind::Fast),
                first,
                &mut plain.slot()
            ),
            RunOutcome::Reached(first)
        );
        let mut tools = system.hash_tools();
        assert_eq!(
            system.state_hash(&mut tools.0, &mut tools.1).unwrap(),
            plain.state_hash(&mut tools.0, &mut tools.1).unwrap()
        );
        system.replace_debug_resume(&mut exec.resume, &stops);
        let (second, _) = run(&mut system, &mut exec, horizon);
        assert!(system.compare_cd_cuts(first, second).unwrap().is_lt());
    }

    #[test]
    fn sub_step_retires_one_instruction() {
        let mut system = machine(1);
        let mut exec = armed(Stops {
            at: Some((SUB, LOOP)),
            step: None,
        });
        let horizon = Time::md(system.cut().edge + 100_000);
        let (_, stops) = run(&mut system, &mut exec, horizon);
        system.replace_debug_resume(&mut exec.resume, &stops);
        exec.obs = Stops {
            at: None,
            step: Some(SUB),
        };
        run(&mut system, &mut exec, horizon);
        assert_eq!(system.debug_68k(true).1, Some(LOOP + 2));
    }

    #[test]
    fn writes_reach_ram_through_each_view_and_refuse_the_rest() {
        let mut system = machine(1);
        assert_eq!(
            system.debug_write_ram(Some(MAIN), 0xff_1000, &[1, 2]),
            Ok(true)
        );
        assert_eq!(system.debug_cpu_byte(MAIN, 0xff_1001), Some(2));
        assert_eq!(
            system.debug_write_ram(Some(MAIN), 0xff_1000, &[1, 2]),
            Ok(false)
        );
        assert_eq!(system.debug_write_ram(Some(1), 0x10, &[3]), Ok(true));
        assert_eq!(system.sound_ram()[0x10], 3);
        assert_eq!(system.debug_write_ram(Some(SUB), 0x2000, &[4]), Ok(true));
        assert_eq!(system.cd_prg_ram()[0x2000], 4);
        assert_eq!(system.debug_write_ram(None, 0x3_ffff, &[5]), Ok(true));
        assert_eq!(system.debug_word_byte(0x3_ffff), Some(5));

        // Nothing of a refused range is stored.
        assert_eq!(
            system.debug_write_ram(None, 0x3_ffff, &[6, 7]),
            Err(DebugWriteMemoryError::InvalidTarget)
        );
        assert_eq!(system.debug_word_byte(0x3_ffff), Some(5));
        // The BIOS, and the PRG window while the Sub CPU runs.
        for address in [0x200, 0x02_0000] {
            assert_eq!(
                system.debug_write_ram(Some(MAIN), address, &[0]),
                Err(DebugWriteMemoryError::Refused)
            );
        }
    }

    #[test]
    fn a_write_under_the_program_counter_replaces_the_prefetched_word() {
        let mut system = machine(1);
        let mut exec = armed(Stops {
            at: Some((SUB, LOOP + 2)),
            step: None,
        });
        let horizon = Time::md(system.cut().edge + 100_000);
        let (_, stops) = run(&mut system, &mut exec, horizon);
        assert!(stops[0].pending);
        // MOVEQ #5,D3 in place of the NOP.
        assert_eq!(
            system.debug_write_ram(Some(SUB), LOOP + 2, &[0x76, 0x05]),
            Ok(true)
        );
        exec.obs.at = Some((SUB, LOOP + 4));
        run(&mut system, &mut exec, horizon);
        assert_eq!(system.debug_68k(true).0.d[3], 5);
    }

    #[test]
    fn shared_edge_patch_replaces_the_staged_multiply_on_first_continue() {
        let mut system = machine(1);
        let mut exec = armed(Stops {
            at: Some((SUB, LOOP)),
            step: None,
        });
        let horizon = Time::md(system.cut().edge + 100_000);
        let (_, stops) = run(&mut system, &mut exec, horizon);
        assert!(!stops[0].pending);
        assert_eq!(system.debug_68k(true).1, Some(LOOP));
        // MOVEQ #5,D3 in place of the MULU.
        assert_eq!(
            system.debug_write_ram(Some(SUB), LOOP, &[0x76, 0x05]),
            Ok(true)
        );
        exec.obs.at = Some((SUB, LOOP + 2));
        run(&mut system, &mut exec, horizon);
        assert_eq!(system.debug_68k(true).0.d[3], 5);
    }

    #[test]
    fn shared_edge_incompatible_patch_preserves_the_sub_cpu_and_ram() {
        let mut system = machine(1);
        let mut exec = armed(Stops {
            at: Some((SUB, LOOP)),
            step: None,
        });
        let horizon = Time::md(system.cut().edge + 100_000);
        let (cut, stops) = run(&mut system, &mut exec, horizon);
        assert!(!stops[0].pending);
        let (mut scratch, mut cache) = system.hash_tools();
        let hash = system.state_hash(&mut scratch, &mut cache).unwrap();
        let epoch = system.debug_epoch();
        // Replacing MULU with a predecrement cannot reuse its fetch.
        // The byte preceding the opcode must also stay untouched.
        assert_eq!(
            system.debug_write_ram(Some(SUB), LOOP - 1, &[0xab, 0x12, 0x20]),
            Err(DebugWriteMemoryError::Unavailable)
        );
        assert_eq!(
            system.debug_write_prg_ram(LOOP as usize - 1, &[0xab, 0x12, 0x20]),
            Err(DebugWriteMemoryError::Unavailable)
        );
        assert_eq!(system.cut(), cut);
        assert_eq!(system.debug_epoch(), epoch);
        assert_eq!(system.state_hash(&mut scratch, &mut cache).unwrap(), hash);
        // A refusal leaves the same stop usable for a compatible edit.
        assert_eq!(
            system.debug_write_prg_ram(LOOP as usize, &[0x76, 5]),
            Ok(true)
        );
        exec.obs.at = Some((SUB, LOOP + 2));
        run(&mut system, &mut exec, horizon);
        assert_eq!(system.debug_68k(true).0.d[3], 5);
    }

    #[test]
    fn a_play_run_consumes_the_sub_boundary_a_stoppable_run_left() {
        let mut system = machine(1);
        let start = system.cut().edge;
        // Reach a cut with a Sub instruction end announced beyond it.
        let mut edge = start;
        let owed = loop {
            edge += 1;
            assert!(edge < start + 5_000, "no announcement found");
            let (mut recovery, mut equality) = (system.slot(), system.slot());
            let outcome: RunOutcome<u32> = system.run_stoppable(
                &mut armed(Stops::default()),
                Time::md(edge),
                &mut recovery,
                &mut equality,
                &mut MdOutput::default(),
                &mut (),
                &mut (),
            );
            assert!(matches!(outcome, RunOutcome::Reached(_)));
            if let Some(boundary) = system.receipts.cd.boundaries[0][0] {
                break boundary.at;
            }
        };
        // Compare the location with a machine that never held the receipt.
        let mut plain = machine(2);
        let (mut passed, mut stale, mut wrong) = (0, Vec::new(), Vec::new());
        for at in (edge + 1..edge + 2_000).map(Time::md) {
            for system in [&mut system, &mut plain] {
                let mut recovery = system.slot();
                assert_eq!(
                    system.run_until(&mut Play, at, &mut recovery),
                    RunOutcome::Reached(at)
                );
            }
            let past = system.compare_cd_cuts(owed, at).unwrap().is_le();
            if system.joint_receipts().second_instruction_end_announced(0) == past {
                stale.push(at);
            }
            if past {
                passed += 1;
                let (got, want) = (system.debug_68k(true).1, plain.debug_68k(true).1);
                if got != want {
                    wrong.push((at, got, want));
                }
            }
        }
        assert!(passed > 1_000);
        assert!(
            wrong.is_empty(),
            "owed {owed:?}, stop {edge}, {} wrong, first {:?}",
            wrong.len(),
            wrong.first()
        );
        assert!(stale.is_empty(), "owed {owed:?}, kept as {stale:?}");
    }
}
