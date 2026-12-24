// SPDX-License-Identifier: MPL-2.0
//! Board runs of the 1TL200 master control unit and their parameters.
//!
//! The service manual covers two boards, BLAK (regulated supply +5.6 V)
//! and BK12 (+6.2 V), and lists the parts that differ between run 1 and
//! run 2 of the BLAK modules (6500-8, 6500-14). Units adapted to 50 Hz
//! existed; no schematic of one was found.
//!
//! 1. Only BLAK run 2 has parameters. The other runs are named so that a
//!    saved state or a setting can refer to them, and they refuse to start
//!    until their tables exist (plan decision D8, U-4249).
//! 2. The spot sizes are factory trimmers without a printed nominal value.
//!    The defaults are mid-range RC estimates: 4 µs wide, 1.2 ms tall.
//! 3. The wall's height pulse has no end within a field, unless the card
//!    puts the 120 kΩ of pin 10 in its network. Then it is 0.69 RC with the
//!    module's 0.1 µF, about 8.3 ms, half a field (U-4242).

use crate::{
    ball::BallNetwork,
    timing::{FREE_FIELD_TICKS, nanoseconds},
};

/// Production runs of the master board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum BoardRun {
    /// 1TL200 BLAK, run 1 (1972).
    Blak1972Run1 = 0,
    /// 1TL200 BLAK, run 2 (1973). The default and the only run with
    /// parameters.
    #[default]
    BlakRun2 = 1,
    /// 1TL200 BK12 (1974).
    Bk12 = 2,
    /// A unit adapted to 50 Hz.
    Export50Hz = 3,
}

/// Lengths of the size one-shots, in ticks: the factory trimmers R26 and
/// R28 (player 1), R32 and R31 (player 2), R6 and R4 (ball), R17 (wall).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Trimmers {
    pub player_width: u64,
    pub player_height: u64,
    pub ball_width: u64,
    pub ball_height: u64,
    pub wall_width: u64,
    pub wall_height: u64,
    /// Height of the wall with card pin 10 on the supply.
    pub wall_short_height: u64,
}

impl Trimmers {
    /// Provisional mid-range estimates (U-4242).
    pub const ESTIMATED: Self = Self {
        player_width: nanoseconds(4_000),
        player_height: nanoseconds(1_200_000),
        ball_width: nanoseconds(4_000),
        ball_height: nanoseconds(1_200_000),
        wall_width: nanoseconds(4_000),
        wall_height: FREE_FIELD_TICKS,
        wall_short_height: nanoseconds(8_300_000),
    };
}

/// Everything that differs between board runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardParams {
    /// Regulated supply at test point TP1, in millivolts.
    pub supply_mv: u16,
    pub network: BallNetwork,
    pub trimmers: Trimmers,
}

impl BoardRun {
    /// Parameters of the run, or `None` while its tables do not exist.
    #[must_use]
    pub const fn params(self) -> Option<BoardParams> {
        match self {
            Self::BlakRun2 => Some(BoardParams {
                supply_mv: 5_600,
                network: BallNetwork::BLAK,
                trimmers: Trimmers::ESTIMATED,
            }),
            Self::Blak1972Run1 | Self::Bk12 | Self::Export50Hz => None,
        }
    }
}
