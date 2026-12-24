// SPDX-License-Identifier: MPL-2.0
//! Saved layouts of the machine (ADR-0056 §3), registered in
//! `schemas/saturn.lock`. The processors and the chips have their own.

use top_state::Pod;

use crate::processor::{NmiLine, SystemClock};

/// The instance path of the board.
pub const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub const BOARD_CHUNK: [u8; 4] = *b"SABD";
pub const BOARD_VERSION: u16 = 1;

/// The scalars of the board itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardScalars {
    /// The relation of both processors to the time of the board.
    #[id(1)]
    pub clock: SystemClock,
    /// The NMI line of the master.
    #[id(2)]
    pub nmi: NmiLine,
}
