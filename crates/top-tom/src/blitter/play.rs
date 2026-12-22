// SPDX-License-Identifier: MPL-2.0
//! Run a Play blit against inline memory, using the same generators,
//! colour, depth and writeback rules as the cycle schedule.

use super::{
    Action, Blitter, Transfer,
    registers::{B_COUNT, B_STOP, STOPEN, halves},
};

impl Blitter {
    /// Complete a bounded command and return the total number of Tom clocks.
    /// The callback returns the transfer cost and data, or declines a slot
    /// that must use the exact bus. A declined slot is left pending.
    pub fn play_burst(
        &mut self,
        mut transfer: impl FnMut(Transfer) -> Option<(u64, u64)>,
    ) -> Option<u64> {
        let op = self.active.as_ref()?;
        let (outer, inner) = halves(op.regs.0[B_COUNT]);
        if self.programmed.0[B_STOP] & STOPEN != 0
            || outer == 0
            || u32::from(inner.max(1)) * u32::from(outer) > 262_144
        {
            return None;
        }
        let mut clocks = 0;
        loop {
            let data = match self.action() {
                Action::Transfer(slot) => {
                    let (data, ticks) = transfer(slot)?;
                    clocks += ticks.max(1);
                    data
                }
                Action::Tick => {
                    clocks += 1;
                    0
                }
                Action::Idle | Action::Stopped => return None,
            };
            if self.complete(data) {
                return Some(clocks);
            }
        }
    }
}
