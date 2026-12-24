// SPDX-License-Identifier: MPL-2.0
//! The frame sequencer: interrupt, access windows, bus requests and the
//! background row buffer (lib.rs notes 1, 2 and 4).
//!
//! The board calls [`FrameState::tick`] once per machine cycle and supplies
//! the background words when a tick asks for them. It reports the
//! processor's answers with [`FrameState::acknowledge_interrupt`] and
//! [`FrameState::grant_bus`].

use top_state::{Pod, StateError};

use crate::{
    COLUMNS, ROWS,
    registers::{HORIZONTAL_DELAY, Registers, VERTICAL_DELAY},
    timing::{Timing, Window},
};

const LAST_ROW: u8 = 11;
const _: () = assert!(LAST_ROW as usize + 1 == ROWS);

/// What the board must do after a tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Tick {
    /// Nothing.
    Idle,
    /// A new frame started: the picture of the last one is complete.
    /// `shown` is false when that frame had no picture.
    FrameStart { shown: bool },
    /// Card row [`FrameState::row`] of the picture is drawn from
    /// [`FrameState::row_buffer`]. With `copy`, the words of that row of the
    /// background table (0..=11) go into the buffer first. Without it the
    /// grant was late and the buffer still holds the row before.
    DrawRow { copy: Option<u8> },
}

/// Position in the frame sequence and the latches it carries.
#[allow(clippy::struct_excessive_bools, reason = "independent latches")]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct FrameState {
    /// Machine cycles since the start of vertical blank.
    #[id(1)]
    pub cycle: u32,
    /// The picture is on for the current frame. False until the strobe is
    /// evaluated at the end of the register window.
    #[id(2)]
    pub enabled: bool,
    /// Card row of the picture that was drawn last, 0..=11.
    #[id(3)]
    pub row: u8,
    /// Row of the background table that is copied next, 0..=12. It falls
    /// behind the picture when the processor grants the bus too late.
    #[id(4)]
    pub table_row: u8,
    /// Current entry of the colour stack, 0..=3.
    #[id(5)]
    pub stack_index: u8,
    /// The twenty background words of the current row.
    #[id(6)]
    pub row_buffer: [u16; COLUMNS],
    /// The interrupt request is asserted.
    #[id(7)]
    pub interrupt: bool,
    /// The previous frame had a picture and the processor has not yet
    /// acknowledged the interrupt, so nothing is reachable.
    #[id(8)]
    pub closed: bool,
    /// Cycles left of the current bus request, 0 when none is asserted.
    #[id(9)]
    pub request_left: u8,
    /// Cycles since the current bus request was asserted.
    #[id(10)]
    pub request_age: u8,
    /// The processor granted the current row request in time.
    #[id(11)]
    pub granted: bool,
    /// Background colour of the card drawn last. It fills the area the delay
    /// registers uncover.
    #[id(12)]
    pub backdrop: u8,
}

impl FrameState {
    /// The start of vertical blank after power-on.
    pub const COLD: Self = Self {
        cycle: 0,
        enabled: false,
        row: 0,
        table_row: 0,
        stack_index: 0,
        row_buffer: [0; COLUMNS],
        interrupt: true,
        closed: false,
        request_left: 0,
        request_age: 0,
        granted: false,
        backdrop: 0,
    };

    /// What the processor can reach now.
    #[must_use]
    pub fn window(&self, timing: &Timing) -> Window {
        if self.closed {
            Window::Display
        } else if !self.enabled {
            Window::Registers
        } else if self.cycle < u32::from(timing.graphics_window) {
            Window::Graphics
        } else {
            Window::Display
        }
    }

    /// Level of the bus request.
    #[must_use]
    pub const fn bus_request(&self) -> bool {
        self.request_left != 0
    }

    /// The processor entered the interrupt: the request ends and the access
    /// window opens.
    pub fn acknowledge_interrupt(&mut self) {
        self.interrupt = false;
        self.closed = false;
    }

    /// The processor released the bus. It gets it back when
    /// [`Self::bus_request`] ends.
    pub fn grant_bus(&mut self, timing: &Timing) {
        if self.bus_request() && self.request_age <= timing.grant_deadline {
            self.granted = true;
        }
    }

    /// Advances one machine cycle.
    pub fn tick(&mut self, timing: &Timing, registers: &mut Registers) -> Tick {
        self.request_left = self.request_left.saturating_sub(1);
        self.request_age = self.request_age.saturating_add(1);
        self.cycle += 1;
        if self.cycle >= timing.cycles_per_frame() {
            let shown = self.enabled;
            self.start_frame(registers);
            return Tick::FrameStart { shown };
        }
        if self.cycle == u32::from(timing.interrupt_hold) {
            self.interrupt = false;
        }
        if self.cycle == u32::from(timing.register_window) {
            self.enabled = core::mem::take(&mut registers.display_enable);
        }
        if !self.enabled {
            return Tick::Idle;
        }
        if self.cycle == u32::from(timing.graphics_window) {
            self.request(timing.first_request_hold);
            return Tick::Idle;
        }
        self.row_event(timing, registers)
    }

    fn row_event(&mut self, timing: &Timing, registers: &Registers) -> Tick {
        let [horizontal, _] = registers.raw[usize::from(HORIZONTAL_DELAY)].to_le_bytes();
        let [vertical, _] = registers.raw[usize::from(VERTICAL_DELAY)].to_le_bytes();
        let first = timing.first_row_request(horizontal, vertical);
        let Some(elapsed) = self.cycle.checked_sub(first) else {
            return Tick::Idle;
        };
        let Ok(row) = u8::try_from(elapsed / timing.cycles_per_row()) else {
            return Tick::Idle;
        };
        let position = elapsed % timing.cycles_per_row();
        if position == 0 {
            if row <= LAST_ROW {
                self.request(timing.row_request_hold);
            } else if vertical == 0 {
                self.request(timing.last_request_hold);
            }
        } else if row <= LAST_ROW && position == u32::from(timing.grant_deadline) + 1 {
            self.row = row;
            let copy = self.granted.then_some(self.table_row);
            self.table_row += u8::from(self.granted);
            return Tick::DrawRow { copy };
        }
        Tick::Idle
    }

    fn request(&mut self, hold: u8) {
        self.request_left = hold;
        self.request_age = 0;
        self.granted = false;
    }

    fn start_frame(&mut self, registers: &mut Registers) {
        self.cycle = 0;
        self.interrupt = true;
        self.closed |= self.enabled;
        self.enabled = false;
        self.row = 0;
        self.table_row = 0;
        self.stack_index = 0;
        self.request_left = 0;
        self.granted = false;
        registers.display_enable = false;
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when a position is outside its
    /// range.
    pub fn validate(&self, timing: &Timing) -> Result<(), StateError> {
        let valid = self.cycle < timing.cycles_per_frame()
            && self.row <= LAST_ROW
            && self.table_row <= self.row + 1
            && self.stack_index < 4
            && self.backdrop < 16
            && (!self.interrupt || self.cycle < u32::from(timing.interrupt_hold))
            && (!self.enabled || self.cycle >= u32::from(timing.register_window))
            && (self.enabled || (self.request_left == 0 && !self.granted))
            && self.request_left <= timing.row_request_hold;
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
