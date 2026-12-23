// SPDX-License-Identifier: MPL-2.0
//! Mouse packet and motion accumulators (board note 13, U-1648).

use top_time::PceTimebase as Grid;

use super::port::SlotState;

/// A CLR rise later than this after the last latch starts a new packet.
pub(super) const RELATCH: u64 = 30_000 * Grid::MASTER;

/// Nibbles in a packet. Positions past it read zero.
pub(super) const NIBBLES: u8 = 4;

/// Take the wire delta for one axis out of its accumulator.
fn latch_axis(pending: &mut i32) -> u8 {
    let wire = pending.saturating_neg().clamp(-127, 127);
    *pending = pending.saturating_add(wire);
    wire.to_le_bytes()[0]
}

impl SlotState {
    pub(super) fn mouse_move(&mut self, dx: i16, dy: i16, buttons: u8) {
        self.motion_x = self.motion_x.saturating_add(i32::from(dx));
        self.motion_y = self.motion_y.saturating_add(i32::from(dy));
        self.pressed = u16::from(buttons);
    }

    /// SEL high shifts the packet. SEL low returns the live buttons, and CLR
    /// never forces the lines.
    pub(super) fn mouse_nibble(&self) -> u8 {
        if self.lines & 1 == 0 {
            return 0x0c | (!self.pressed.to_le_bytes()[0] & 3);
        }
        if self.nibble >= NIBBLES {
            return 0;
        }
        let shift = 4 * (NIBBLES - 1 - self.nibble);
        ((self.packet >> shift) & 15).to_le_bytes()[0]
    }

    /// One CLR rising edge at grid tick `at`.
    pub(super) fn mouse_clock(&mut self, at: u64) {
        if self
            .latched
            .is_none_or(|last| at.saturating_sub(last) > RELATCH)
        {
            let x = latch_axis(&mut self.motion_x);
            let y = latch_axis(&mut self.motion_y);
            self.packet = u16::from_be_bytes([x, y]);
            self.nibble = 0;
            self.latched = Some(at);
        } else {
            self.nibble = (self.nibble + 1).min(NIBBLES);
        }
    }
}
