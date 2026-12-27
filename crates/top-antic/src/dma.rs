// SPDX-License-Identifier: MPL-2.0

use crate::{Antic, AnticState, Phase, SLOTS_PER_LINE};
use top_state::pod_struct;

pub(super) const NAME: u8 = 1;
pub(super) const BITMAP: u8 = 2;
pub(super) const GLYPH: u8 = 4;
pub(super) const REPLAY: u8 = 8;
pub(super) const REFRESH: u8 = 16;
const REAL: u8 = 32;
pub(super) const FAST_MODE8: u8 = 64;
const SLOT_MASK: u8 = NAME | BITMAP | GLYPH | REPLAY | REFRESH | REAL | FAST_MODE8;
const FETCH: u8 = NAME | BITMAP | GLYPH;

/// All clock coordinates are expressed at the undelayed name tap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Window {
    start: u8,
    end: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Clock {
    start: u8,
    end: u8,
    start_fixed: bool,
    end_fixed: bool,
    carry: u8,
    tail: u8,
    overrun: u8,
    pub(super) previous_mode: u8,
}

pod_struct!(Clock {
    1 => start: u8 => 0..34,
    2 => end: u8 => 0..114,
    3 => start_fixed: bool,
    4 => end_fixed: bool,
    5 => carry: u8,
    6 => tail: u8,
    7 => overrun: u8,
    8 => previous_mode: u8 => 0..16,
});

const PERIOD: [u8; 16] = [1, 1, 2, 2, 2, 2, 4, 4, 8, 8, 4, 4, 4, 2, 2, 2];

const fn image(phase: u8, period: u8) -> u8 {
    let repeated = match period {
        2 => 0x55,
        4 => 0x11,
        _ => 1,
    };
    repeated << (phase % period)
}

impl Clock {
    pub(super) const IDLE: Self = Self {
        start: 0,
        end: 0,
        start_fixed: false,
        end_fixed: false,
        carry: 0,
        tail: 0,
        overrun: 0,
        previous_mode: 0,
    };

    pub(super) const fn valid(self) -> bool {
        self.tail & !0x38 == 0
            && self.overrun & !GLYPH == 0
            && (!self.start_fixed || self.start != 0)
            && (!self.end_fixed || self.end != 0)
    }

    pub(super) fn reset_edges(&mut self, window: Window) {
        self.start = window.start;
        self.end = window.end;
        self.start_fixed = false;
        self.end_fixed = false;
    }

    pub(super) fn next_capture(self) -> u8 {
        let start = if self.start != 0 && !self.start_fixed {
            self.start - 1
        } else {
            u8::MAX
        };
        let end = if self.end != 0 && !self.end_fixed {
            self.end - 1
        } else {
            u8::MAX
        };
        start.min(end)
    }

    pub(super) fn capture(&mut self, cycle: u8) {
        self.start_fixed |= self.start != 0 && cycle >= self.start - 1;
        self.end_fixed |= self.end != 0 && cycle >= self.end - 1;
    }

    pub(super) fn retime(&mut self, cycle: u8, window: Window) {
        if !self.start_fixed {
            self.start = if window.start != 0 && cycle <= 10.max(window.start - 2) {
                window.start
            } else {
                0
            };
        }
        if !self.end_fixed {
            self.end = window.end;
        }
    }

    pub(super) fn change_mode(&mut self, old: u8, new: u8) {
        if new < 2 {
            self.carry = 0;
            self.tail = 0;
            return;
        }
        let period = PERIOD[usize::from(new)];
        if period < PERIOD[usize::from(old)] {
            let first_period = self.carry & (u8::MAX >> (8 - period));
            self.carry = match period {
                2 => first_period * 0x55,
                4 => first_period * 0x11,
                _ => first_period,
            };
        } else if period == 8 && old != new && PERIOD[usize::from(old)] < 8 {
            self.carry |= self.tail;
        }
    }

    fn phases(self, cycle: u8, period: u8) -> u8 {
        let mut phases = self.carry;
        if self.start != 0 && cycle >= self.start {
            phases |= image(self.start, period);
        }
        if self.end != 0 && cycle >= self.end {
            phases &= !image(self.end, period);
        }
        phases
    }

    fn pulse(self, cycle: u8, tap: u8, period: u8) -> bool {
        let at = cycle.wrapping_sub(tap);
        let phases = if cycle >= tap {
            self.phases(at, period)
        } else {
            self.carry
        };
        phases & (1 << (at % 8)) != 0
    }

    pub(super) fn finish_line(&mut self, mode: u8) {
        let period = PERIOD[usize::from(mode)];
        self.overrun = if (2..8).contains(&mode) && self.pulse(114, 3, period) {
            GLYPH
        } else {
            0
        };
        self.tail = 0;
        if mode >= 2 && self.end >= period {
            let last = self.end - period;
            for c in 109..=111 {
                if c <= last && (last - c) % period == 0 && self.pulse(c, 0, period) {
                    self.tail |= 1 << (c - 106);
                }
            }
        }
        self.carry = self.phases(113, period).rotate_right(2);
        self.previous_mode = mode;
    }
}

impl AnticState {
    pub(super) fn window(&self) -> Window {
        let mut width = self.dmactl & 3;
        let mode = self.mode();
        if width == 0 || mode < 2 || !(8..248).contains(&self.line) {
            return Window::default();
        }
        let mut coarse = 0;
        if self.ir & 0x10 != 0 {
            width = (width + 1).min(3);
            coarse = self.hscroll / 2;
        }
        let start = 34 - 8 * width + coarse;
        let end = start + 48 + 16 * width;
        Window { start, end }
    }

    fn playfield_slot(&self, cycle: u8) -> u8 {
        let mode = self.mode();
        if mode < 2 || !(8..248).contains(&self.line) {
            return 0;
        }
        let clock = self.clock;
        let period = PERIOD[usize::from(mode)];
        let mut slot = if cycle == 0 { clock.overrun } else { 0 };
        if mode < 8 {
            if self.first && clock.pulse(cycle, 0, period) {
                slot |= NAME;
            }
            if clock.pulse(cycle, 3, period) {
                slot |= GLYPH;
            }
        } else if clock.pulse(cycle, 2, period) {
            slot |= if self.first { BITMAP } else { REPLAY };
            if mode == 8 {
                let phases = if cycle < 2 {
                    clock.carry
                } else {
                    clock.phases(cycle - 2, period)
                };
                if phases & 0x55 != 0 && phases & 0xaa != 0 {
                    slot |= FAST_MODE8;
                }
            }
        }
        if slot & FETCH != 0 && (1..=105).contains(&cycle) && self.dmactl & 3 != 0 {
            slot |= REAL;
        }
        slot
    }
}

/// Rows share a schedule when their fetch class and clock image match.
/// Address-only controls and the odd scroll bit leave this key intact.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct ScheduleKey {
    visible: bool,
    first: bool,
    mode: u8,
    enabled: bool,
    start: u8,
    end: u8,
    carry: u8,
    overrun: u8,
}

impl ScheduleKey {
    fn new(s: &AnticState) -> Self {
        let visible = (8..248).contains(&s.line);
        if !visible {
            return Self {
                visible,
                first: false,
                mode: 0,
                enabled: false,
                start: 0,
                end: 0,
                carry: 0,
                overrun: 0,
            };
        }
        Self {
            visible,
            first: s.first,
            mode: s.mode(),
            enabled: s.dmactl & 3 != 0,
            start: s.clock.start,
            end: s.clock.end,
            carry: s.clock.carry,
            overrun: s.clock.overrun,
        }
    }
}

type Slots = [u8; SLOTS_PER_LINE as usize];

struct Suffix {
    key: ScheduleKey,
    start: u8,
    pending: bool,
    slots: Slots,
}

/// Optional scratch for a line opening and recurring retimings across
/// neighbouring rasters. May be discarded at any time.
#[derive(Default)]
pub struct SuffixCache {
    entries: [Option<Suffix>; 4],
    next: usize,
}

impl SuffixCache {
    fn find(&self, key: ScheduleKey, start: u8, pending: bool) -> Option<&Slots> {
        self.entries
            .iter()
            .flatten()
            .find(|s| s.start == start && s.pending == pending && s.key == key)
            .map(|s| &s.slots)
    }

    fn remember(&mut self, suffix: Suffix) {
        self.entries[self.next] = Some(suffix);
        self.next = (self.next + 1) % self.entries.len();
    }
}

impl Antic {
    #[cold]
    pub(super) fn prepare_suffix(&mut self, cache: Option<&mut SuffixCache>) {
        let start = self.s.cycle + u8::from(self.s.active.phase != Phase::Closed);
        let key = ScheduleKey::new(&self.s);
        if self
            .schedule
            .is_some_and(|(cached, from)| key == cached && start >= from)
        {
            self.dirty = false;
            return;
        }
        let pending = self.s.refresh_pending;
        if let Some(slots) = cache.as_ref().and_then(|c| c.find(key, start, pending)) {
            let from = usize::from(start);
            self.slots[from..].copy_from_slice(&slots[from..]);
        } else {
            self.build_suffix(start, pending);
            if let Some(cache) = cache {
                cache.remember(Suffix {
                    key,
                    start,
                    pending,
                    slots: self.slots,
                });
            }
        }
        self.schedule = Some((key, start));
        self.dirty = false;
    }

    fn build_suffix(&mut self, start: u8, mut pending: bool) {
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
    }
}

pub(super) const fn is_real(slot: u8) -> bool {
    slot & REAL != 0
}

pub(super) const fn valid_slot(slot: u8, cycle: u8) -> bool {
    slot & !SLOT_MASK == 0
        && (!is_real(slot)
            || (cycle >= 1 && cycle <= 105 && slot & FETCH != 0 && slot & REFRESH == 0))
        && (slot & REFRESH == 0 || (cycle >= 25 && cycle <= 106))
        && (slot & FAST_MODE8 == 0 || slot & (BITMAP | REPLAY) != 0)
}

#[cfg(test)]
#[path = "dma_reference.rs"]
mod reference;
