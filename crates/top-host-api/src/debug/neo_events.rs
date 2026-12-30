// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family "Events" panel's data (T-NEO-DBG4): a line × dot view of what the
//! guest and the board did to the video chip, the palette, the sound chip and the
//! interrupt lines, and on the CD board the sectors and the program DMA.
//!
//! # Overview
//!
//! Opt-in. Nothing is recorded until [`Probe::set_neo_events`] turns it on, and turning
//! it on moves a session from the play path to the observed path (the same cost as a
//! breakpoint). Records are host-only session metadata: never serialized, never part of
//! a savestate, a digest or the identity witness. Observation is read-only: the same run
//! with the panel on or off ends in the same state.
//!
//! One view type serves every board of the family. A board names itself through
//! [`NeoEventsProfile`]: its name, the raster grid it places a tick on and whether it
//! has a CD drive. The Neo Geo CD reports the CD kinds ([`NeoEventKind::CdSector`],
//! [`NeoEventKind::Dma`]); the cartridge boards report the others and leave those out.
//!
//! # Positions
//!
//! An event's position is derived from its tick and the board's grid, never measured.
//! A field starts at the field cut, so row 0 is the physical line the cut falls on. The
//! tick of an event is the edge of the bus effect (or of the fact) that produced it. A
//! write to a chip is placed on the dot its cycle lands on, not on the dot the chip
//! latches it. See the LSPC module header for when a port write takes effect.
//!
//! # Events
//!
//! - **LSPC and palette** ([`NeoEventKind::LspcWrite`], [`NeoEventKind::PaletteWrite`]):
//!   the 68000's writes. `lanes` names the halves a palette
//!   write stored: both for a word or a byte that the Neo Geo CD replicates.
//! - **Interrupts** ([`NeoEventKind::Irq`], [`NeoEventKind::IrqAccepted`]): the level the
//!   68000's pins moved to (0 is none) with the requests pending behind it, and the
//!   acknowledge cycle with the vector the board supplied.
//! - **Z80 commands** ([`NeoEventKind::CommandPosted`] and the three after it): the mailbox
//!   between the 68000 and the Z80, one record per access. The pairing and delays are
//!   the bus panel's ([`NeoBusView`]); this view only places each access on the beam.
//! - **YM2610** ([`NeoEventKind::YmWrite`]): the Z80's writes to the chip's four ports.
//! - **CD** ([`NeoEventKind::CdSector`], [`NeoEventKind::Dma`]): a data sector taken by the
//!   decoder, and a program DMA with the tick the 68000's bus is held until.
//! - **Reset** ([`NeoEventKind::Reset`]): a host or watchdog reset.
//!
//! # Retention
//!
//! A ring of the newest [`MAX_NEO_EVENTS`] events. `dropped` counts the events the ring
//! evicted and `gaps` the discontinuities (a load, a rewind, a stretch played
//! unobserved), so the viewer can say which fields it has in full. Events carry the
//! field they belong to, and the oldest field in the ring is partial whenever either
//! counter is not zero.

use alloc::vec::Vec;

pub use top_bus::{NeoDmaTarget, NeoResetCause};

use crate::Time;

/// Hard bound on the retained events.
pub const MAX_NEO_EVENTS: usize = 32_768;

/// The raster grid of a board, as the viewer needs it: ticks per dot, dots per line,
/// lines per field, and the physical line a field starts on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoBeamGrid {
    dot_ticks: u64,
    dots: u32,
    lines: u32,
    cut_line: u32,
}

/// Where a tick falls on a [`NeoBeamGrid`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoBeam {
    /// The field the tick belongs to, counted from tick zero.
    pub field: u64,
    /// The line within the field, counted from the field cut.
    pub row: u32,
    /// The physical line, the number the guest reads.
    pub line: u32,
    /// The dot within the line.
    pub dot: u32,
}

impl NeoBeamGrid {
    /// A grid of `dots` dots of `dot_ticks` ticks per line and `lines` lines per field.
    /// The field starts on physical line `cut_line`.
    ///
    /// # Panics
    /// If a count is zero.
    #[must_use]
    pub const fn new(dot_ticks: u64, dots: u32, lines: u32, cut_line: u32) -> Self {
        assert!(dot_ticks != 0 && dots != 0 && lines != 0);
        Self {
            dot_ticks,
            dots,
            lines,
            cut_line: cut_line % lines,
        }
    }

    #[must_use]
    pub const fn dots(&self) -> u32 {
        self.dots
    }

    #[must_use]
    pub const fn lines(&self) -> u32 {
        self.lines
    }

    #[must_use]
    pub const fn cut_line(&self) -> u32 {
        self.cut_line
    }

    /// Ticks per line.
    #[must_use]
    pub const fn line_ticks(&self) -> u64 {
        self.dot_ticks * self.dots as u64
    }

    /// Ticks per field.
    #[must_use]
    pub const fn field_ticks(&self) -> u64 {
        self.line_ticks() * self.lines as u64
    }

    /// The position of the tick `edge`.
    #[must_use]
    pub fn beam(&self, edge: u64) -> NeoBeam {
        let field_ticks = self.field_ticks();
        let line_ticks = self.line_ticks();
        let within = edge % field_ticks;
        // Both quotients are below `lines` and `dots`, which are `u32`.
        let row = u32::try_from(within / line_ticks).unwrap_or(u32::MAX);
        let dot = u32::try_from((within % line_ticks) / self.dot_ticks).unwrap_or(u32::MAX);
        NeoBeam {
            field: edge / field_ticks,
            row,
            line: (row + self.cut_line) % self.lines,
            dot,
        }
    }
}

/// What a board tells the viewer about itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoEventsProfile {
    /// The board's name in the panel.
    pub board: &'static str,
    /// The grid a tick is placed on.
    pub grid: NeoBeamGrid,
    /// The board has a CD drive, so sectors and DMA are meaningful.
    pub cd: bool,
}

/// The filter groups of the viewer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoEventCategory {
    Lspc,
    Palette,
    Irq,
    /// The mailbox between the 68000 and the Z80.
    Mailbox,
    Ym,
    Cd,
    Dma,
    Reset,
}

impl NeoEventCategory {
    /// Every category, in the order the viewer lists them.
    pub const ALL: [Self; 8] = [
        Self::Lspc,
        Self::Palette,
        Self::Irq,
        Self::Mailbox,
        Self::Ym,
        Self::Cd,
        Self::Dma,
        Self::Reset,
    ];

    /// The position in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Lspc => 0,
            Self::Palette => 1,
            Self::Irq => 2,
            Self::Mailbox => 3,
            Self::Ym => 4,
            Self::Cd => 5,
            Self::Dma => 6,
            Self::Reset => 7,
        }
    }
}

/// What happened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoEventKind {
    /// The 68000 wrote an LSPC port (`port` is the byte offset in the window).
    LspcWrite { port: u8, value: u16 },
    /// The 68000 wrote the palette aperture at byte `offset`. `lanes` is `0b11`
    /// when both halves are stored (a word, or a byte the board replicates), `0b10`
    /// for the high byte and `0b01` for the low byte of `value`.
    PaletteWrite { offset: u32, value: u16, lanes: u8 },
    /// The Z80 wrote the sound chip's port `port` (0 to 3).
    YmWrite { port: u8, value: u8 },
    /// The level the 68000's pins present changed to `level` (0 is none). `sources` is
    /// the `top_bus::neo_irq` mask of the requests pending behind it.
    Irq { level: u8, sources: u8 },
    /// The 68000 acknowledged `level`. `vector` is what the board supplied, or `None`
    /// when no request was pending at that level.
    IrqAccepted { level: u8, vector: Option<u8> },
    /// The 68000 wrote the sound command latch. `nmi` is whether that raised the Z80's NMI.
    CommandPosted { value: u8, nmi: bool },
    /// The Z80 read the command latch.
    CommandRead { value: u8 },
    /// The Z80 wrote the reply latch.
    ReplyPosted { value: u8 },
    /// The 68000 read the reply latch.
    ReplyRead { value: u8 },
    /// A program DMA of `words` programmed words to `target` (a transfer that laps its
    /// destination stores fewer). The 68000's bus is held until the tick `release`.
    Dma {
        target: NeoDmaTarget,
        from_decoder: bool,
        words: u32,
        release: u64,
    },
    /// The CD decoder took the data sector `lba` (counted from the first program sector).
    CdSector { lba: u32 },
    /// The board was reset.
    Reset { cause: NeoResetCause },
}

impl NeoEventKind {
    #[must_use]
    pub const fn category(&self) -> NeoEventCategory {
        match self {
            Self::LspcWrite { .. } => NeoEventCategory::Lspc,
            Self::PaletteWrite { .. } => NeoEventCategory::Palette,
            Self::YmWrite { .. } => NeoEventCategory::Ym,
            Self::Irq { .. } | Self::IrqAccepted { .. } => NeoEventCategory::Irq,
            Self::CommandPosted { .. }
            | Self::CommandRead { .. }
            | Self::ReplyPosted { .. }
            | Self::ReplyRead { .. } => NeoEventCategory::Mailbox,
            Self::Dma { .. } => NeoEventCategory::Dma,
            Self::CdSector { .. } => NeoEventCategory::Cd,
            Self::Reset { .. } => NeoEventCategory::Reset,
        }
    }
}

/// One event, oldest first in [`NeoEventsView::events`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeoEvent {
    /// Executing cartridge instruction, when observed.
    pub producer: Option<crate::NeoGeoProducerPc>,
    /// Position in the stream since the last clear. Gaps in it mean evicted events.
    pub seq: u64,
    pub at: Time,
    pub beam: NeoBeam,
    pub kind: NeoEventKind,
}

/// Owned snapshot of the opt-in Neo family event capture.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NeoEventsView {
    pub enabled: bool,
    pub profile: Option<NeoEventsProfile>,
    pub events: Vec<NeoEvent>,
    /// Events the ring evicted since the last clear.
    pub dropped: u64,
    /// Continuity losses since the last clear: an unobserved stretch, a load, a rewind.
    pub gaps: u64,
    /// Monotonic discontinuity epoch (clear, load, reset, rewind, integrity).
    pub epoch: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 ticks per dot, 6 dots, 5 lines, field cut on physical line 3.
    const GRID: NeoBeamGrid = NeoBeamGrid::new(4, 6, 5, 3);

    #[test]
    fn a_tick_lands_on_its_field_row_line_and_dot() {
        assert_eq!(GRID.line_ticks(), 24);
        assert_eq!(GRID.field_ticks(), 120);
        assert_eq!(
            GRID.beam(0),
            NeoBeam {
                field: 0,
                row: 0,
                line: 3,
                dot: 0
            }
        );
        // Tick 31: row 1, 7 ticks in, dot 1.
        assert_eq!(
            GRID.beam(31),
            NeoBeam {
                field: 0,
                row: 1,
                line: 4,
                dot: 1
            }
        );
        // The row after the last wraps the physical line number but stays in the field.
        assert_eq!(
            GRID.beam(119),
            NeoBeam {
                field: 0,
                row: 4,
                line: 2,
                dot: 5
            }
        );
        assert_eq!(GRID.beam(120).field, 1);
        assert_eq!(GRID.beam(120).row, 0);
        assert_eq!(GRID.beam(125).dot, 1);
    }

    #[test]
    fn the_cut_line_is_reduced_to_the_field() {
        let grid = NeoBeamGrid::new(1, 2, 4, 9);
        assert_eq!(grid.cut_line(), 1);
        assert_eq!(grid.beam(0).line, 1);
    }

    #[test]
    fn categories_cover_every_kind_and_index_their_slot() {
        for (slot, category) in NeoEventCategory::ALL.into_iter().enumerate() {
            assert_eq!(category.index(), slot);
        }
        assert_eq!(
            NeoEventKind::YmWrite { port: 1, value: 2 }.category(),
            NeoEventCategory::Ym
        );
        assert_eq!(
            NeoEventKind::CommandRead { value: 1 }.category(),
            NeoEventCategory::Mailbox
        );
    }
}
