// SPDX-License-Identifier: MPL-2.0
//! Original scalar implementation used for differential testing.

use super::*;

impl Clock {
    pub(crate) fn reference_capture(&mut self, cycle: u8) {
        self.start_fixed |= self.start != 0 && cycle >= self.start - 1;
        self.end_fixed |= self.end != 0 && cycle >= self.end - 1;
    }
}

impl Antic {
    pub(crate) fn reference_prepare_suffix(&mut self) {
        if !self.dirty {
            return;
        }
        let start = self.s.cycle + u8::from(self.s.active.phase != Phase::Closed);
        let key = ScheduleKey::new(&self.s);
        if self
            .schedule
            .is_some_and(|(cached, from)| key == cached && start >= from)
        {
            self.dirty = false;
            return;
        }
        let mut pending = self.s.refresh_pending;
        for cycle in start..SLOTS_PER_LINE {
            if (25..=57).contains(&cycle) && cycle % 4 == 1 {
                pending = true;
            }
            let mut slot = self.s.playfield_slot(cycle);
            if pending && cycle <= 106 && !is_real(slot) {
                slot |= REFRESH;
                pending = false;
            }
            self.slots[usize::from(cycle)] = slot;
        }
        self.schedule = Some((key, start));
        self.dirty = false;
    }
}
