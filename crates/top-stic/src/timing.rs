// SPDX-License-Identifier: MPL-2.0
//! Frame timing constants, in processor machine cycles (lib.rs note 1).
//!
//! Every count here that is not a plain product of lines and cycles per
//! line is single-sourced: U-4300 for NTSC, U-4305 for PAL.

use top_state::Pod;

/// Pixels (crystal periods) per machine cycle.
pub const PIXELS_PER_CYCLE: u32 = 4;

/// The timing of one television standard.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Timing {
    /// Machine cycles per scan line.
    pub cycles_per_line: u16,
    /// Scan lines per frame.
    pub lines: u16,
    /// Cycles the interrupt request stays asserted.
    pub interrupt_cycles: u16,
    /// Cycles from the interrupt during which the registers are reachable.
    pub register_window: u16,
    /// Cycles from the interrupt during which GROM and GRAM are reachable.
    pub graphics_window: u16,
    /// Cycles one bus request lasts.
    pub bus_request_cycles: u16,
    /// Cycles within which the processor must grant a bus request.
    pub bus_grant_deadline: u16,
}

impl Timing {
    /// NTSC boards (U-4300).
    pub const NTSC: Self = Self {
        cycles_per_line: 57,
        lines: 262,
        interrupt_cycles: 3791,
        register_window: 2900,
        graphics_window: 3796,
        bus_request_cycles: 114,
        bus_grant_deadline: 57,
    };

    /// PAL and SECAM boards. Only the line structure has a source; the
    /// window lengths repeat the NTSC values and are provisional (U-4305).
    pub const PAL: Self = Self {
        cycles_per_line: 64,
        lines: 312,
        interrupt_cycles: 3791,
        register_window: 2900,
        graphics_window: 3796,
        bus_request_cycles: 114,
        bus_grant_deadline: 57,
    };

    /// Machine cycles per frame.
    #[must_use]
    pub fn cycles_per_frame(&self) -> u32 {
        u32::from(self.cycles_per_line) * u32::from(self.lines)
    }

    /// What the processor can reach `cycle` machine cycles after the
    /// interrupt.
    #[must_use]
    pub fn window(&self, cycle: u32) -> Window {
        if cycle < u32::from(self.register_window) {
            Window::Registers
        } else if cycle < u32::from(self.graphics_window) {
            Window::Graphics
        } else {
            Window::Display
        }
    }
}

/// The access window of the frame sequence.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Window {
    /// Registers, GROM and GRAM are reachable.
    Registers = 0,
    /// GROM and GRAM are reachable, registers are not.
    Graphics = 1,
    /// The chip owns the graphics memories.
    Display = 2,
}

/// Position in the frame sequence and the latches it carries. The
/// sequencer that advances it is plan ticket B3.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct FrameState {
    /// Machine cycles since the interrupt was asserted.
    #[id(1)]
    pub cycle: u32,
    /// The display-enable strobe was seen for the frame being drawn.
    #[id(2)]
    pub enabled: bool,
    /// Card row whose words are in the row buffer.
    #[id(3)]
    pub row: u8,
    /// A bus request is asserted and not yet granted.
    #[id(4)]
    pub request_pending: bool,
    /// Current entry of the colour stack, 0..=3.
    #[id(5)]
    pub stack_index: u8,
    /// The twenty background words of the current row.
    #[id(6)]
    pub row_buffer: [u16; 20],
}

impl FrameState {
    /// The state at the first interrupt after power-on.
    pub const COLD: Self = Self {
        cycle: 0,
        enabled: false,
        row: 0,
        request_pending: false,
        stack_index: 0,
        row_buffer: [0; 20],
    };
}
