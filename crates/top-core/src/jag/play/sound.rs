// SPDX-License-Identifier: MPL-2.0
//! Visit serial word strobes, CD FIFO publication and Jerry timers. Quiet
//! serial word bodies advance in the chips, including prefixes at a cut.

use crate::jag::{board::Board, device::Device, machine::JagMachine};

pub(super) fn deadline(machine: &JagMachine, from: u64) -> u64 {
    let board = &machine.board;
    let chip = &board.jerry.chip;
    let constant_input = board
        .cd
        .as_ref()
        .is_none_or(|cd| !cd.play_drives_master(chip));
    [
        board.state.reset,
        Some(
            board
                .jerry
                .audio
                .deadline(machine.params.grid.audio_48k_period()),
        ),
        chip.play_deadline(machine.bus.period, constant_input),
        board.ports.deadline(),
        board.cart.deadline(),
        board
            .cd
            .as_ref()
            .and_then(|cd| cd.play_deadline(from, chip)),
    ]
    .into_iter()
    .flatten()
    .min()
    .unwrap_or(u64::MAX)
}

pub(super) fn advance(board: &mut Board, period: u64, from: u64, until: u64) {
    let chip = &mut board.jerry.chip;
    if board
        .cd
        .as_ref()
        .is_none_or(|cd| !cd.play_drives_master(chip))
    {
        chip.advance_play_internal(period, until);
    }
    if let Some(cd) = &board.cd {
        cd.advance_play_serial(chip, from, until);
    }
}
