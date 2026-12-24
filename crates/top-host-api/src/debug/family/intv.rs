// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the Mattel Intellivision family.
//!
//! The video chip keeps the processor out of its registers and of the
//! character memories for most of a frame. This view has what they hold at any
//! time.

use alloc::vec::Vec;

use crate::{DebugError, Probe};

/// Cards in a row of the background.
pub const INTV_COLUMNS: usize = 20;
/// Card rows of the background.
pub const INTV_ROWS: usize = 12;
/// The first card of the character RAM. Smaller numbers are in the ROM.
pub const INTV_FIRST_RAM_CARD: u16 = 256;

/// What a word of the background table shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntvCell {
    /// A picture of 8 by 8 pixels.
    Card {
        /// Position in [`IntvSticView::cards`].
        card: u16,
        foreground: u8,
        /// The colour stack moves to its next entry before this card.
        advances: bool,
    },
    /// Blocks of 4 by 4 pixels: top left, top right, bottom left, bottom
    /// right. Colour 7 stands for the background colour.
    Squares([u8; 4]),
}

/// A word of the background table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IntvCellView {
    pub word: u16,
    pub cell: IntvCell,
    /// Background colour.
    pub background: u8,
}

/// One of the eight moving objects.
#[allow(clippy::struct_excessive_bools)] // Independent register bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntvObjectView {
    /// Position of the left edge. 8 is the first pixel of the picture, and 0
    /// switches the object off.
    pub x: u8,
    /// Position of the top edge. 8 is the first line of cards.
    pub y: u8,
    pub visible: bool,
    /// Takes part in collisions.
    pub interacts: bool,
    pub double_width: bool,
    /// Scan lines for each row of the picture: 1, 2, 4 or 8.
    pub row_lines: u8,
    pub mirror_x: bool,
    pub mirror_y: bool,
    /// The background covers the object.
    pub behind: bool,
    /// Colour number.
    pub colour: u8,
    /// Position of the upper card in [`IntvSticView::cards`].
    pub card: u16,
    /// Shows this card and the one after it.
    pub tall: bool,
    /// What the object has touched: bits 0 to 7 are the objects, 8 is the
    /// background and 9 the border.
    pub collisions: u16,
}

/// What the processor can reach.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IntvSticWindow {
    /// The registers and the character memories.
    #[default]
    Registers,
    /// The character memories.
    Graphics,
    /// Neither.
    Display,
}

/// Where the chip is in its frame. Positions are machine cycles since the
/// interrupt request.
#[allow(clippy::struct_excessive_bools)] // Independent latches.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IntvFrameView {
    pub cycle: u32,
    pub cycles_per_frame: u32,
    pub cycles_per_line: u16,
    pub window: IntvSticWindow,
    /// The registers close here, and the chip decides whether the frame has a
    /// picture.
    pub registers_end: u32,
    /// The character memories close here.
    pub graphics_end: u32,
    /// The chip asks for the bus here, once for each row of cards.
    pub rows: [u32; INTV_ROWS],
    /// Cycles a request for a row lasts.
    pub row_request: u8,
    /// The program asked for a picture in this frame.
    pub requested: bool,
    /// This frame has a picture. False until the registers close.
    pub picture: bool,
    pub interrupt: bool,
    /// Cycles left of the present bus request. Zero without one.
    pub request_left: u8,
    /// The processor gave the bus in time for the present request.
    pub granted: bool,
    /// The row of the picture drawn last.
    pub row: u8,
    /// The row of the background table that comes next. It falls behind the
    /// picture when the processor gives the bus too late.
    pub table_row: u8,
    /// The present entry of the colour stack.
    pub stack_index: u8,
    /// The words of the row drawn last.
    pub words: [u16; INTV_COLUMNS],
}

/// The video chip and what it reads, at a cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IntvSticView {
    /// Red, green and blue by colour number, as the session shows them.
    pub palette: [[u8; 3]; 16],
    /// Every card, one byte for each line with the left pixel in bit 7: 256 of
    /// the character ROM and 64 of the character RAM.
    pub cards: Vec<[u8; 8]>,
    /// The words of the background table, row by row.
    pub cells: Vec<IntvCellView>,
    /// The background of a frame that started now: colour numbers of 160 by 96
    /// pixels, without objects, scrolling and borders.
    pub background: Vec<u8>,
    /// Background words have both colours. Otherwise the background colour
    /// comes from the colour stack.
    pub two_colours: bool,
    pub stack: [u8; 4],
    pub border: u8,
    /// Pixels the picture moves right and down.
    pub delay: [u8; 2],
    /// The border hides the first column and the first row of cards.
    pub extended: [bool; 2],
    pub objects: [IntvObjectView; 8],
    pub frame: IntvFrameView,
}

/// Debugger methods of the Intellivision family.
pub trait IntvProbeExt: Probe {
    /// The video chip and what it reads, without side effects.
    ///
    /// # Errors
    /// Returns `Unavailable` when the session has no chip to show.
    fn intv_stic(&self) -> Result<IntvSticView, DebugError>;
}

/// Debugger commands of the Intellivision family.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IntvCommand {}

impl IntvCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn IntvProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
