// SPDX-License-Identifier: MPL-2.0
//! Assembly side of the stamp engine. The device and its hardware spec are in
//! `crates/top-mcd/src/graphics.rs`; this module keeps its bus-master rank,
//! its clock, the arbitration against live CPU cycles and the observations.
use super::{CLOCK, CdPlayView, cd, gate::Unknown};
use crate::{Composition, Exec, Execution};
use core::num::NonZeroU64;
use top_bus::{CycleReq, Observer, Size};
use top_mcd::graphics::Effect;
pub(super) use top_mcd::graphics::Graphics;
use top_state::MemBlock;
use top_time::{DomainTimebase, Time, Timebase};

pub(super) const MASTER: u8 = 5;

/// Both schedulers must publish the same two observations. The final store
/// retires the job, so keep its registers but sample RAM after the write.
pub(super) fn effect_diagnostic<O: Observer>(
    graphics: &mut Graphics,
    ram: &mut MemBlock,
    pm: u8,
    strict: bool,
    diagnostics: &mut crate::diagnostics::Ring,
    observer: Option<&mut O>,
) -> Result<Effect, Unknown> {
    let first = diagnostics.enabled() && graphics.boundary() == Some(false);
    let finish = if O::MCD_STAMPS {
        match (graphics.boundary(), observer) {
            (Some(false), Some(obs)) => {
                obs.mcd_stamp(graphics.observed_job(false, pm, ram.bytes()));
                None
            }
            (Some(true), Some(obs)) => Some((*graphics, obs)),
            _ => None,
        }
    } else {
        None
    };
    let effect = graphics.effect(ram, pm, strict)?;
    if let Some((before, obs)) = finish {
        obs.mcd_stamp(before.observed_job(true, pm, ram.bytes()));
    }
    if first {
        diagnostics.push(crate::DiagnosticEvent::Stamp { active: true });
    }
    if effect.finished {
        diagnostics.push(crate::DiagnosticEvent::Stamp { active: false });
    }
    Ok(effect)
}

pub(super) const OSCILLATOR: top_time::ClockDef = top_time::ClockDef {
    period: NonZeroU64::MIN,
    ..CLOCK
};

impl CdPlayView<'_> {
    pub(super) fn stamp_deadline(&self) -> Option<u64> {
        self.c
            .gate
            .graphics
            .deadline(self.c.gate.word.main_blocked(), self.config.word)
    }

    pub(super) fn stamp_start<const PAC: bool, X: Exec>(
        &mut self,
        #[allow(unused_variables)] exec: &mut Execution<'_, X>,
        time: &DomainTimebase,
        edge: u64,
    ) -> Result<(), Unknown> {
        if self.stamp_deadline() != Some(edge) || self.c.gate.graphics.occupied_until().is_some() {
            return Ok(());
        }
        let sub = &self.c.cycle;
        let sub_end = sub.pending_effect().filter(|&end| {
            end > edge
                && matches!(
                    crate::mld::sub_address::<PAC>(sub.req().addr),
                    0x80000..=0xbffff
                )
        });
        let main_end = self
            .crossings
            .iter()
            .filter(|c| self.config.boot.word_ram(c.address) && !c.word.main_blocked())
            .filter_map(|c| c.cycle.pending_effect())
            .max()
            .map(|end| time.align_up(&OSCILLATOR, Time::md(end)))
            .filter(|&end| end > edge);
        let holder = sub_end.max(main_end);
        self.c
            .gate
            .graphics
            .grant(edge, holder, self.config.strict)?;
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE && holder.is_some() {
            exec.exec
                .cd_measurement(cd(edge), crate::measurement::CdWork::StampWait);
        }
        Ok(())
    }

    pub(super) fn stamp_effect<X: Exec>(
        &mut self,
        md: &crate::MdMachine,
        exec: &mut Execution<'_, X>,
        edge: u64,
    ) -> Result<(), Unknown> {
        let priority = self.c.gate.word.stamp_priority();
        let result = effect_diagnostic(
            &mut self.c.gate.graphics,
            &mut self.c.word,
            priority,
            self.config.strict,
            &mut self.c.diagnostics,
            exec.exec.observer(),
        )?;
        if result.finished {
            self.c.gate.stamp_done();
        }
        let mut events = exec.cd_events();
        if result.address.is_some() {
            events.device_beat(MASTER);
        }
        if events.observed()
            && let Some(addr) = result.address
        {
            let req = CycleReq {
                master: MASTER,
                kind: if result.stored.is_some() {
                    top_bus::CycleKind::Write
                } else {
                    top_bus::CycleKind::Read
                },
                addr: 0x80000 + addr,
                size: Size::Word,
                data: u32::from(result.stored.unwrap_or(0)),
                ..CycleReq::default()
            };
            events.word_device(
                self.c.gate.word,
                CycleReq {
                    addr,
                    data: u32::from(result.stored.unwrap_or(result.sampled)),
                    ..req
                },
                edge,
                if result.stored.is_some() {
                    result.stored_mask
                } else {
                    u16::MAX
                },
            );
            super::observe::<false, _>(
                exec,
                &req,
                cd(edge),
                u32::from(result.sampled),
                crate::Md::master_rank(md, MASTER),
                None,
            );
        }
        #[cfg(feature = "serial-measurement")]
        if X::MEASURE {
            use crate::measurement::CdWork;
            if result.dot {
                exec.exec.cd_measurement(cd(edge), CdWork::StampDot);
            }
            if result.address.is_some() {
                let work = if result.stored.is_some() {
                    CdWork::StampWrite
                } else {
                    CdWork::StampRead
                };
                exec.exec.cd_measurement(cd(edge), work);
            }
        }
        Ok(())
    }
}
