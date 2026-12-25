// SPDX-License-Identifier: MPL-2.0
//! Board runs of the 1TL200 master control unit and their parameters.
//!
//! The service manual covers two boards, BLAK (regulated supply +5.6 V)
//! and BK12 (+6.2 V), and lists the parts that differ between run 1 and
//! run 2 of the BLAK modules (6500-8, 6500-14). Units adapted to 50 Hz
//! existed; no schematic of one was found.
//!
//! 1. **Run 1** differs from run 2 in the horizontal sync module, in two
//!    resistors beside the frequency trimmers and in the RF modules. The
//!    trimmers bring both frequencies back to their targets, so only the
//!    length of the horizontal sync pulse is left: R4 is 1.5 kΩ instead of
//!    3.3 kΩ. The estimate is 2.9 µs, which moves every spot 1 µs to the
//!    left (U-4249).
//! 2. The spot sizes are factory trimmers without a printed nominal value.
//!    The defaults are the derived sizes with every trimmer at the middle
//!    of its travel: 4.7 µs wide, 1.3 ms tall. The travel reaches from 2.4
//!    to 6.9 µs and from 0.8 to 1.9 ms (U-4242).
//! 3. The wall's height pulse has no end within a field, unless the card
//!    puts the 120 kΩ of pin 10 in its network. Then it is 9.2 ms, a little
//!    over half a field. Pin 16 puts 820 kΩ beside the width resistors and
//!    makes the wall 6 % thinner.
//! 4. **BK12** has other delay, size and control parts, an ENGLISH bias on
//!    pin 44, and a larger ball while a rifle card is in: pin 24 turns on a
//!    transistor (Q3) that lowers the source of both ball size networks
//!    (R57, R58). The ball is then 1.3 times as wide and 1.9 times as tall.
//!    The change takes about 0.1 s on the board, because of C21, and is
//!    immediate here.
//! 5. A 50 Hz unit has no parameters and refuses to start: no schematic of
//!    one was found (plan decision D8, U-4249).

use crate::{
    ball::BallNetwork,
    controls::ControlCircuit,
    derived::{self, bk12},
    spot::Curves,
    timing::{FREE_FIELD_TICKS, SyncTiming, VerticalLock},
};

/// Production runs of the master board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
pub enum BoardRun {
    /// 1TL200 BLAK, run 1 (1972).
    Blak1972Run1 = 0,
    /// 1TL200 BLAK, run 2 (1973). The default.
    #[default]
    BlakRun2 = 1,
    /// 1TL200 BK12 (1974).
    Bk12 = 2,
    /// A unit adapted to 50 Hz. It has no parameters.
    Export50Hz = 3,
}

/// Lengths of the size one-shots, in ticks: the factory trimmers R26 and
/// R28 (player 1), R32 and R31 (player 2), R6 and R4 (ball), R17 (wall).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Trimmers {
    /// Player 1, player 2.
    pub player_width: [u64; 2],
    pub player_height: u64,
    pub ball_width: u64,
    pub ball_height: u64,
    /// The ball while card pin 24 feeds the rifle.
    pub target_width: u64,
    pub target_height: u64,
    pub wall_width: u64,
    /// Width of the wall with card pin 16 on the supply.
    pub wall_thin_width: u64,
    pub wall_height: u64,
    /// Height of the wall with card pin 10 on the supply.
    pub wall_short_height: u64,
}

impl Trimmers {
    /// BLAK with every trimmer at the middle of its travel (U-4242).
    pub const BLAK: Self = Self {
        player_width: [derived::WIDTH; 2],
        player_height: derived::HEIGHT,
        ball_width: derived::WIDTH,
        ball_height: derived::HEIGHT,
        target_width: derived::WIDTH,
        target_height: derived::HEIGHT,
        wall_width: derived::WIDTH,
        wall_thin_width: derived::WALL_THIN_WIDTH,
        wall_height: FREE_FIELD_TICKS,
        wall_short_height: derived::WALL_SHORT_HEIGHT,
    };

    /// BK12, in the same way.
    pub const BK12: Self = Self {
        player_width: [bk12::PLAYER_1_WIDTH, bk12::PLAYER_2_WIDTH],
        player_height: bk12::PLAYER_HEIGHT,
        ball_width: bk12::BALL_WIDTH,
        ball_height: bk12::BALL_HEIGHT,
        target_width: bk12::TARGET_WIDTH,
        target_height: bk12::TARGET_HEIGHT,
        wall_width: bk12::WALL_WIDTH,
        wall_thin_width: bk12::WALL_THIN_WIDTH,
        wall_height: FREE_FIELD_TICKS,
        wall_short_height: bk12::WALL_SHORT_HEIGHT,
    };
}

/// Everything that differs between board runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardParams {
    /// Regulated supply at test point TP1, in millivolts.
    pub supply_mv: u16,
    pub network: BallNetwork,
    pub trimmers: Trimmers,
    pub curves: Curves,
    pub controls: ControlCircuit,
    /// Widths of the two sync pulses, in ticks.
    pub h_sync_width: u64,
    pub v_sync_width: u64,
}

impl BoardParams {
    const BLAK_RUN_2: Self = Self {
        supply_mv: 5_600,
        network: BallNetwork::BLAK,
        trimmers: Trimmers::BLAK,
        curves: Curves::BLAK,
        controls: ControlCircuit::BLAK,
        h_sync_width: derived::H_SYNC,
        v_sync_width: derived::V_SYNC,
    };

    const BLAK_RUN_1: Self = Self {
        h_sync_width: derived::RUN_1_H_SYNC,
        ..Self::BLAK_RUN_2
    };

    const BK12: Self = Self {
        supply_mv: 6_200,
        network: BallNetwork::BK12,
        trimmers: Trimmers::BK12,
        curves: Curves::BK12,
        controls: ControlCircuit::BK12,
        // The horizontal module is the one of BLAK run 2.
        h_sync_width: derived::H_SYNC,
        v_sync_width: bk12::V_SYNC,
    };
}

impl BoardRun {
    /// Parameters of the run, or `None` while its tables do not exist.
    #[must_use]
    pub const fn params(self) -> Option<BoardParams> {
        match self {
            Self::Blak1972Run1 => Some(BoardParams::BLAK_RUN_1),
            Self::BlakRun2 => Some(BoardParams::BLAK_RUN_2),
            Self::Bk12 => Some(BoardParams::BK12),
            Self::Export50Hz => None,
        }
    }

    /// Sync periods and widths of the run, or `None` without parameters.
    #[must_use]
    pub fn timing(self, lock: VerticalLock) -> Option<SyncTiming> {
        self.params().map(|params| SyncTiming {
            h_sync_width: params.h_sync_width,
            v_sync_width: params.v_sync_width,
            ..SyncTiming::nominal(lock)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{BoardParams, BoardRun, Trimmers};

    #[test]
    fn every_run_but_the_50_hz_one_has_parameters() {
        for run in [BoardRun::Blak1972Run1, BoardRun::BlakRun2, BoardRun::Bk12] {
            assert!(run.params().is_some());
        }
        assert_eq!(BoardRun::Export50Hz.params(), None);
    }

    #[test]
    fn run_1_differs_from_run_2_in_the_horizontal_pulse_only() {
        let one = BoardRun::Blak1972Run1.params().unwrap();
        let two = BoardRun::BlakRun2.params().unwrap();
        assert!(one.h_sync_width < two.h_sync_width);
        let patched = BoardParams {
            h_sync_width: two.h_sync_width,
            ..one
        };
        assert_eq!(patched, two);
    }

    #[test]
    fn a_rifle_card_enlarges_the_ball_of_bk12_only() {
        let (old, new) = (Trimmers::BLAK, Trimmers::BK12);
        assert_eq!(old.target_width, old.ball_width);
        assert_eq!(old.target_height, old.ball_height);
        assert!(new.target_width * 10 > new.ball_width * 12);
        assert!(new.target_height * 10 > new.ball_height * 17);
    }
}
