// SPDX-License-Identifier: MPL-2.0
//! Run a Play blit against inline memory, using the same generators,
//! colour, depth and writeback rules as the cycle schedule.

mod ink;

pub(super) use ink::{GENERAL, GOURAUD, PATTERN, SOURCE};

use super::{
    Action, Blitter, Transfer,
    address::Generator,
    registers::{B_COUNT, B_STOP, STOPEN, halves},
};
use ink::Ink;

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
        let generators = op.generators();
        let (_, phrase, width) = op.format();
        match Ink::for_command(op) {
            Ink::General => self.play_slots::<GENERAL>(generators, phrase, width, &mut transfer),
            Ink::Pattern => self.play_slots::<PATTERN>(generators, phrase, width, &mut transfer),
            Ink::Source => self.play_slots::<SOURCE>(generators, phrase, width, &mut transfer),
            Ink::Gouraud => self.play_slots::<GOURAUD>(generators, phrase, width, &mut transfer),
        }
    }

    fn play_slots<const INK: u8>(
        &mut self,
        generators: (Generator, Generator),
        phrase: bool,
        width: u8,
        mut transfer: impl FnMut(Transfer) -> Option<(u64, u64)>,
    ) -> Option<u64> {
        let op = self.active.as_mut()?;
        let mut clocks = 0;
        loop {
            let data = match op.action_with_ink::<INK>(generators, phrase, width) {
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
            if op.finish(data, false) {
                self.writeback();
                return Some(clocks);
            }
        }
    }
}

#[cfg(test)]
mod tests;
