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

#[test]
fn cached_suffix_preserves_prefix_and_distinguishes_deferred_refresh() {
    let timing = crate::Timing::ntsc(251..254);
    let mut fast = Antic::new(timing.clone());
    let mut model = Antic::new(timing);
    let mut cache = SuffixCache::default();
    for mode in 0..16 {
        for start in [26, 42, 58, 105, 106, 113, 114] {
            for (index, pending) in [true, false, true, false].into_iter().enumerate() {
                let mut state = AnticState::cold();
                state.line = 12;
                state.ir = mode | 0x10;
                state.hscroll = 5;
                state.dmactl = 0x3f;
                state.clock.reset_edges(state.window());
                state.cycle = start - 1;
                state.active.phase = Phase::Odd;
                state.refresh_pending = pending;
                for chip in [&mut fast, &mut model] {
                    chip.s = state;
                    chip.schedule = None;
                    chip.dirty = true;
                    // A cache hit must leave this line's committed slots alone.
                    chip.slots.fill(u8::try_from(index).unwrap());
                }
                if index >= 2 {
                    assert!(
                        cache
                            .find(ScheduleKey::new(&state), start, pending)
                            .is_some()
                    );
                }
                fast.prepare_suffix(Some(&mut cache));
                model.reference_prepare_suffix();
                assert_eq!(fast.slots, model.slots, "mode {mode}, start {start}");
            }
        }
    }
}
