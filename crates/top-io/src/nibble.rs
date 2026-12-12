// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use crate::{NEVER, TR, deadline, pad::Pad};

#[derive(Clone, Copy)]
pub(crate) struct Handshake {
    pub(crate) selected: bool,
    pub(crate) phase: u8,
    pub(crate) tl: bool,
    request: bool,
    pub(crate) next: u64,
}

pod_struct!(Handshake {
    1 => selected: bool, 2 => phase: u8 => 0..31, 3 => tl: bool,
    4 => request: bool, 5 => next: u64,
});

impl Handshake {
    pub(crate) const fn power() -> Self {
        Self {
            selected: false,
            phase: 0,
            tl: true,
            request: true,
            next: NEVER,
        }
    }

    pub(crate) fn select(&mut self, at: u64, delay: u32) {
        *self = Self {
            selected: true,
            ..Self::power()
        };
        self.next = deadline(at, delay);
    }

    pub(crate) fn end(&mut self, tr: bool, at: u64, delay: u32) {
        self.selected = false;
        self.phase = 0;
        self.request = tr;
        self.next = deadline(at, delay);
    }

    pub(crate) fn request(&mut self, tr: bool, at: u64, delay: u32, end: u8) {
        if tr != self.request && self.phase < end {
            self.request = tr;
            // A request returning to the acknowledged level cancels an unacknowledged step.
            self.next = if tr == self.tl {
                NEVER
            } else {
                deadline(at, delay)
            };
        }
    }

    /// Returns true when a new payload nibble was acknowledged.
    pub(crate) fn tick(&mut self, at: u64) -> bool {
        if self.next != at {
            return false;
        }
        self.next = NEVER;
        if self.selected && self.tl != self.request {
            self.tl = self.request;
            self.phase = self.phase.saturating_add(1).min(30);
            return true;
        }
        self.tl = self.request;
        false
    }

    pub(crate) const fn tl_bit(self) -> u8 {
        if self.tl { crate::TL } else { 0 }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Mouse {
    pending_x: i32,
    pending_y: i32,
    sample_x: i32,
    sample_y: i32,
    pub(crate) buttons: u8,
    pub(crate) sampled: bool,
    mega: bool,
}

pod_struct!(Mouse {
    1 => pending_x: i32, 2 => pending_y: i32, 3 => sample_x: i32,
    4 => sample_y: i32, 5 => buttons: u8, 6 => sampled: bool, 7 => mega: bool,
});

impl Mouse {
    pub(crate) const fn power(mega: bool) -> Self {
        Self {
            pending_x: 0,
            pending_y: 0,
            sample_x: 0,
            sample_y: 0,
            buttons: 0,
            sampled: false,
            mega,
        }
    }

    pub(crate) fn motion(&mut self, dx: i32, dy: i32, buttons: u8) {
        self.pending_x = self.pending_x.saturating_add(dx);
        self.pending_y = self.pending_y.saturating_add(dy);
        self.buttons = buttons & if self.mega { 15 } else { 3 };
    }

    pub(crate) fn sample(&mut self) {
        self.sampled = true;
        self.sample_x = self.pending_x;
        self.sample_y = self.pending_y;
    }

    pub(crate) fn end(&mut self) {
        if self.sampled {
            self.pending_x = self.pending_x.saturating_sub(self.sample_x);
            self.pending_y = self.pending_y.saturating_sub(self.sample_y);
            self.sampled = false;
        }
    }

    pub(crate) fn nibble(self, index: usize) -> u8 {
        let [x, ..] = self.sample_x.to_le_bytes();
        let [y, ..] = self.sample_y.to_le_bytes();
        match index {
            0 => {
                u8::from(self.sample_x < 0)
                    | u8::from(self.sample_y < 0) << 1
                    | u8::from(self.sample_x.unsigned_abs() > 255) << 2
                    | u8::from(self.sample_y.unsigned_abs() > 255) << 3
            }
            1 => self.buttons,
            2 => x >> 4,
            3 => x & 15,
            4 => y >> 4,
            _ => y & 15,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pins {
    pub(crate) mask: u8,
    pub(crate) high: u8,
}

pod_struct!(Pins { 1 => mask: u8, 2 => high: u8 });

impl Pins {
    pub(crate) const OPEN: Self = Self { mask: 0, high: 0 };

    pub(crate) const fn new(mask: u8, high: u8) -> Self {
        Self {
            mask,
            high: high & mask,
        }
    }

    pub(crate) const fn level(self, bit: u8) -> bool {
        (self.high | !self.mask) & bit != 0
    }

    pub(crate) const fn nibble(handshake: Handshake, nibble: u8) -> Self {
        Self::new(0x1f, handshake.tl_bit() | nibble)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TapSlot {
    pub(crate) kind: crate::Socket,
    pub(crate) pad: Pad,
    pub(crate) mouse: Mouse,
}

pod_struct!(TapSlot { 1 => kind: crate::Socket, 2 => pad: Pad, 3 => mouse: Mouse });

impl TapSlot {
    pub(crate) const fn power(kind: crate::Socket, held: u16) -> Self {
        Self {
            kind,
            pad: Pad::power(matches!(kind, crate::Socket::Pad6), held),
            mouse: Mouse::power(matches!(kind, crate::Socket::MegaMouse)),
        }
    }

    fn id(self) -> u8 {
        match self.kind {
            crate::Socket::Pad3 | crate::Socket::Pad6 => u8::from(self.pad.six),
            crate::Socket::SegaMouse | crate::Socket::MegaMouse => 2,
            crate::Socket::Empty => 15,
        }
    }

    fn len(self) -> usize {
        match self.id() {
            0 => 2,
            1 => 3,
            2 => 6,
            _ => 0,
        }
    }

    fn nibble(self, index: usize) -> u8 {
        match self.kind {
            crate::Socket::Pad3 | crate::Socket::Pad6 => self.pad.tap_nibble(index),
            crate::Socket::SegaMouse | crate::Socket::MegaMouse => self.mouse.nibble(index),
            crate::Socket::Empty => 15,
        }
    }
}

pub(crate) fn tap_end(slots: &[TapSlot; 4]) -> u8 {
    6 + slots
        .iter()
        .map(|slot| u8::try_from(slot.len()).unwrap_or(0))
        .sum::<u8>()
}

pub(crate) fn tap_nibble(slots: &[TapSlot; 4], phase: u8) -> u8 {
    match phase {
        0 => 15,
        1 | 2 => 0,
        3..=6 => slots[usize::from(phase - 3)].id(),
        _ => {
            let mut index = usize::from(phase - 7);
            for slot in slots {
                if index < slot.len() {
                    return slot.nibble(index);
                }
                index -= slot.len();
            }
            15
        }
    }
}

pub(crate) fn tap_ack(slots: &mut [TapSlot; 4], phase: u8) {
    let Some(mut index) = phase.checked_sub(7).map(usize::from) else {
        return;
    };
    for slot in slots {
        if index < slot.len() {
            if index == 0 && slot.id() == 2 {
                slot.mouse.sample();
            }
            return;
        }
        index -= slot.len();
    }
}

pub(crate) fn tap_finish(slots: &mut [TapSlot; 4]) {
    for slot in slots {
        slot.mouse.end();
    }
}

pub(crate) fn keypad(bytes: [u8; 10], phase: u8, tr: bool) -> u8 {
    const MASKS: [u8; 10] = [0xc0, 0, 0xa0, 0xd0, 0xff, 0x83, 9, 6, 0, 0x81];
    let idx = usize::from(phase / 2);
    let value = bytes.get(idx).copied().unwrap_or(0) & MASKS.get(idx).copied().unwrap_or(0);
    if tr { value & 15 } else { value >> 4 }
}

pub(crate) const fn tr(high: u8) -> bool {
    high & TR != 0
}
