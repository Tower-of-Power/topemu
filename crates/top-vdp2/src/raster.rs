// SPDX-License-Identifier: MPL-2.0
//! Raster timing: the dot and line counters, the blanking phases, the field
//! flag and the counter registers. The rules and their sources are in the
//! crate header, quirks 6 to 9.

use super::{
    FIELD_LINES_NTSC, FIELD_LINES_PAL, Interlace, LINE_DOTS_320, LINE_DOTS_352, Registers, Vdp2,
    Vdp2State, reg, tvstat,
};

/// Dot at which horizontal sync starts in the 320-dot modes.
pub const SYNC_DOT_320: u32 = 347;
/// Dot at which horizontal sync starts in the 352-dot modes.
pub const SYNC_DOT_352: u32 = 375;

/// Horizontal phase: the active area.
const H_ACTIVE: u8 = 0;
/// Horizontal phase: the right border, before sync.
const H_BORDER: u8 = 1;
/// Horizontal phase: sync, back porch and left border.
pub(super) const H_SYNC: u8 = 2;

/// An edge of the raster. The board turns the edges into its interrupt
/// inputs and draws a line at [`Edge::LineStart`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Edge {
    /// Dot 0 of a line. The registers of the line are read here.
    LineStart,
    /// The end of the active dots: HBLANK rises.
    HBlankStart,
    /// The start of horizontal sync: the line counter steps, and VBLANK and
    /// the field flag change here.
    LineStep,
}

/// What a line of the field shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineKind {
    /// A line of the picture that the layers make up.
    Active,
    /// A line of the border inside the standard display area, or an active
    /// line with the display switched off.
    Border,
    /// A line outside the standard display area.
    Blank,
}

/// The vertical raster of one resolution: lines of the field, counted from
/// the first active line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Vertical {
    /// First line after the active area.
    pub active_end: u16,
    /// First line after the bottom border.
    pub border_end: u16,
    /// First line of vertical sync, without interlace.
    pub sync_start: u16,
    /// First line of the top border.
    pub top_border: u16,
    /// Lines of the field, without interlace.
    pub total: u16,
}

impl Registers {
    /// The vertical raster of the current resolution.
    #[must_use]
    pub const fn vertical(&self, pal: bool) -> Vertical {
        let (active_end, border_end, sync_start, top_border) = match (pal, self.height(pal)) {
            (false, 240) => (240, 240, 245, 263),
            (false, _) => (224, 232, 237, 255),
            (true, 224) => (224, 256, 259, 281),
            (true, 240) => (240, 264, 267, 289),
            (true, _) => (256, 272, 275, 297),
        };
        Vertical {
            active_end,
            border_end,
            sync_start,
            top_border,
            total: if pal {
                FIELD_LINES_PAL
            } else {
                FIELD_LINES_NTSC
            },
        }
    }

    /// Dot of the end of each horizontal phase.
    const fn horizontal(&self) -> [u32; 3] {
        if self.get(reg::TVMD) & 1 == 0 {
            [320, SYNC_DOT_320, LINE_DOTS_320]
        } else {
            [352, SYNC_DOT_352, LINE_DOTS_352]
        }
    }

    const fn interlaced(&self) -> bool {
        !matches!(self.interlace(), Interlace::None)
    }
}

impl Vdp2 {
    const fn vertical(&self) -> Vertical {
        self.state.registers.vertical(self.config.pal)
    }

    /// Dots until the next edge, in dots of the normal dot clock.
    #[must_use]
    pub fn dots_to_edge(&self) -> u32 {
        let end = self.state.registers.horizontal()[usize::from(self.state.h_phase % 3)];
        end.saturating_sub(u32::from(self.state.dot))
    }

    /// Run the raster for up to `dots` dots of the normal dot clock and stop
    /// at the next edge. `dots` keeps what is left. Returns `None` once the
    /// dots run out before an edge.
    pub fn advance(&mut self, dots: &mut u32) -> Option<Edge> {
        let to_edge = self.dots_to_edge();
        if *dots < to_edge {
            // Below one line, so the sum stays below 2^16.
            self.state.dot += low16(*dots);
            *dots = 0;
            return None;
        }
        *dots -= to_edge;
        self.state.dot += low16(to_edge);
        match self.state.h_phase {
            H_ACTIVE => {
                self.state.h_phase = H_BORDER;
                Some(Edge::HBlankStart)
            }
            H_BORDER => {
                self.state.h_phase = H_SYNC;
                let vertical = self.vertical();
                Self::step_line(&mut self.state, vertical);
                Some(Edge::LineStep)
            }
            _ => {
                self.state.h_phase = H_ACTIVE;
                self.state.dot = 0;
                if self.line_kind() == LineKind::Active {
                    self.latch_line();
                }
                Some(Edge::LineStart)
            }
        }
    }

    fn step_line(s: &mut Vdp2State, vertical: Vertical) {
        let interlaced = s.registers.interlaced();
        s.line += 1;
        if !s.past_active && s.line >= vertical.active_end {
            s.past_active = true;
            s.blank = true;
        }
        if s.past_active && !s.in_sync && s.line >= vertical.sync_start - u16::from(interlaced) {
            s.in_sync = true;
            if interlaced {
                s.odd_field = !s.odd_field;
                // The odd field is one line shorter.
                s.line += u16::from(s.odd_field);
            } else {
                s.odd_field = true;
            }
        }
        if s.line >= vertical.total {
            s.line = 0;
            s.past_active = false;
            s.in_sync = false;
            s.blank = !s.registers.display();
        }
    }

    /// Normal dots to the next two V-blank-in edges with unchanged registers
    /// (ADR-0005 §2.1). At an exclusive cut the first can still be pending at
    /// the cut itself. Use the same line step as the live counters, including
    /// the skipped count of an interlaced field.
    #[must_use]
    pub fn vblank_in_dots(&self) -> [u32; 2] {
        let mut state = self.state;
        let vertical = self.vertical();
        let [_, sync, width] = state.registers.horizontal();
        let dot = u32::from(state.dot);
        let mut next = if state.h_phase == H_SYNC {
            width.saturating_sub(dot) + sync
        } else {
            sync.saturating_sub(dot)
        };
        core::array::from_fn(|_| {
            loop {
                let active = !state.past_active;
                Self::step_line(&mut state, vertical);
                let at = next;
                next += width;
                if active && state.past_active {
                    break at;
                }
            }
        })
    }

    /// Normal dots since horizontal sync began, while still in that phase
    /// and assuming unchanged horizontal timing. Whether this sync raised
    /// V-blank is a separate question, independent of the current height.
    #[must_use]
    pub const fn horizontal_sync_age(&self) -> Option<u32> {
        let s = &self.state;
        if s.h_phase == H_SYNC {
            (s.dot as u32).checked_sub(s.registers.horizontal()[1])
        } else {
            None
        }
    }

    /// What the current line shows.
    #[must_use]
    pub fn line_kind(&self) -> LineKind {
        let vertical = self.vertical();
        let s = &self.state;
        if !s.past_active {
            if s.blank {
                LineKind::Border
            } else {
                LineKind::Active
            }
        } else if s.line < vertical.border_end || s.line >= vertical.top_border {
            LineKind::Border
        } else {
            LineKind::Blank
        }
    }

    /// The horizontal blanking output, to the SCU and VDP1.
    #[must_use]
    pub const fn hblank(&self) -> bool {
        self.state.h_phase != H_ACTIVE
    }

    /// The vertical blanking output, to the SCU, the SMPC and VDP1. It falls
    /// one line before the first active line and does not follow DISP, unlike
    /// the VBLANK flag of TVSTAT.
    #[must_use]
    pub fn vblank_out(&self) -> bool {
        self.state.past_active && self.state.line + 1 < self.vertical().total
    }

    /// The field being scanned shows the lower row of each line pair: the
    /// even field of a double-density interlaced picture.
    #[must_use]
    pub fn lower_rows(&self) -> bool {
        self.state.registers.interlace() == Interlace::DoubleDensity && !self.state.odd_field
    }

    /// TVSTAT as the bus reads it now.
    #[must_use]
    pub const fn tvstat(&self) -> u16 {
        let s = &self.state;
        let mut value = s.latch_flags & (tvstat::EXLTFG | tvstat::EXSYFG);
        if s.blank {
            value |= tvstat::VBLANK;
        }
        if self.hblank() {
            value |= tvstat::HBLANK;
        }
        if s.odd_field {
            value |= tvstat::ODD;
        }
        if self.config.pal {
            value |= tvstat::PAL;
        }
        value
    }

    /// Copy the counters into HCNT and VCNT in the format of the screen mode.
    pub(crate) fn latch_counters(&mut self) {
        let vertical = self.vertical();
        let line_dots = low16(self.state.registers.line_dots());
        let registers = self.state.registers;
        let s = &mut self.state;
        // Both counters run up to 1FFh at the end of the raster, so the
        // sync part of the line and of the field reads as negative numbers.
        let dot = if s.h_phase == H_SYNC {
            s.dot + 0x200 - line_dots
        } else {
            s.dot
        };
        let line = if s.in_sync {
            s.line + 0x200 - vertical.total
        } else {
            s.line
        };
        s.hcnt = if registers.exclusive_monitor() {
            dot & 0x1FF
        } else {
            (dot << 1) & 0x3FF
        };
        s.vcnt = if registers.interlace() == Interlace::DoubleDensity {
            (line << 1 | u16::from(!s.odd_field)) & 0x3FF
        } else {
            line & 0x3FF
        };
    }

    /// The external latch input (the light gun). It copies the counters and
    /// sets EXLTFG when EXTEN bit 9 enables it.
    pub fn external_latch(&mut self) {
        if self.state.registers.get(reg::EXTEN) & 0x200 != 0 {
            self.latch_counters();
            self.state.latch_flags |= tvstat::EXLTFG;
        }
    }
}

/// The low half of a dot count, which is always below one line.
const fn low16(value: u32) -> u16 {
    let [_, _, high, low] = value.to_be_bytes();
    u16::from_be_bytes([high, low])
}
