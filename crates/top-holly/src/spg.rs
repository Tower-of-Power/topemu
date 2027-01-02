// SPDX-License-Identifier: MPL-2.0
//! # Holly sync pulse generator: raster position and blanking interrupts
//!
//! ## Overview
//!
//! The generator counts pixel clocks along a line and lines along a field,
//! from the `SPG` registers of the CORE block. It raises the `VBlank`-in,
//! `VBlank`-out and `HBlank` interrupts, supplies `SPG_STATUS` and captures
//! the beam position in `SPG_TRIGGER_POS` on a light sensor pulse. (official
//! \[1] §8.4.2, confidence high for the registers)
//!
//! [`Spg::advance`] moves the counters by a number of pixel clocks. The
//! owner derives that clock: 27 MHz with `FB_R_CTRL` bit 23 set (VGA), half
//! of it otherwise. [`Spg::clocks_to_event`] says how far the owner can go
//! before the next interrupt can be due.
//!
//! ## Register map
//!
//! The generator reads `SPG_LOAD`, `SPG_CONTROL`, `SPG_HBLANK`, `SPG_VBLANK`,
//! `SPG_WIDTH`, `SPG_HBLANK_INT` and `SPG_VBLANK_INT`. It supplies two
//! read-only CORE registers (official \[1] §8.4.2, \[4]).
//!
//! | Address | Register | Contents |
//! |---|---|---|
//! | `005F80C4` | `SPG_TRIGGER_POS` | Latched clock 9:0 and line 25:16 |
//! | `005F810C` | `SPG_STATUS` | Live line 9:0, field 10, blank 11, sync 13:12 |
//!
//! ## Behaviour and quirks
//!
//! 1. A line has `SPG_LOAD` low field plus one clocks. (official \[1],
//!    confidence high)
//! 2. Without interlace a field has `SPG_LOAD` high field plus one lines.
//!    With `SPG_CONTROL` bit 4 set that number is the lines of a frame of
//!    two fields: 525 for NTSC, 625 for PAL. (single-source \[2], confidence
//!    medium)
//! 3. In an interlaced mode the `SPG_VBLANK` positions count frame lines
//!    (516 and 36 of 525), while `SPG_VBLANK_INT` counts the lines of a
//!    field (260 and 21). (inferred from the mode table of \[2], confidence
//!    medium)
//! 4. A field of an odd frame length has a half line on hardware. This model
//!    gives field 1 the extra whole line (263 and 262), so the frame length
//!    is exact and each field is off by half a line. (U-5229)
//! 5. The `VBlank` interrupts are raised at the first clock of their line,
//!    the `HBlank` interrupt at the clock in `SPG_HBLANK_INT` bits 25:16.
//!    A position beyond the line or the field never matches. (the clock
//!    of the `VBlank` interrupts is U-5229)
//! 6. `HBlank` mode 1 with compare value 0 has no documented meaning. This
//!    model raises nothing then, and nothing in the reserved mode 3.
//!    (U-5229)
//! 7. Register writes act at once. A counter that is already past a new,
//!    shorter end wraps at the next clock. (provisional, U-5229)
//! 8. Bits 12 and 13 of `SPG_STATUS` are the sync states. They are given as
//!    active high, whatever polarity the pins have; horizontal sync starts
//!    at clock 0, vertical sync at line 0. (provisional, U-5229)
//! 9. Maple pattern 2 selects a port for light sensing. A sensor pulse
//!    from that port captures both raster counters together. The position
//!    stays in the CORE register while the beam moves. Pattern 4 releases
//!    the line. (official \[1] §§5.1.1, 8.4.2, corroborated by \[3] for
//!    capture, high confidence)
//! 10. The vertical counter here is the line within the field, as in
//!     `SPG_STATUS`. The two ten-bit fields carry no field flag. (inferred
//!     from \[1] §8.4.2, medium confidence, quirk 4)
//! 11. Each pulse delivered to the latch replaces the previous position.
//!     Whether the hardware accepts multiple pulses during one grant is
//!     unverified. (model choice, low confidence)
//!
//! ## Known unknowns
//!
//! - U-5220 covers the initial value of `SPG_TRIGGER_POS`.
//! - U-5229 covers raster timing, including the half line in interlace.
//! - U-5271 covers the timing of the Maple patterns.
//!
//! External sync lock (`SPG_CONTROL` bit 3) is not implemented because
//! the console does not wire it.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    2 September 1999, §5.1.1 (Maple commands), §8.4.2 (CORE registers).
//! 2. `KallistiOS`, `kernel/arch/dreamcast/hardware/video.c`,
//!    <https://github.com/KallistiOS/KallistiOS>: register values of the
//!    NTSC, PAL and VGA modes.
//! 3. Marcus Comstedt, *Dreamcast Programming*, "Maple Bus",
//!    <https://mc.pp.se/dc/maplebus.html>, HTML lines 873–878.
//! 4. Register and port specifications in this repository at
//!    `bf6da4c0972b541a8ea79e29fad41396896ea74d`,
//!    `crates/top-holly/src/core_regs.rs:32–36,603–614`,
//!    `crates/top-holly/src/maple.rs:52–61,309–313`.

use top_state::Pod;

use crate::core_regs::{
    CoreRegs, HblankIntMode, SPG_CONTROL, SPG_HBLANK, SPG_HBLANK_INT, SPG_LOAD, SPG_TRIGGER_POS,
    SPG_VBLANK, SPG_VBLANK_INT, SPG_WIDTH, SpgControl, SpgHblankInt, SpgPair, SpgWidth,
};
use crate::sb::{Interrupts, normal};

/// Raster position. Both counters start at the first clock of line 0 of
/// field 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Spg {
    /// Pixel clock within the line.
    #[id(1)]
    #[range(0..1024)]
    clock: u32,
    /// Line within the field.
    #[id(2)]
    #[range(0..1024)]
    line: u32,
    /// The current field is field 2.
    #[id(3)]
    field2: bool,
}

impl Spg {
    /// The value before anything has happened.
    const fn start() -> Self {
        Self {
            clock: 0,
            line: 0,
            field2: false,
        }
    }
}

impl Default for Spg {
    fn default() -> Self {
        Self::start()
    }
}

/// Lines of the current field (quirks 2 and 4).
fn field_lines(regs: &CoreRegs, field2: bool) -> u32 {
    let lines = SpgPair(regs.read(SPG_LOAD)).high() + 1;
    if !SpgControl(regs.read(SPG_CONTROL)).interlace() {
        lines
    } else if field2 {
        (lines / 2).max(1)
    } else {
        lines.div_ceil(2)
    }
}

/// Pixel clocks of a line (quirk 1).
#[must_use]
pub fn line_clocks(regs: &CoreRegs) -> u32 {
    SpgPair(regs.read(SPG_LOAD)).low() + 1
}

/// True when `position` is in the window that starts at `start` and ends
/// before `end`, and may wrap.
const fn in_window(position: u32, start: u32, end: u32) -> bool {
    if start <= end {
        start <= position && position < end
    } else {
        position >= start || position < end
    }
}

impl Spg {
    /// The position at `clock` of `line`.
    #[must_use]
    pub const fn at(field2: bool, line: u32, clock: u32) -> Self {
        Self {
            clock,
            line,
            field2,
        }
    }

    /// Pixel clock within the line.
    #[must_use]
    pub const fn clock(&self) -> u32 {
        self.clock
    }

    /// Line within the field.
    #[must_use]
    pub const fn line(&self) -> u32 {
        self.line
    }

    /// True while field 2 of an interlaced frame is output.
    #[must_use]
    pub const fn field2(&self) -> bool {
        self.field2
    }

    /// Moves the raster by `clocks` pixel clocks and raises the interrupts
    /// it passes.
    pub fn advance(&mut self, regs: &CoreRegs, irq: &mut Interrupts, mut clocks: u32) {
        let length = line_clocks(regs);
        let position = SpgHblankInt(regs.read(SPG_HBLANK_INT)).position();
        while clocks > 0 {
            // At least one clock, also when the line became shorter.
            let to_end = length.saturating_sub(self.clock).max(1);
            if clocks < to_end {
                let from = self.clock;
                self.clock += clocks;
                if from < position && position <= self.clock {
                    self.hblank(regs, irq);
                }
                return;
            }
            clocks -= to_end;
            if self.clock < position && position < length {
                self.hblank(regs, irq);
            }
            self.next_line(regs, irq);
            if position == 0 {
                self.hblank(regs, irq);
            }
        }
    }

    fn next_line(&mut self, regs: &CoreRegs, irq: &mut Interrupts) {
        self.clock = 0;
        self.line += 1;
        if self.line >= field_lines(regs, self.field2) {
            self.line = 0;
            let interlace = SpgControl(regs.read(SPG_CONTROL)).interlace();
            self.field2 = interlace && !self.field2;
        }
        let compare = SpgPair(regs.read(SPG_VBLANK_INT));
        if self.line == compare.low() {
            irq.raise_normal(normal::VBLANK_IN);
        }
        if self.line == compare.high() {
            irq.raise_normal(normal::VBLANK_OUT);
        }
    }

    fn hblank(&self, regs: &CoreRegs, irq: &mut Interrupts) {
        let control = SpgHblankInt(regs.read(SPG_HBLANK_INT));
        let compare = control.line_compare();
        let due = match control.mode() {
            HblankIntMode::AtLine => self.line == compare,
            HblankIntMode::EveryNthLine => compare != 0 && self.line % compare == 0,
            HblankIntMode::EveryLine => true,
            HblankIntMode::Reserved => false,
        };
        if due {
            irq.raise_normal(normal::HBLANK_IN);
        }
    }

    /// Clocks until the next point where an interrupt can be raised: the
    /// `HBlank` position of this line or the start of the next line. Never
    /// zero.
    #[must_use]
    pub fn clocks_to_event(&self, regs: &CoreRegs) -> u32 {
        let length = line_clocks(regs);
        let position = SpgHblankInt(regs.read(SPG_HBLANK_INT)).position();
        let end = length.saturating_sub(self.clock).max(1);
        if self.clock < position && position < length {
            position - self.clock
        } else {
            end
        }
    }

    /// Moves the raster by `clocks` pixel clocks, when it stays before the next
    /// point where an interrupt can be raised. Returns false otherwise, with
    /// nothing done.
    pub fn advance_before_event(&mut self, regs: &CoreRegs, clocks: u32) -> bool {
        if clocks >= self.clocks_to_event(regs) {
            return false;
        }
        let mut raised = Interrupts::default();
        self.advance(regs, &mut raised, clocks);
        debug_assert_eq!(raised, Interrupts::default(), "before the next event");
        true
    }

    /// Clocks until the next field starts. Never zero.
    #[must_use]
    pub fn clocks_to_field(&self, regs: &CoreRegs) -> u32 {
        let length = line_clocks(regs);
        let lines = field_lines(regs, self.field2);
        let left = lines.saturating_sub(self.line).max(1);
        length.saturating_sub(self.clock).max(1) + (left - 1) * length
    }

    /// True during horizontal or vertical blanking (quirk 3).
    #[must_use]
    pub fn blank(&self, regs: &CoreRegs) -> bool {
        let horizontal = SpgPair(regs.read(SPG_HBLANK));
        let vertical = SpgPair(regs.read(SPG_VBLANK));
        let frame_line = if SpgControl(regs.read(SPG_CONTROL)).interlace() {
            2 * self.line + u32::from(self.field2)
        } else {
            self.line
        };
        in_window(self.clock, horizontal.low(), horizontal.high())
            || in_window(frame_line, vertical.low(), vertical.high())
    }

    /// Captures the raster on a light sensor pulse (quirks 9 and 10).
    pub fn latch_trigger(&self, regs: &mut CoreRegs) {
        let position = ((self.line & 0x3FF) << 16) | (self.clock & 0x3FF);
        regs.set_status(SPG_TRIGGER_POS, position);
    }

    /// The value of `SPG_STATUS`.
    #[must_use]
    pub fn status(&self, regs: &CoreRegs) -> u32 {
        let control = SpgControl(regs.read(SPG_CONTROL));
        let width = SpgWidth(regs.read(SPG_WIDTH));
        let field2 = self.field2 || control.force_field2();
        let hsync = self.clock <= width.hsync();
        let vsync = self.line < width.vsync();
        (self.line & 0x3FF)
            | (u32::from(field2) << 10)
            | (u32::from(self.blank(regs)) << 11)
            | (u32::from(hsync) << 12)
            | (u32::from(vsync) << 13)
    }
}
