// SPDX-License-Identifier: MPL-2.0
//! Raster counters, field geometry and beam-latch coordinates (spec §§1, 8).

use top_state::pod_struct;

/// Board-selected PPU silicon revisions and video standard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PpuProfile {
    pub pal: bool,
    pub ppu1_version: u8,
    pub ppu2_version: u8,
}

impl Default for PpuProfile {
    fn default() -> Self {
        Self::ntsc_baseline()
    }
}

impl PpuProfile {
    /// Discrete NTSC baseline (`5C77-01` / `5C78-03`).
    #[must_use]
    pub const fn ntsc_baseline() -> Self {
        Self {
            pal: false,
            ppu1_version: 1,
            ppu2_version: 3,
        }
    }

    /// Discrete PAL baseline (`5C77-01` / `5C78-03`).
    #[must_use]
    pub const fn pal_baseline() -> Self {
        Self {
            pal: true,
            ppu1_version: 1,
            ppu2_version: 3,
        }
    }
}

/// Master-clock raster position, field parity, overscan/interlace latches,
/// and H/V counter latch coordinates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent hardware latches.
pub struct Raster {
    pub h: u16,
    pub v: u16,
    pub field: bool,
    pub frame: u64,
    pub display_end: u16,
    pub interlace: bool,
    pub setini: u8,
    pub short_line: bool,
    pub h_latch: u16,
    pub v_latch: u16,
    pub h_high: bool,
    pub v_high: bool,
    pub latched: bool,
}

pod_struct!(Raster {
    1 => h: u16,
    2 => v: u16,
    3 => field: bool,
    4 => display_end: u16,
    5 => interlace: bool,
    6 => setini: u8,
    7 => short_line: bool,
    8 => h_latch: u16,
    9 => v_latch: u16,
    10 => h_high: bool,
    11 => v_high: bool,
    12 => latched: bool,
    13 => frame: u64,
});

impl Raster {
    /// Cold power-on raster state at `V=0, H=0`, Field 0, 224 visible lines.
    #[must_use]
    pub fn cold() -> Self {
        Self {
            // The beam starts at the top left of field 0.
            h: 0,
            v: 0,
            field: false,
            frame: 0,
            // SETINI starts clear: 224 visible lines, no interlace.
            display_end: 225,
            interlace: false,
            setini: 0,
            short_line: false,
            // No H/V latch has happened, and both read phases are low.
            h_latch: 0,
            v_latch: 0,
            h_high: false,
            v_high: false,
            latched: false,
        }
    }

    /// Warm reset preserves `SETINI` and the monotonic frame counter.
    pub fn reset(&mut self) {
        *self = Self {
            setini: self.setini,
            frame: self.frame,
            ..Self::cold()
        };
    }

    /// Total scanlines in the current field (spec §1).
    #[must_use]
    pub const fn lines(self, pal: bool) -> u16 {
        let base = if pal { 312 } else { 262 };
        let extra = if self.interlace && !self.field { 1 } else { 0 };
        base + extra
    }

    /// Total master clocks in the current scanline (spec §1).
    #[must_use]
    pub const fn line_clocks(self, pal: bool) -> u16 {
        if self.short_line {
            1360
        } else if pal && self.interlace && self.field && self.v == 311 {
            1368
        } else {
            1364
        }
    }

    /// Validate all scalar invariants for savestate loading.
    #[must_use]
    pub const fn valid(self, pal: bool) -> bool {
        self.h < self.line_clocks(pal)
            && self.v < self.lines(pal)
            && (self.display_end == 225 || self.display_end == 240)
            && self.h_latch <= 340
            && self.v_latch <= 312
            && (!self.short_line || (!pal && self.field && self.v == 240))
    }

    /// Advance the beam by one master clock (spec §1, ADR-0028 §5).
    pub fn advance(&mut self, pal: bool) {
        self.h += 1;
        if self.h == self.line_clocks(pal) {
            self.h = 0;
            self.short_line = false;
            if self.v == 0 {
                self.interlace = self.setini & 1 != 0;
                self.display_end = if self.setini & 4 != 0 { 240 } else { 225 };
            }
            self.v += 1;
            if self.v == self.lines(pal) {
                self.v = 0;
                self.field = !self.field;
                self.frame = self.frame.wrapping_add(1);
            }
        }
        // NTSC non-interlace Field 1 V=240 samples live SETINI.0 at H=323.
        if self.h == 1292 && !pal && self.field && self.v == 240 {
            self.short_line = self.setini & 1 == 0;
        }
    }

    /// Current counter dot `H` (`0..=339`, or `0..=340` on PAL long line).
    #[must_use]
    pub const fn dot(self) -> u16 {
        let stretch1 = if self.short_line {
            0
        } else {
            let s = self.h.saturating_sub(1295);
            if s > 2 { 2 } else { s }
        };
        let stretch2 = if self.short_line {
            0
        } else {
            let s = self.h.saturating_sub(1313);
            if s > 2 { 2 } else { s }
        };
        (self.h - stretch1 - stretch2) / 4
    }

    /// Start master clock within the scanline for counter dot `dot`.
    #[must_use]
    pub const fn dot_start_clock(dot: u16, short_line: bool) -> u16 {
        if short_line || dot <= 323 {
            dot * 4
        } else if dot <= 327 {
            dot * 4 + 2
        } else {
            dot * 4 + 4
        }
    }

    /// Returns `Some(dot)` when `self.h` is the exact start master clock of `dot`.
    #[must_use]
    pub const fn dot_at_start(self) -> Option<u16> {
        if self.short_line || self.h <= 1292 {
            if self.h.trailing_zeros() >= 2 {
                Some(self.h / 4)
            } else {
                None
            }
        } else if self.h < 1298 {
            None
        } else if self.h <= 1310 {
            if (self.h - 2).trailing_zeros() >= 2 {
                Some((self.h - 2) / 4)
            } else {
                None
            }
        } else if self.h < 1316 {
            None
        } else if self.h.trailing_zeros() >= 2 {
            Some((self.h - 4) / 4)
        } else {
            None
        }
    }

    /// Latch the current counter dot `H` and scanline `V` (spec §8).
    pub fn latch(&mut self) {
        self.h_latch = self.dot();
        self.v_latch = self.v;
        self.latched = true;
    }

    /// Whether the current scanline emits visible pixels (`V=1..display_end`).
    #[must_use]
    pub const fn is_visible_line(self) -> bool {
        self.v >= 1 && self.v < self.display_end
    }

    /// Whether the beam is in vertical blanking (`V >= display_end`).
    #[must_use]
    pub const fn in_vblank(self) -> bool {
        self.v >= self.display_end
    }

    /// Whether OBJ interlace (`SETINI.1`) is enabled.
    #[must_use]
    pub const fn obj_interlace(self) -> bool {
        self.setini & 0x02 != 0
    }

    /// Whether live screen interlace (`SETINI.0`) is enabled.
    #[must_use]
    pub const fn screen_interlace(self) -> bool {
        self.setini & 0x01 != 0
    }

    /// Whether 239-line overscan is latched for the active field (`SETINI.2`).
    #[must_use]
    pub const fn overscan(self) -> bool {
        self.display_end == 240
    }

    /// Whether pseudo-hires (`SETINI.3`) is enabled.
    #[must_use]
    pub const fn pseudo_hires(self) -> bool {
        self.setini & 0x08 != 0
    }

    /// Whether Mode 7 EXTBG (`SETINI.6`) is enabled.
    #[must_use]
    pub const fn extbg(self) -> bool {
        self.setini & 0x40 != 0
    }

    /// Whether the active dot emits sub/main 512-sample pairs (Modes 5/6 or pseudo-hires).
    #[must_use]
    pub const fn is_hires_output(self, bg_mode: u8) -> bool {
        bg_mode == 5 || bg_mode == 6 || self.pseudo_hires()
    }
}
