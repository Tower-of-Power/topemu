// SPDX-License-Identifier: MPL-2.0
//! The POKEY pot pins, driven from the jacks of `top_a5200::controller`.

use super::Machine;

pub(super) use top_a5200::controller::since_input_clock;

impl Machine {
    /// Take the pins as they are now, `elapsed` ticks after the latest
    /// input clock. A register write passes zero because it follows the
    /// clock of its own slot.
    pub(super) fn drive_pots(&mut self, elapsed: u8) {
        let board = &mut self.board;
        if board
            .drive
            .drive(self.params.config, &board.pads, board.consol, elapsed)
        {
            self.pokey.set_pot_inputs(board.drive.inputs());
        }
    }

    /// Close a split step, right after the input clock that integrated it.
    pub(super) fn settle_pots(&mut self) {
        if self.board.drive.settle() {
            self.pokey.set_pot_inputs(self.board.drive.inputs());
        }
    }
}
