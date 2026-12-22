// SPDX-License-Identifier: MPL-2.0

use crate::{Antic, AnticState};
use top_state::pod_struct;

// Four colour clocks of reload latency fit in four machine slots, plus
// the current slot. Each byte retains the attributes sampled by its reload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReloadKind {
    Empty = 0,
    Glyph = 1,
    Bitmap = 2,
    FastBitmap = 3,
}

top_state::pod_enum!(ReloadKind: u8 { Empty = 0, Glyph = 1, Bitmap = 2, FastBitmap = 3 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Reload {
    bits: u8,
    palette: u8,
    kind: ReloadKind,
}

pod_struct!(Reload {
    1 => bits: u8,
    2 => palette: u8 => 0..8,
    3 => kind: ReloadKind,
});

impl Reload {
    const EMPTY: Self = Self {
        bits: 0,
        palette: 0,
        kind: ReloadKind::Empty,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Pixels {
    pending: [Reload; 5],
    shift: u8,
    remaining: u8,
    held: u8,
    repeat: u8,
    palette: u8,
    prior: u8,
    pub(super) hires_blank: bool,
    fast_mode8: bool,
}

pod_struct!(Pixels {
    1 => pending: [Reload; 5],
    2 => shift: u8,
    3 => remaining: u8 => 0..9,
    4 => held: u8 => 0..8,
    5 => repeat: u8 => 0..4,
    6 => palette: u8 => 0..8,
    7 => prior: u8 => 0..8,
    8 => hires_blank: bool,
    9 => fast_mode8: bool,
});

pub(super) const fn hires(mode: u8) -> bool {
    matches!(mode, 2 | 3 | 15)
}

impl Pixels {
    pub(super) const CLEAR: Self = Self {
        pending: [Reload::EMPTY; 5],
        shift: 0,
        remaining: 0,
        held: 0,
        repeat: 0,
        palette: 0,
        prior: 0,
        hires_blank: false,
        fast_mode8: false,
    };

    pub(super) const fn valid(self) -> bool {
        self.prior != 1 && self.prior != 2 && self.prior != 3
    }

    pub(super) fn clear_line(&mut self) {
        *self = Self {
            hires_blank: self.hires_blank,
            ..Self::CLEAR
        };
    }

    pub(super) fn queue_glyph(&mut self, cycle: u8, bits: u8, palette: u8) {
        self.pending[usize::from((cycle + 3) % 5)] = Reload {
            bits,
            palette,
            kind: ReloadKind::Glyph,
        };
    }

    pub(super) fn queue_bitmap(&mut self, cycle: u8, cursor: u8, fast: bool) {
        self.pending[usize::from((cycle + 4) % 5)] = Reload {
            bits: cursor,
            palette: 0,
            kind: if fast {
                ReloadKind::FastBitmap
            } else {
                ReloadKind::Bitmap
            },
        };
    }

    #[cfg(test)]
    pub(super) fn queued_glyph(&self, cycle: u8) -> Option<u8> {
        let reload = self.pending[usize::from(cycle % 5)];
        (reload.kind == ReloadKind::Glyph).then_some(reload.bits)
    }

    fn reload(&mut self, cycle: u8, buffer: &[u8; 48]) {
        let reload = core::mem::replace(&mut self.pending[usize::from(cycle % 5)], Reload::EMPTY);
        self.shift |= match reload.kind {
            ReloadKind::Empty => return,
            ReloadKind::Glyph => reload.bits,
            ReloadKind::Bitmap | ReloadKind::FastBitmap => buffer
                .get(usize::from(reload.bits))
                .copied()
                .unwrap_or(0xff),
        };
        self.fast_mode8 = reload.kind == ReloadKind::FastBitmap;
        self.palette = reload.palette;
        self.remaining = 8;
        self.repeat = 0;
    }

    fn shift(&mut self, mode: u8) -> u8 {
        if mode < 2 {
            return 0;
        }
        let (bits, duration) = match mode {
            8 if self.fast_mode8 => (2, 2),
            8 => (2, 4),
            9 => (1, 2),
            10 => (2, 2),
            6 | 7 | 11 | 12 => (1, 1),
            _ => (2, 1),
        };
        if self.repeat != 0 {
            self.repeat -= 1;
            return self.held;
        }
        let (value, carry) = if self.remaining == 0 {
            (0, 0)
        } else {
            (self.shift >> (8 - bits), duration - 1)
        };
        self.shift <<= bits;
        self.remaining = self.remaining.saturating_sub(bits);
        self.repeat = carry;
        self.held = match (mode, value) {
            (2 | 3 | 15, _) => 4 + value,
            (_, 0) => 0,
            (6 | 7 | 9 | 11 | 12, _) => 4 + self.palette,
            (4 | 5, 3) => 6 + self.palette,
            (_, _) => 3 + value,
        };
        self.held
    }
}

impl AnticState {
    pub(super) fn queue_glyph(&mut self, mut glyph: u8, name: u8) {
        let mode = self.mode();
        let palette = match mode {
            2 | 3 => {
                let descender = mode == 3 && name & 0x7f >= 0x60;
                let blank_row = if descender {
                    self.row < 2
                } else {
                    (8..10).contains(&self.row)
                };
                if blank_row || (name & 0x80 != 0 && self.chactl & 1 != 0) {
                    glyph = 0;
                }
                if name & 0x80 != 0 && self.chactl & 2 != 0 {
                    glyph = !glyph;
                }
                0
            }
            4 | 5 => name >> 7,
            _ => name >> 6,
        };
        self.pixels.queue_glyph(self.cycle, glyph, palette);
    }
}

impl Antic {
    pub(super) fn an(&mut self, odd: bool) -> u8 {
        let s = &mut self.s;
        let x = 2 * s.cycle + u8::from(odd);
        let mode = s.mode();
        if !odd {
            s.pixels.reload(s.cycle, &s.buffer);
        }
        let raw = s.pixels.shift(mode);
        let previous = core::mem::replace(&mut s.pixels.prior, raw);
        let width = s.dmactl & 3;
        let visible = (8..248).contains(&s.line);
        let extended = !visible && s.pixels.hires_blank && width != 0;
        let blank = if hires(mode) || s.pixels.hires_blank {
            3
        } else {
            2
        };
        let within_aperture = match width {
            1 => (64..192).contains(&x),
            2 => (48..208).contains(&x),
            3 => (44..222).contains(&x),
            _ => false,
        };
        if self.timing.sync_lines.contains(&s.line) && !(extended && within_aperture) {
            return 1;
        }
        if !(visible || extended && within_aperture) || !(34..222).contains(&x) {
            return blank;
        }
        if extended {
            return 4;
        }
        if !within_aperture {
            return 0;
        }
        if s.ir & 0x10 != 0 && s.hscroll & 1 != 0 {
            if hires(mode) && previous == 0 {
                4
            } else {
                previous
            }
        } else {
            raw
        }
    }
}
