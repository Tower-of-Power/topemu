// SPDX-License-Identifier: MPL-2.0
//! Sega Graphic Board (GB-800) — pen tablet interface of the SG-1000 drawing cartridge.
//!
//! # Used in
//!
//! SG-1000, SG-1000 II and SC-3000 with the drawing cartridge sold together
//! with the board in 1985. The cartridge holds the drawing program and the
//! interface to the board. The board's cable ends in the cartridge, so no
//! controller port is involved and a pad stays usable beside it \[1]
//! (single-source).
//!
//! # Overview
//!
//! The board is a pressure-sensitive window read with a plastic pen. The
//! cartridge answers at three places of the Z80 address space outside its
//! 8 KiB program: one write selects an axis, one read gives the pen and
//! conversion status, one read gives the position on the selected axis \[1].
//! The program selects an axis, waits for the conversion and reads one
//! coordinate at a time.
//!
//! This module models the three registers and the pen. It holds no clock:
//! the caller passes the time of each access in its own ticks. The cartridge
//! board that decodes these registers and the host input that moves the pen
//! are separate work.
//!
//! # Register / port map
//!
//! ```text
//! Address   Access  Bits  Meaning
//! $6000     W       0     Axis select
//! $8000     R       0     Pen pressure, active low (0 while the pen presses)
//!                   7     Conversion in progress
//! $A000     R       7-0   Position on the selected axis, 0 with the pen away
//! $A000     W       -     Effect not documented
//! ```
//!
//! All rows are \[1] "Technical facts" (single-source; the author obtained
//! them by studying the program and says they may be wrong).
//!
//! # Behaviour and quirks
//!
//! 1. **Decoding.** \[1] gives one address per register and adds that each is
//!    likely a whole range. Project policy decodes by 8 KiB block: writes in
//!    `$6000–$7FFF` select the axis, reads in `$8000–$9FFF` give the status and
//!    reads in `$A000–$BFFF` give the data ([`Register::decode`]). Reads of
//!    the select block and writes to the other two do nothing here
//!    (single-source for the three addresses, project policy for the ranges).
//! 2. **Axis select.** Only bit 0 is documented \[1], not its polarity. 1 is
//!    horizontal and 0 is vertical, as in two emulators, although their
//!    comments say the opposite \[2]\[3] (consensus, `U-0556`;
//!    [`Axis::from_select`]).
//! 3. **Pen away.** The data register reads zero while the pen is not on the
//!    board \[1]. A pen on the board therefore never reads zero here: the
//!    host mapping keeps positions in 1–255 ([`Pen::at_fraction`]).
//! 4. **Pressure.** Status bit 0 is the pen pressure with reverse logic \[1]:
//!    0 while pressed. Project policy reports no pressure with the pen away.
//! 5. **Conversion.** The board does not fill the axis data immediately, and
//!    status bit 7 means data is being computed \[1]. Project policy starts a
//!    conversion at every axis-select write. Until it ends bit 7 reads 1 and
//!    the data register keeps what it showed before the write. Afterwards the
//!    register follows the pen on the selected axis. The duration is not
//!    documented: [`conversion_ticks`] is a project placeholder.
//! 6. **Other status bits.** Bits 6–1 are not documented. They read 0 here.
//! 7. **Coordinates.** Range, origin and the usable part of the window are
//!    not documented. Project policy uses the full 1–255 span with the origin
//!    at the top left, growing right and down.
//!
//! # Known unknowns
//!
//! `U-0556` to `U-0561`, in this order:
//!
//! - which axis each level of the select bit chooses (quirk 2);
//! - the conversion time, and whether a select write restarts it (quirk 5);
//! - whether the data register latches once or follows the pen (quirk 5);
//! - the coordinate range, origin and calibration (quirk 7);
//! - the undocumented status bits and the effect of data writes (quirk 6);
//! - the decoded address ranges (quirk 1).
//!
//! # References
//!
//! 1. SMS Power!, "Terebi Oekaki" article, sections on the hardware and
//!    "Technical facts", <https://www.smspower.org/Articles/TerebiOekaki>
//!    (read 2026-12-23).
//! 2. `ref: mame@01736f8a33935e622a89fa073b455311a28a3340:src/devices/bus/sega8/rom.cpp:613-627`.
//! 3. `ref: meka@4c00b68ed08f2745d5ad3eeb05f5e1f258b198be:meka/srcs/tvoekaki.cpp:67-98`.

/// The register a cartridge access reaches (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// `$6000`: write selects the axis.
    AxisSelect,
    /// `$8000`: read gives pen pressure and conversion status.
    Status,
    /// `$A000`: read gives the position on the selected axis.
    Data,
}

impl Register {
    /// Decode a Z80 address by its 8 KiB block (project policy, quirk 1).
    #[must_use]
    pub const fn decode(address: u16) -> Option<Self> {
        match address >> 13 {
            3 => Some(Self::AxisSelect),
            4 => Some(Self::Status),
            5 => Some(Self::Data),
            _ => None,
        }
    }
}

/// The axis the next conversion measures.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Axis {
    #[default]
    Horizontal,
    Vertical,
}

impl Axis {
    /// Bit 0 of a select write: 1 is horizontal (quirk 2).
    #[must_use]
    pub const fn from_select(value: u8) -> Self {
        if value & 1 == 0 {
            Self::Vertical
        } else {
            Self::Horizontal
        }
    }
}

/// The pen as the host last reported it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pen {
    /// Horizontal and vertical reading, each 1–255, or `None` with the pen
    /// away from the window.
    pub position: Option<(u8, u8)>,
    /// The tip is pushed against the window.
    pub pressed: bool,
}

impl Pen {
    /// The pen lifted away from the board.
    pub const AWAY: Self = Self {
        position: None,
        pressed: false,
    };

    /// A pen on the window at a pointer or touch position. Each coordinate is
    /// a 16-bit fraction of the window: 0 is the left or top edge and `$FFFF`
    /// the right or bottom edge (quirk 7). The result never reads zero, which
    /// the program takes as "pen away" (quirk 3).
    #[must_use]
    pub fn at_fraction(x: u16, y: u16, pressed: bool) -> Self {
        Self {
            position: Some((reading(x), reading(y))),
            pressed,
        }
    }
}

/// Scale a 16-bit fraction to the 1–255 span of one axis.
fn reading(fraction: u16) -> u8 {
    let scaled = 1 + u32::from(fraction) * 254 / 0xffff;
    u8::try_from(scaled).unwrap_or(u8::MAX)
}

/// Placeholder conversion time in the caller's ticks: one ten-thousandth of
/// a second. No source documents the real figure (quirk 5).
#[must_use]
pub const fn conversion_ticks(ticks_per_second: u64) -> u64 {
    ticks_per_second / 10_000
}

/// Status bit 0: clear while the pen presses (quirk 4).
pub const STATUS_PEN_UP: u8 = 1 << 0;
/// Status bit 7: a conversion is in progress (quirk 5).
pub const STATUS_BUSY: u8 = 1 << 7;

/// The three registers of the tablet interface and the pen they read.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GraphicBoard {
    pen: Pen,
    axis: Axis,
    /// What the data register shows while a conversion runs.
    held: u8,
    /// Time the running conversion ends. Zero at power-on: none runs.
    ready_at: u64,
}

impl GraphicBoard {
    /// The interface at power-on: horizontal axis, no conversion, pen away.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pen: Pen::AWAY,
            axis: Axis::Horizontal,
            held: 0,
            ready_at: 0,
        }
    }

    /// The pen the host last reported.
    #[must_use]
    pub const fn pen(&self) -> Pen {
        self.pen
    }

    /// The axis selected by the last write.
    #[must_use]
    pub const fn axis(&self) -> Axis {
        self.axis
    }

    /// Accept a host report of the pen.
    pub const fn set_pen(&mut self, pen: Pen) {
        self.pen = pen;
    }

    /// A write to the axis-select register at `at`. The conversion it starts
    /// takes `conversion` ticks (quirks 2 and 5).
    pub const fn select_axis(&mut self, value: u8, at: u64, conversion: u64) {
        self.held = self.data(at);
        self.axis = Axis::from_select(value);
        self.ready_at = at.saturating_add(conversion);
    }

    /// A read of the status register at `at` (quirks 4 to 6).
    #[must_use]
    pub const fn status(&self, at: u64) -> u8 {
        let pressed = self.pen.pressed && self.pen.position.is_some();
        let pen = if pressed { 0 } else { STATUS_PEN_UP };
        let busy = if at < self.ready_at { STATUS_BUSY } else { 0 };
        pen | busy
    }

    /// A read of the data register at `at` (quirks 3 and 5).
    #[must_use]
    pub const fn data(&self, at: u64) -> u8 {
        if at < self.ready_at {
            return self.held;
        }
        match (self.pen.position, self.axis) {
            (Some((x, _)), Axis::Horizontal) => x,
            (Some((_, y)), Axis::Vertical) => y,
            (None, _) => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONVERSION: u64 = 100;

    #[test]
    fn decodes_the_three_registers_by_block() {
        assert_eq!(Register::decode(0x6000), Some(Register::AxisSelect));
        assert_eq!(Register::decode(0x7fff), Some(Register::AxisSelect));
        assert_eq!(Register::decode(0x8000), Some(Register::Status));
        assert_eq!(Register::decode(0xa000), Some(Register::Data));
        assert_eq!(Register::decode(0xbfff), Some(Register::Data));
        for outside in [0x0000, 0x1fff, 0x5fff, 0xc000, 0xffff] {
            assert_eq!(Register::decode(outside), None);
        }
    }

    #[test]
    fn power_on_reads_an_idle_interface_with_the_pen_away() {
        let tablet = GraphicBoard::new();
        assert_eq!(tablet, GraphicBoard::default());
        assert_eq!(tablet.status(0), STATUS_PEN_UP);
        assert_eq!(tablet.data(0), 0);
        assert_eq!(tablet.axis(), Axis::Horizontal);
    }

    #[test]
    fn a_select_write_converts_one_axis_and_holds_the_old_reading_meanwhile() {
        let mut tablet = GraphicBoard::new();
        tablet.set_pen(Pen {
            position: Some((0x40, 0xc0)),
            pressed: true,
        });
        assert_eq!(tablet.data(10), 0x40);
        assert_eq!(tablet.status(10), 0);

        tablet.select_axis(0, 10, CONVERSION);
        assert_eq!(tablet.axis(), Axis::Vertical);
        // The horizontal reading stays until the conversion ends.
        assert_eq!(tablet.status(10), STATUS_BUSY);
        assert_eq!(tablet.data(109), 0x40);
        assert_eq!(tablet.status(109), STATUS_BUSY);
        assert_eq!(tablet.status(110), 0);
        assert_eq!(tablet.data(110), 0xc0);

        // Only bit 0 of the write selects.
        tablet.select_axis(0xff, 200, CONVERSION);
        assert_eq!(tablet.axis(), Axis::Horizontal);
        assert_eq!(tablet.data(299), 0xc0);
        assert_eq!(tablet.data(300), 0x40);
    }

    #[test]
    fn a_set_select_bit_chooses_the_horizontal_axis() {
        assert_eq!(Axis::from_select(1), Axis::Horizontal);
        assert_eq!(Axis::from_select(0), Axis::Vertical);
        // The other bits do not count.
        assert_eq!(Axis::from_select(0xfe), Axis::Vertical);
    }

    #[test]
    fn a_lifted_pen_reads_zero_and_reports_no_pressure() {
        let mut tablet = GraphicBoard::new();
        tablet.set_pen(Pen::at_fraction(0x8000, 0x8000, true));
        assert_eq!(tablet.status(0), 0);
        assert_ne!(tablet.data(0), 0);

        tablet.set_pen(Pen::AWAY);
        assert_eq!(tablet.status(0), STATUS_PEN_UP);
        assert_eq!(tablet.data(0), 0);

        // Pressure is never reported for a pen that is not on the window.
        tablet.set_pen(Pen {
            position: None,
            pressed: true,
        });
        assert_eq!(tablet.status(0), STATUS_PEN_UP);
    }

    #[test]
    fn pointer_fractions_cover_the_span_and_never_read_as_pen_away() {
        assert_eq!(Pen::at_fraction(0, 0xffff, false).position, Some((1, 255)));
        assert_eq!(Pen::at_fraction(0x8000, 0, true).position, Some((128, 1)));
        let mut last = 0;
        for fraction in (0..=u16::MAX).step_by(251) {
            let (x, _) = Pen::at_fraction(fraction, 0, false).position.unwrap();
            assert!(x >= last && x != 0);
            last = x;
        }
    }

    #[test]
    fn the_placeholder_conversion_time_scales_with_the_clock() {
        assert_eq!(conversion_ticks(10_000), 1);
        assert_eq!(conversion_ticks(53_693_175), 5_369);
    }
}
