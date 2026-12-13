// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use top_bus::{
    Master, Observer, RecordPhase,
    av::{AudioSink, FrameSink},
};
use top_state::{Slot, StateError};
use top_time::Time;

use crate::{Composition, Rewind, RunOutcome, System};

use crate::exec::{
    DebugHistory, Execution, Hit, IssuedAccess, MasterActivity, Pass, RunMark, flatten,
    match_announced, site_order, take_ties,
};

use super::{BoardVideo, InputKind, Sms, SmsMachine, SmsOutput, TABLE, bus, video};

#[derive(Clone, Copy)]
pub enum SmsDebugMemory {
    Rom,
    Wram,
    Vram,
    Cram,
    Sram,
}

impl System<Sms> {
    #[must_use]
    pub fn sms_debug_memory(&self, storage: SmsDebugMemory) -> &[u8] {
        let m = &self.machine.sys;
        match storage {
            SmsDebugMemory::Rom => m.cartridge.payload(),
            SmsDebugMemory::Wram => m.wram.bytes(),
            SmsDebugMemory::Vram => match &m.vdp {
                BoardVideo::Sega(vdp) => vdp.vram(),
                BoardVideo::Ti(vdp) => vdp.vram(),
            },
            SmsDebugMemory::Cram => m.vdp.sega().map_or(&[], super::Vdp::cram),
            SmsDebugMemory::Sram => self.sms_cart_ram(),
        }
    }

    #[must_use]
    pub fn sms_debug_byte(&self, address: u16) -> u8 {
        let m = &self.machine.sys;
        if address >= 0xc000 && !m.wram.is_empty() && m.bus.io.memory_control & 0x10 == 0 {
            m.wram.bytes()[usize::from(address) & (m.wram.len() - 1)]
        } else {
            bus::read_media(
                m.config.0,
                m.bios.as_ref(),
                &m.cartridge,
                &m.bus.io,
                address,
            )
        }
    }

    #[must_use]
    pub fn sms_debug_registers(&self) -> top_z80::Registers {
        self.machine.sys.cpu.state().regs
    }

    #[must_use]
    pub fn sms_debug_pc(&self) -> Option<u16> {
        let owed = self.receipts.epoch == self.debug_epoch && self.receipts.boundaries[0].is_some();
        self.machine.sys.cpu.debug_location(owed)
    }

    /// # Panics
    /// The Sega debugger is only available on the Sega VDP boards.
    #[must_use]
    pub fn sms_debug_vdp(&self) -> video::Debug<'_> {
        self.machine
            .sys
            .vdp
            .sega()
            .expect("Sega VDP debugger")
            .debug()
    }

    pub fn sms_discard_debug_edits(&mut self) {
        let host = &mut self.machine.sys.bus.host;
        let mut count = 0;
        for i in 0..host.len() {
            if let Some(change) = host[i].take()
                && !matches!(
                    change.kind,
                    InputKind::DebugColourSms
                        | InputKind::DebugColourGg
                        | InputKind::DebugColourGgUpper
                )
            {
                host[count] = Some(change);
                count += 1;
            }
        }
    }

    /// Run to a debugger cut and publish only its retained AV interval.
    #[allow(clippy::too_many_arguments)] // AV and both recovery workspaces are lent for the call.
    pub fn run_sms_stoppable<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        ceiling: &mut top_state::Slot<SmsMachine>,
        output: &mut SmsOutput,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        if self.sms_board().is_discrete_ti() {
            return RunOutcome::InvalidPolicy;
        }
        self.capture_sms_output(output, video, audio, |system| {
            system.sms_stop(exec, target, recovery, ceiling)
        })
    }

    #[allow(clippy::too_many_lines)] // Keep the anchor, pass decision and journal commit in one transaction.
    fn sms_stop<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        target: Time,
        recovery: &mut top_state::Slot<SmsMachine>,
        ceiling: &mut top_state::Slot<SmsMachine>,
    ) -> RunOutcome<R>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        let from = self.cut();
        if Sms::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| ceiling.check(&self.machine))
            .and_then(|()| self.save(recovery))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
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
        let entry = RunMark::take(exec);
        let mut announced = match_announced(exec, &self.receipts.boundaries, target.edge, &entry);
        let horizon = announced
            .iter()
            .map(|hit| hit.cut.edge)
            .fold(target.edge, u64::min);
        self.machine.begin_provisional();
        let mut run = Execution::new(exec, horizon, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.irq_at = self.receipts.irq_at;
        run.with_matches();
        Sms::run(&mut self.machine.sys, &mut run, from.edge);
        let cut = Time::md(run.stop_at);
        let mut ties = Vec::new();
        take_ties(&mut announced, cut.edge, &mut ties);
        take_ties(&mut run.requests, cut.edge, &mut ties);
        let (boundaries, irq) = if run.through.is_some_and(|edge| edge >= cut.edge) {
            entry.restore(run.exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            let mut retained = Execution::new(run.exec, cut.edge, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.irq_at = self.receipts.irq_at;
            retained.with_matches();
            Sms::run(&mut self.machine.sys, &mut retained, from.edge);
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            (retained.boundaries, retained.irq_at)
        } else {
            (run.boundaries, run.irq_at)
        };
        let exec = run.exec;
        self.machine.set_cut(cut);
        if let Err(error) = self.sms_equal_cut(exec, ceiling, cut, irq, &mut ties) {
            entry.restore(exec);
            return match top_state::load(&mut self.machine, recovery) {
                Ok(()) => RunOutcome::StateError(error),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        self.receipts.retain(&boundaries, irq, cut);
        exec.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            exec.resume.clear();
        }
        let tx = &self.machine.sys.bus.transaction;
        let mut stops = flatten(ties, |hit| {
            if hit.at.edge.checked_add(1) != Some(cut.edge) {
                return None;
            }
            let req = tx.req();
            let access =
                (tx.phase() != RecordPhase::Idle && req.request == hit.at).then(|| IssuedAccess {
                    address: req.addr,
                    kind: req.kind,
                    pending: tx.pending_effect().is_some(),
                });
            Some(MasterActivity {
                access,
                address_registers: Vec::new(),
                exception_vector: None,
                interrupt_accepted: irq[0] == Some(hit.at),
            })
        });
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }
    fn sms_equal_cut<O, R>(
        &mut self,
        exec: &mut crate::Inspect<O>,
        ceiling: &mut Slot<SmsMachine>,
        cut: Time,
        irq: [Option<Time>; crate::exec::MAX_MASTERS],
        ties: &mut Vec<Hit<Vec<crate::RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: Observer<Reason = Vec<crate::RuleMatch<R>>> + Rewind,
    {
        if self.machine.sys.cpu.now() != cut.edge || cut.edge == u64::MAX {
            return Ok(());
        }
        // Check the exclusive endpoint without appending provisional AV.
        self.save(ceiling)?;
        let video = self.machine.sys.video_output.take();
        let audio = self.machine.sys.audio.output.take();
        let mark = RunMark::take(exec);
        self.machine.begin_provisional();
        let mut instant = Execution::new(exec, cut.edge + 1, &TABLE);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.irq_at = irq;
        instant.with_matches();
        Sms::run(&mut self.machine.sys, &mut instant, cut.edge);
        take_ties(&mut instant.requests, cut.edge, ties);
        mark.restore(instant.exec);
        let result = top_state::load(&mut self.machine, ceiling);
        self.machine.sys.video_output = video;
        self.machine.sys.audio.output = audio;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::{SmsBoard, tests::hash};

    #[test]
    fn snapshot_preserves_flags_and_both_latches() {
        for board in [SmsBoard::Sms2ExportNtsc, SmsBoard::GameGear3155378Ntsc] {
            let mut system = System::<Sms>::sms_direct_boot(
                board,
                [0x76].as_slice().into(),
                core::num::NonZeroU64::MIN,
            )
            .unwrap();
            let vdp = system.machine.sys.vdp.sega_mut();
            vdp.flag_collision();
            vdp.flag_overflow(9);
            vdp.write_data(0x5a);
            vdp.write_control(0xa6);
            let before = hash(&mut system);
            for _ in 0..10 {
                let v = system.sms_debug_vdp();
                assert_eq!(v.status & 0x60, 0x60);
                assert_eq!(v.read_buffer, 0x5a);
                assert_eq!(v.address & 255, 0xa6);
                assert!(v.second_command_byte);
                assert_eq!(v.cram.len(), if board.is_gg() { 64 } else { 32 });
                assert_eq!(system.sms_debug_byte(0), 0x76);
                assert_eq!(hash(&mut system), before);
            }
        }
    }
}
