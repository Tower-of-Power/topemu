// SPDX-License-Identifier: MPL-2.0
use top_state::pod_struct;

use crate::{NEVER, PadTiming, TimeoutOrigin, deadline};

/// Button masks for a timestamped pad input. A set bit means pressed.
pub mod buttons {
    pub const UP: u16 = 1 << 0;
    pub const DOWN: u16 = 1 << 1;
    pub const LEFT: u16 = 1 << 2;
    pub const RIGHT: u16 = 1 << 3;
    pub const B: u16 = 1 << 4;
    pub const C: u16 = 1 << 5;
    pub const A: u16 = 1 << 6;
    pub const START: u16 = 1 << 7;
    pub const Z: u16 = 1 << 8;
    pub const Y: u16 = 1 << 9;
    pub const X: u16 = 1 << 10;
    pub const MODE: u16 = 1 << 11;
}

#[derive(Clone, Copy)]
pub(crate) struct Pad {
    pub(crate) pressed: u16,
    pub(crate) six: bool,
    th: bool,
    mux_th: bool,
    rises: u8,
    mux_rises: u8,
    settle: u64,
    expiry: u64,
}

pod_struct!(Pad {
    1 => pressed: u16, 2 => six: bool, 3 => th: bool, 4 => mux_th: bool,
    5 => rises: u8 => 0..5, 6 => mux_rises: u8 => 0..5, 7 => settle: u64, 8 => expiry: u64,
});

impl Pad {
    pub(crate) const fn power(six: bool, pressed: u16) -> Self {
        Self {
            pressed,
            six: six && pressed & buttons::MODE == 0,
            th: true,
            mux_th: true,
            rises: 0,
            mux_rises: 0,
            settle: NEVER,
            expiry: NEVER,
        }
    }

    pub(crate) fn th(&mut self, high: bool, floating: bool, at: u64, timing: PadTiming) {
        if self.th == high {
            return;
        }
        self.th = high;
        if self.six && (!high || !floating || timing.count_released_th) {
            let restart = match timing.origin {
                TimeoutOrigin::FirstRise => high && self.rises == 0,
                TimeoutOrigin::EveryRise => high,
                TimeoutOrigin::EveryEdge => true,
            };
            if restart {
                self.expiry = deadline(at, timing.timeout);
            }
            if high {
                self.rises = self.rises.saturating_add(1).min(4);
            }
        }
        self.settle = deadline(at, timing.mux);
        if self.settle == at {
            self.tick(at);
        }
    }

    pub(crate) fn next(self) -> u64 {
        self.settle.min(self.expiry)
    }

    pub(crate) fn tick(&mut self, at: u64) {
        if self.expiry == at {
            self.rises = 0;
            self.mux_rises = 0;
            self.expiry = NEVER;
        }
        if self.settle == at {
            self.mux_th = self.th;
            self.mux_rises = self.rises;
            self.settle = NEVER;
        }
    }

    pub(crate) fn parallel(self) -> u8 {
        let keys = !self.pressed;
        let [normal, extra] = keys.to_le_bytes();
        let shared = normal & 0x30;
        if self.mux_th {
            return if self.mux_rises == 3 {
                shared | extra & 0x0f
            } else {
                normal & 0x3f
            };
        }
        (normal >> 2) & 0x30
            | match self.mux_rises {
                2 => 0,
                3 => 0x0f,
                _ => normal & 3,
            }
    }

    pub(crate) fn parallel_with_th(mut self, th: bool) -> u8 {
        self.mux_th = th;
        self.parallel()
    }

    pub(crate) fn tap_nibble(self, index: usize) -> u8 {
        let [normal, extra] = (!self.pressed).to_le_bytes();
        match index {
            0 => normal & 0xf,
            1 => normal >> 4,
            _ => extra & 0xf,
        }
    }
}
