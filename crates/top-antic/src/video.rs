// SPDX-License-Identifier: MPL-2.0

use crate::{Antic, AnticState, SLOTS_PER_LINE};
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

/// The mode's shifter width, repeat count and output for each pixel value.
#[derive(Clone, Copy)]
struct ShiftMode {
    bits: u8,
    delay: u8,
    codes: [u8; 4],
    palette_masks: [u8; 4],
}

impl ShiftMode {
    const BLANK: Self = Self::new(0, 0, [0; 4], [0; 4]);
    const LOW: Self = Self::new(2, 0, [0, 4, 5, 6], [0; 4]);
    const HIGH: Self = Self::new(2, 0, [4, 5, 6, 7], [0; 4]);
    const TEXT: Self = Self::new(2, 0, [0, 4, 5, 6], [0, 0, 0, u8::MAX]);
    const MONO: Self = Self::new(1, 0, [0, 4, 0, 0], [0, u8::MAX, 0, 0]);

    const fn new(bits: u8, delay: u8, codes: [u8; 4], palette_masks: [u8; 4]) -> Self {
        Self {
            bits,
            delay,
            codes,
            palette_masks,
        }
    }
}

static SHIFT_MODES: [ShiftMode; 16] = [
    ShiftMode::BLANK,
    ShiftMode::BLANK,
    ShiftMode::HIGH,
    ShiftMode::HIGH,
    ShiftMode::TEXT,
    ShiftMode::TEXT,
    ShiftMode::MONO,
    ShiftMode::MONO,
    ShiftMode {
        delay: 3,
        ..ShiftMode::LOW
    },
    ShiftMode {
        delay: 1,
        ..ShiftMode::MONO
    },
    ShiftMode {
        delay: 1,
        ..ShiftMode::LOW
    },
    ShiftMode::MONO,
    ShiftMode::MONO,
    ShiftMode::LOW,
    ShiftMode::LOW,
    ShiftMode::HIGH,
];

const PIXEL: u8 = 8;
const VISIBLE: usize = 0;
const BLANK: usize = 1;
const EXTENDED: usize = 2;
const EXTENDED_SYNC: usize = 3;
const SYNC: usize = 4;
const LINE_SLOTS: usize = SLOTS_PER_LINE as usize;

type Aperture = [u8; LINE_SLOTS];

// Aperture edges are all even, so both clocks in a slot use the same entry.
static APERTURES: [[[Aperture; 4]; 2]; 5] = {
    let mut tables = [[[[0; LINE_SLOTS]; 4]; 2]; 5];
    let mut kind = 0;
    while kind < tables.len() {
        let mut high = 0;
        while high < 2 {
            let blank = if high == 0 { 2 } else { 3 };
            let mut width = 0;
            while width < 4 {
                let (left, right) = [(0, 0), (32, 96), (24, 104), (22, 111)][width];
                let mut cycle = 0;
                while cycle < LINE_SLOTS {
                    let within_aperture = cycle >= left && cycle < right;
                    tables[kind][high][width][cycle] = match kind {
                        SYNC => 1,
                        EXTENDED_SYNC if !within_aperture => 1,
                        EXTENDED | EXTENDED_SYNC if within_aperture => 4,
                        VISIBLE if cycle >= 17 && cycle < 111 => {
                            if within_aperture {
                                PIXEL
                            } else {
                                0
                            }
                        }
                        _ => blank,
                    };
                    cycle += 1;
                }
                width += 1;
            }
            high += 1;
        }
        kind += 1;
    }
    tables
};

pub(super) struct Scanline {
    shifter: &'static ShiftMode,
    aperture: &'static Aperture,
    // Code to use for a scrolled zero pixel, or None without fine scroll.
    scroll_zero: Option<u8>,
}

impl Scanline {
    pub(super) fn new(s: &AnticState, sync: bool) -> Self {
        let mode = s.mode();
        let high = hires(mode);
        let width = usize::from(s.dmactl & 3);
        let visible = s.beam().visible();
        let extended = !visible && s.pixels.hires_blank && width != 0;
        let kind = match (visible, extended, sync) {
            (_, true, true) => EXTENDED_SYNC,
            (_, _, true) => SYNC,
            (_, true, false) => EXTENDED,
            (true, _, false) => VISIBLE,
            _ => BLANK,
        };
        Self {
            shifter: &SHIFT_MODES[usize::from(mode)],
            aperture: &APERTURES[kind][usize::from(high || s.pixels.hires_blank)][width],
            scroll_zero: (s.ir & 0x10 != 0 && s.hscroll & 1 != 0).then_some(if high {
                4
            } else {
                0
            }),
        }
    }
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
        let entry = &mut self.pending[usize::from(cycle % 5)];
        if *entry == Reload::EMPTY {
            return;
        }
        let reload = core::mem::replace(entry, Reload::EMPTY);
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

    #[inline]
    fn shift(&mut self, mode: &ShiftMode) -> u8 {
        let bits = mode.bits;
        if bits == 0 {
            return 0;
        }
        if self.repeat != 0 {
            self.repeat -= 1;
            return self.held;
        }
        let value = if self.remaining == 0 {
            0
        } else {
            // Only mode 8 sets bit 1 of the delay. A fast reload halves it.
            self.repeat = mode.delay & !(u8::from(self.fast_mode8) << 1);
            usize::from(self.shift >> (8 - bits))
        };
        self.shift <<= bits;
        self.remaining = self.remaining.saturating_sub(bits);
        self.held = mode.codes[value] + (self.palette & mode.palette_masks[value]);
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
    pub(super) fn update_video(&mut self) {
        self.video = Scanline::new(&self.s, self.timing.sync_lines.contains(&self.s.line));
    }

    #[inline]
    pub(super) fn an_pair(&mut self) -> [u8; 2] {
        let s = &mut self.s;
        let high = hires(s.mode());
        let p = &mut s.pixels;
        p.reload(s.cycle, &s.buffer);
        let raw = if high && p.repeat == 0 && p.remaining > 2 {
            // Both shifts see data. Each takes two bits, with no palette
            // contribution or repeat, and only the odd result stays held.
            let pair = [4 | (p.shift >> 6), 4 | ((p.shift >> 4) & 3)];
            p.shift <<= 4;
            p.remaining = p.remaining.saturating_sub(4);
            p.held = pair[1];
            pair
        } else if self.video.shifter.bits == 0 {
            [0; 2]
        } else {
            [p.shift(self.video.shifter), p.shift(self.video.shifter)]
        };
        let previous = core::mem::replace(&mut p.prior, raw[1]);
        let output = self.video.aperture[usize::from(s.cycle)];
        if output != PIXEL {
            return [output; 2];
        }
        match self.video.scroll_zero {
            Some(zero) => [previous, raw[0]].map(|code| if code == 0 { zero } else { code }),
            None => raw,
        }
    }

    #[inline]
    pub(super) fn an(&mut self, odd: bool) -> u8 {
        let s = &mut self.s;
        if !odd {
            s.pixels.reload(s.cycle, &s.buffer);
        }
        // The shifter and previous-code latch advance even when video is blank.
        let raw = s.pixels.shift(self.video.shifter);
        let previous = core::mem::replace(&mut s.pixels.prior, raw);
        let output = self.video.aperture[usize::from(s.cycle)];
        if output != PIXEL {
            return output;
        }
        match self.video.scroll_zero {
            Some(zero) if previous == 0 => zero,
            Some(_) => previous,
            None => raw,
        }
    }
}

#[cfg(test)]
#[path = "video_reference.rs"]
mod reference;
