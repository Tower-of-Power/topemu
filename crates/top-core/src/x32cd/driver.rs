// SPDX-License-Identifier: MPL-2.0
//! Joint Exact frontier and cooperative Play windows (32xcd-composition.md, D3/D6).
use super::{Machine, Profile};
use crate::mcd::MegaCdUnit;
use crate::x32::map::CartridgeSlot;
use crate::x32::{S32xUnit, Serial};
use crate::{Exec, Execution, RunFault, Time};

impl Machine {
    pub(super) fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        debug_assert_eq!(exec.exact(), self.config.profile == Profile::Exact);
        if X::OBSERVED || X::COUNTED || X::STEPPED {
            self.with_cd_bank(exec, self.md.reverse_rank(), |machine, exec| {
                machine.dispatch(exec, from, target)
            })
        } else {
            self.dispatch(exec, from, target)
        }
    }

    fn dispatch<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        match self.config.slot {
            CartridgeSlot::Pro => self.advance_slot::<X, true, true>(exec, from, target),
            CartridgeSlot::PagedRam => self.advance_slot::<X, true, false>(exec, from, target),
            _ => self.advance_slot::<X, false, false>(exec, from, target),
        }
    }

    fn advance_slot<X: Exec, const SPLIT: bool, const PRO: bool>(
        &mut self,
        exec: &mut Execution<'_, X>,
        from: u64,
        target: Time,
    ) -> Result<(), (Time, RunFault)> {
        let config = &self.config;
        self.md.settle_guest_diagnostics(from);
        self.expansion.begin_interval(&config.cd, exec);
        let mut cd = self.expansion.port(&config.cd);
        let link = &mut self.slot.link;
        if config.profile == Profile::Play {
            let hooks = exec.exec.hooks();
            let sh_before = self.slot.island.sh_work_before(hooks);
            let result = cd.advance_slices::<false, S32xUnit, _>(
                &mut self.md,
                exec,
                from,
                target,
                |md, exec, at, limit, slice_end, mut port| {
                    self.slot.island.play_step::<MegaCdUnit, _, PRO>(
                        md,
                        link,
                        config.overlay.as_slice(),
                        config.service,
                        exec,
                        at,
                        limit,
                        slice_end,
                        |md, exec, start, window| {
                            md.run_32xcd::<_, true, PRO>(
                                exec,
                                start,
                                window,
                                &mut port,
                                config.slot,
                            )
                        },
                    )
                },
            );
            if result.is_ok() && exec.device_stop.is_none() && exec.audit_error.is_none() {
                self.slot.island.report_sh_work(hooks, sh_before);
            }
            return result;
        }
        self.slot.island.begin_serial(exec);
        // The fine CD resolver settles tied reads, changes and Sub/device
        // starts before lending the MD host to the serial X equality group.
        // Bound each window by the line as well. A Sub timer cannot be
        // skipped because Exact visits every Sub edge. X has its own
        // frontier here. Only Play depends on offers at Main waits.
        let result = cd.advance_serial::<false, _>(
            &mut self.md,
            exec,
            from,
            target,
            |md, exec, at, limit, port| {
                let limit = limit.min(crate::mcd::play::line_end(at));
                Serial::<true, false, SPLIT, PRO> {
                    md,
                    x: &mut self.slot.island,
                    map: &mut link.map,
                    comm_cycle: &mut link.comm_cycle,
                    pair_comm_cycle: &mut link.pair_comm_cycle,
                    irq_edges: &mut link.irq_edges,
                    sound_cart_end: &mut link.sound_cart_end,
                    overlay: config.overlay.as_slice(),
                    strict: config.strict,
                    main_service: config.service,
                    corrected_wdt: false,
                }
                .run_adapter::<MegaCdUnit, _>(exec, at, limit, Some(port))
            },
        );
        self.md.materialize_adapter(exec);
        // X settles through the exclusive MD projection, so no PWM
        // event can be published past the MD sound cursor.
        self.md.flush_cd_audio(exec.exec.hooks());
        result
    }
}

#[cfg(test)]
#[path = "../../tests/support/x32cd_reset.rs"]
mod tests;
