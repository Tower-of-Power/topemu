// SPDX-License-Identifier: MPL-2.0
//! Counters and CPU-facing latches from the merged PPU and system specs.

use super::sys::Board;
use top_state::pod_struct;

#[derive(Clone, Copy, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub(super) struct Raster {
    pub(super) h: u16,
    pub(super) v: u16,
    pub(super) field: bool,
    pub(super) frame: u64,
    pub(super) display_end: u16,
    interlace: bool,
    setini: u8,
    short_line: bool,
    h_latch: u16,
    v_latch: u16,
    h_high: bool,
    v_high: bool,
    latched: bool,
    mdr: u8,
}

pod_struct!(Raster {
    1 => h: u16, 2 => v: u16, 3 => field: bool, 4 => display_end: u16,
    5 => interlace: bool, 6 => setini: u8, 7 => short_line: bool,
    8 => h_latch: u16, 9 => v_latch: u16, 10 => h_high: bool, 11 => v_high: bool,
    12 => latched: bool, 13 => mdr: u8, 14 => frame: u64,
});

impl Raster {
    pub(super) fn cold() -> Self {
        Self {
            display_end: 225,
            ..Self::default()
        }
    }

    pub(super) fn reset(&mut self) {
        *self = Self {
            setini: self.setini,
            frame: self.frame,
            ..Self::cold()
        };
    }

    fn lines(self, board: Board) -> u16 {
        let base = if board.pal() { 312 } else { 262 };
        base + u16::from(self.interlace && !self.field)
    }

    fn line_clocks(self, board: Board) -> u16 {
        if self.short_line {
            1360
        } else if board.pal() && self.interlace && self.field && self.v == 311 {
            1368
        } else {
            1364
        }
    }

    pub(super) fn valid(self, board: Board) -> bool {
        self.h < self.line_clocks(board)
            && self.v < self.lines(board)
            && matches!(self.display_end, 225 | 240)
            && self.h_latch <= 340
            && self.v_latch <= 312
            && (!self.short_line || !board.pal() && self.field && self.v == 240)
    }

    pub(super) fn advance(&mut self, board: Board) {
        self.h += 1;
        if self.h == self.line_clocks(board) {
            self.h = 0;
            self.short_line = false;
            if self.v == 0 {
                self.interlace = self.setini & 1 != 0;
                self.display_end = if self.setini & 4 != 0 { 240 } else { 225 };
            }
            self.v += 1;
            if self.v == self.lines(board) {
                self.v = 0;
                self.field = !self.field;
                self.frame = self.frame.wrapping_add(1);
            }
        }
        // The NTSC short-line predicate samples live SETINI at H=323.
        if self.h == 1292 && !board.pal() && self.field && self.v == 240 {
            self.short_line = self.setini & 1 == 0;
        }
    }

    pub(super) fn dot(self) -> u16 {
        let stretch1 = if !self.short_line {
            self.h.saturating_sub(1295).min(2)
        } else {
            0
        };
        let stretch2 = if !self.short_line {
            self.h.saturating_sub(1313).min(2)
        } else {
            0
        };
        (self.h - stretch1 - stretch2) / 4
    }

    pub(super) fn latch(&mut self) {
        self.h_latch = self.dot();
        self.v_latch = self.v;
        self.latched = true;
    }

    pub(super) fn peek(self, board: Board, address: u16, mdr: u8) -> u8 {
        match address {
            0x213c => counter_byte(self.h_latch, self.h_high, self.mdr),
            0x213d => counter_byte(self.v_latch, self.v_high, self.mdr),
            0x213e => 1,
            0x213f => {
                (u8::from(self.field) << 7)
                    | (u8::from(self.latched) << 6)
                    | (self.mdr & 0x20)
                    | (u8::from(board.pal()) << 4)
                    | board.ppu2_version()
            }
            _ => mdr,
        }
    }

    pub(super) fn read(&mut self, board: Board, address: u16, mdr: u8, latch_enabled: bool) -> u8 {
        let value = self.peek(board, address, mdr);
        match address {
            0x2137 if latch_enabled => self.latch(),
            0x213c => self.h_high = !self.h_high,
            0x213d => self.v_high = !self.v_high,
            0x213f => {
                self.h_high = false;
                self.v_high = false;
                if latch_enabled {
                    self.latched = false;
                }
            }
            _ => {}
        }
        if matches!(address, 0x213c | 0x213d | 0x213f) {
            self.mdr = value;
        }
        value
    }

    pub(super) fn write(&mut self, address: u16, value: u8) {
        if address == 0x2133 {
            self.setini = value;
        }
    }
}

fn counter_byte(counter: u16, high: bool, mdr: u8) -> u8 {
    let [lo, hi] = counter.to_le_bytes();
    if high { (mdr & 0xfe) | hi } else { lo }
}
