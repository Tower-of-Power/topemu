// SPDX-License-Identifier: MPL-2.0
//! Frame buffer, write sequencer and line counter (crate header quirks 4
//! and 5).

use top_state::{MemBlock, MemClass, MemId, Pod};

use crate::{
    ports::{PORT0_WRITE_STROBE, PORT1_COLOUR, PORT4_COLUMN, PORT5_ROW},
    timing::Timing,
};

/// Cells in one frame-buffer row.
pub const COLUMNS: usize = 128;
/// Rows in the frame buffer.
pub const ROWS: usize = 64;
/// Cells in the frame buffer. The block stores one byte per cell.
pub const CELLS: usize = COLUMNS * ROWS;
/// The two columns whose cells choose the background of their row. How the
/// four bits map to the four backgrounds is U-4081.
pub const PALETTE_COLUMNS: [usize; 2] = [125, 126];

/// Cell values: the colour bits of port 1 at the moment of the write.
pub mod cell {
    pub const GREEN: u8 = 0;
    pub const RED: u8 = 1;
    pub const BLUE: u8 = 2;
    pub const BACKGROUND: u8 = 3;
}

/// The output latches the sequencer samples when it writes a cell.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct WriteLatches {
    /// Port 1: colour in bits 7 and 6.
    pub port1: u8,
    /// Port 4: complemented column in bits 6 to 0.
    pub port4: u8,
    /// Port 5: complemented row in bits 5 to 0.
    pub port5: u8,
}

impl WriteLatches {
    /// The addressed column, 0 to 127.
    #[must_use]
    pub fn column(self) -> usize {
        usize::from(!self.port4 & PORT4_COLUMN)
    }

    /// The addressed row, 0 to 63.
    #[must_use]
    pub fn row(self) -> usize {
        usize::from(!self.port5 & PORT5_ROW)
    }

    /// The [`cell`] value to store.
    #[must_use]
    pub const fn colour(self) -> u8 {
        (self.port1 & PORT1_COLOUR) >> 6
    }
}

/// Counter and sequencer state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
pub struct VideoState {
    /// The current scanline of the frame.
    #[id(1)]
    pub line: u16,
    /// Port 0 bit 5 as last written. While it is 1 the sequencer is held
    /// in reset.
    #[id(2)]
    pub strobe: bool,
    /// The strobe was released and the write waits for the next horizontal
    /// retrace.
    #[id(3)]
    pub pending: bool,
}

/// The video circuit as the CPU and the picture see it.
pub struct Video {
    timing: Timing,
    state: VideoState,
    cells: MemBlock,
}

impl Video {
    /// A video circuit with an all-zero frame buffer. The contents of the
    /// dynamic RAMs after power-on are not specified; the firmware clears
    /// the screen.
    #[must_use]
    pub fn new(timing: Timing, cells: MemId) -> Self {
        Self {
            timing,
            state: VideoState::default(),
            cells: MemBlock::new(cells, MemClass::Volatile, CELLS),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &VideoState {
        &self.state
    }

    /// Savestate and debugger access.
    pub fn state_mut(&mut self) -> &mut VideoState {
        &mut self.state
    }

    /// The frame buffer: one byte per cell, row after row.
    #[must_use]
    pub const fn cells(&self) -> &MemBlock {
        &self.cells
    }

    /// Savestate and debugger access.
    pub fn cells_mut(&mut self) -> &mut MemBlock {
        &mut self.cells
    }

    /// The [`cell`] value at a position, or `None` outside the buffer.
    #[must_use]
    pub fn cell(&self, column: usize, row: usize) -> Option<u8> {
        if column < COLUMNS && row < ROWS {
            self.cells.get(row * COLUMNS + column)
        } else {
            None
        }
    }

    /// The cells of the two palette columns in a row.
    #[must_use]
    pub fn row_palette(&self, row: usize) -> [Option<u8>; 2] {
        PALETTE_COLUMNS.map(|column| self.cell(column, row))
    }

    /// The vertical row counter that feeds the tone taps: 0 to 65 on the
    /// first NTSC board.
    #[must_use]
    pub fn row_counter(&self) -> u8 {
        let row = u32::from(self.state.line) / self.timing.lines_per_row;
        u8::try_from(row).unwrap_or(u8::MAX)
    }

    /// The program wrote port 0. Setting bit 5 holds the sequencer in reset
    /// and drops a write that has not landed yet; clearing it again releases
    /// the sequencer, which then waits for the retrace (U-4082).
    pub fn write_port0(&mut self, latch: u8) {
        let strobe = latch & PORT0_WRITE_STROBE != 0;
        if strobe {
            self.state.pending = false;
        } else if self.state.strobe {
            self.state.pending = true;
        }
        self.state.strobe = strobe;
    }

    /// The horizontal retrace at the end of a scanline: a pending write
    /// lands, with the latches as they are now, and the line counter
    /// advances. Returns true when the frame wraps.
    pub fn end_line(&mut self, latches: WriteLatches) -> bool {
        if self.state.pending {
            self.state.pending = false;
            let index = latches.row() * COLUMNS + latches.column();
            let stored = self.cells.set(index, latches.colour());
            debug_assert!(stored, "row and column masks keep the index in range");
        }
        if u32::from(self.state.line) + 1 >= self.timing.lines_per_frame() {
            self.state.line = 0;
            true
        } else {
            self.state.line += 1;
            false
        }
    }
}
