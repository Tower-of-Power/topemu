// SPDX-License-Identifier: MPL-2.0
//! Debugger access to a Neo Geo CD at an exclusive cut.
//!
//! The stoppable run follows ADR-0013 §§2–3. The read views borrow storage and
//! decode the 68000 map without strobing a device: a peek at a port answers
//! nothing rather than a value that would differ from the bus read. The audio
//! of a stoppable run is published once, for the retained prefix only.
use super::{HYPOTHESIS_SOURCE, MAIN, Ngcd, NgcdMachine, SOUND, TABLE, audio::Capture, board};
use crate::{
    Composition, Execution, Inspect, Rewind, RuleMatch, RunOutcome, System,
    exec::{DebugHistory, Pass, RunMark, flatten, match_announced, site_order, take_ties},
};
use alloc::vec::Vec;
use top_bus::Observer;
use top_state::Slot;
use top_time::Time;

/// A Neo Geo CD processor, in the order of its bus masters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgcdCpu {
    /// The 68000 main CPU.
    Main,
    /// The Z80 sound CPU.
    Sound,
}

/// Physical storage the debugger borrows at a cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NgcdDebugMemory {
    /// 2 MiB program RAM at `0x000000`.
    Program,
    /// The installed system ROM, mapped at `0xc00000`.
    SystemRom,
    /// Both palette banks, bank 0 first.
    Palette,
    /// 4 MiB sprite tile RAM, reached through the upload window.
    Sprite,
    /// 1 MiB ADPCM sample RAM.
    Pcm,
    /// 128 KiB fix-layer RAM.
    Fix,
    /// 64 KiB Z80 RAM.
    SoundRam,
    /// The built-in memory card.
    Card,
    /// Backup RAM decoded at `0xd00000`.
    Backup,
}

impl System<Ngcd> {
    /// Borrow one physical storage block at this cut.
    #[must_use]
    pub fn ngcd_debug_memory(&self, storage: NgcdDebugMemory) -> &[u8] {
        let memory = &self.machine.sys.memory;
        match storage {
            NgcdDebugMemory::Program => memory.ram[board::PROGRAM].bytes(),
            NgcdDebugMemory::SystemRom => &memory.firmware.system,
            NgcdDebugMemory::Palette => memory.video.palette_bytes(),
            NgcdDebugMemory::Sprite => memory.ram[board::SPRITE].bytes(),
            NgcdDebugMemory::Pcm => memory.ram[board::PCM].bytes(),
            NgcdDebugMemory::Fix => memory.ram[board::FIX].bytes(),
            NgcdDebugMemory::SoundRam => memory.ram[board::SOUND_RAM].bytes(),
            NgcdDebugMemory::Card => memory.ram[board::CARD].bytes(),
            NgcdDebugMemory::Backup => memory.debug_backup(),
        }
    }

    /// One byte of the 68000 map with no side effect, or `None` for a port.
    #[must_use]
    pub fn ngcd_debug_main_byte(&self, address: u32) -> Option<u8> {
        let sys = &self.machine.sys;
        sys.memory
            .debug_main_byte(&sys.controls, usize::try_from(address).ok()?)
    }

    /// One byte of the Z80 memory map. All 64 KiB are RAM on this board.
    #[must_use]
    pub fn ngcd_debug_sound_byte(&self, address: u16) -> u8 {
        self.machine.sys.memory.ram[board::SOUND_RAM].bytes()[usize::from(address)]
    }

    #[must_use]
    pub fn ngcd_main_registers(&self) -> top_m68000::Registers {
        self.machine.sys.main.registers()
    }

    #[must_use]
    pub fn ngcd_sound_registers(&self) -> top_z80::Registers {
        self.machine.sys.sound.state().regs
    }

    /// The current or pending 68000 instruction at a debugger cut.
    #[must_use]
    pub fn ngcd_main_debug_pc(&self) -> u32 {
        self.machine.sys.main.debug_pc() & 0xff_ffff
    }

    /// Instruction at the cut, including an end announced beyond it.
    #[must_use]
    pub fn ngcd_debug_location(&self, cpu: NgcdCpu) -> Option<u32> {
        let master = match cpu {
            NgcdCpu::Main => MAIN,
            NgcdCpu::Sound => SOUND,
        };
        let owed = self.receipts.epoch == self.debug_epoch
            && self.receipts.boundaries[usize::from(master) * 2].is_some();
        let sys = &self.machine.sys;
        match cpu {
            NgcdCpu::Main => sys.main.debug_location(owed).map(|pc| pc & 0xff_ffff),
            NgcdCpu::Sound => sys.sound.debug_location(owed).map(u32::from),
        }
    }

    /// [`Self::run_ngcd_stoppable`] that publishes the retained PCM once.
    ///
    /// A replay or a rejected tie pass rewinds the capture with the mixer, so
    /// the batch holds exactly the frames up to the returned cut.
    pub fn run_ngcd_stoppable_with_audio<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let first = self.machine.sys.audio.mixer.index();
        self.machine.sys.audio.output = Some(Capture {
            first,
            frames: Vec::new(),
        });
        let outcome = self.run_ngcd_stoppable(inspect, target, recovery, endpoint);
        if let Some(mut capture) = self.machine.sys.audio.output.take()
            && matches!(
                outcome,
                RunOutcome::Reached(_)
                    | RunOutcome::Stopped { .. }
                    | RunOutcome::DeviceStopped { .. }
                    | RunOutcome::MediaFault { .. }
            )
        {
            let retained = self.machine.sys.audio.mixer.index().saturating_sub(first);
            capture
                .frames
                .truncate(usize::try_from(retained).unwrap_or(usize::MAX));
            if !capture.frames.is_empty() {
                audio.push(top_bus::av::PcmBatch {
                    first,
                    rate: top_audio::RATE,
                    frames: &capture.frames,
                });
            }
        }
        outcome
    }

    /// Run to the first stop or exclusive target, retaining only its prefix.
    ///
    /// The caller lends a recovery slot for the start and one for the
    /// provisional endpoint check (ADR-0013 §§2–3).
    #[allow(clippy::too_many_lines)] // Save, rewind and publish share one transaction.
    pub fn run_ngcd_stoppable<O, R>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        endpoint: &mut Slot<NgcdMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Ngcd::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| endpoint.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Err(error) = self.save(recovery) {
            return RunOutcome::StateError(error);
        }
        if let Some(history) = inspect.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                inspect.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                inspect.resume.clear();
            }
        }
        self.validate_receipts();
        let entry = RunMark::take(inspect);
        let mut announced =
            match_announced(inspect, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(inspect, Time::ngcd(horizon), &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        let fault = Ngcd::run_interval(
            &mut self.machine.sys,
            &mut run,
            from.edge,
            Time::ngcd(horizon),
        )
        .err();
        if let Some(fault) = fault
            && fault.0.edge <= run.stop_at
        {
            return match self.retain_fault_prefix(
                &mut run,
                recovery,
                &entry,
                (from, from.edge),
                fault,
            ) {
                Ok((cut, fault)) => fault.outcome(cut),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        let cut = Time::ngcd(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new_reference(run.exec, cut, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            if let Err(fault) =
                Ngcd::run_interval(&mut self.machine.sys, &mut retained, from.edge, cut)
            {
                return match self.retain_fault_prefix(
                    &mut retained,
                    recovery,
                    &entry,
                    (from, from.edge),
                    fault,
                ) {
                    Ok((cut, fault)) => fault.outcome(cut),
                    Err(error) => RunOutcome::StateError(error),
                };
            }
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let inspect = run.exec;
        self.machine.set_cut(cut);
        if cut.edge != u64::MAX && self.machine.sys.next(cut.edge) == cut.edge {
            if let Err(error) = self.save(endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            let mark = RunMark::take(inspect);
            self.machine.begin_provisional();
            let mut instant = Execution::new_reference(inspect, Time::ngcd(cut.edge + 1), &TABLE);
            instant.pass = Pass::Ties;
            instant.from = cut.edge;
            instant.irq_at = irq;
            instant.with_matches();
            let fault = Ngcd::run_interval(
                &mut self.machine.sys,
                &mut instant,
                cut.edge,
                Time::ngcd(cut.edge + 1),
            )
            .err();
            take_ties(&mut instant.requests, cut.edge, &mut ties);
            mark.restore(instant.exec);
            if let Err(error) = top_state::load(&mut self.machine, endpoint) {
                entry.restore(inspect);
                let error = top_state::load(&mut self.machine, recovery)
                    .err()
                    .unwrap_or(error);
                return RunOutcome::StateError(error);
            }
            if let Some((_, fault)) = fault {
                self.receipts.retain(&boundaries, irq, cut);
                return fault.outcome(cut);
            }
        }
        self.receipts.retain(&boundaries, irq, cut);
        inspect.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            inspect.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| {
            (
                s.at.edge,
                match s.source {
                    top_bus::SourceId::Master(id) => id,
                    _ => u8::MAX,
                },
                site_order(s.site),
                s.occurrence,
                s.rule_id,
            )
        });
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if let Some((_, error)) = run.device_stop {
            RunOutcome::DeviceStopped {
                cut,
                errors: alloc::vec![(HYPOTHESIS_SOURCE, error)],
                stops,
            }
        } else if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
}
