// SPDX-License-Identifier: MPL-2.0
//! Closed board dispatch. Select the driver once per interval.

pub mod test_board;

use crate::Parameters;
use top_arcade::{CabinetInput, DriverRegistry, GameDef};
use top_core::{Exec, Execution};
use top_state::StateError;
use top_time::Time;

pub const MACHINE_TAG: [u8; 4] = *b"ARCD";

pub static REGISTRY: DriverRegistry = DriverRegistry {
    games: &[test_board::GAME],
    auxiliary: &[],
};

/// Times are ticks since power-on. Pixels are opaque `0xAARRGGBB` in
/// raster order before rotation. Audio is signed stereo PCM.
pub trait Sink {
    fn frame(&mut self, tick: u64, pixels: &[u32]);
    fn audio(&mut self, tick: u64, sample: [i16; 2]);
}
impl Sink for () {
    fn frame(&mut self, _: u64, _: &[u32]) {}
    fn audio(&mut self, _: u64, _: [i16; 2]) {}
}

pub enum ArcadeMachine {
    TestBoard(test_board::TestBoard),
}

impl ArcadeMachine {
    #[must_use]
    pub const fn game(&self) -> &'static GameDef {
        match self {
            Self::TestBoard(_) => &test_board::GAME,
        }
    }
    #[must_use]
    pub const fn now(&self) -> Time {
        match self {
            Self::TestBoard(board) => Time::arcade(board.now),
        }
    }
    #[must_use]
    pub fn nvram(&self) -> &[u8] {
        match self {
            Self::TestBoard(board) => &board.state.nvram,
        }
    }
    #[must_use]
    pub const fn inputs(&self) -> CabinetInput {
        match self {
            Self::TestBoard(board) => board.state.input,
        }
    }
    pub(crate) const fn params(&self) -> &Parameters {
        match self {
            Self::TestBoard(board) => &board.params,
        }
    }
    pub(crate) fn set_inputs(&mut self, inputs: CabinetInput) -> Result<(), StateError> {
        if !inputs.valid() {
            return Err(StateError::InvalidScalar);
        }
        match self {
            Self::TestBoard(board) => board.state.input = inputs,
        }
        Ok(())
    }
    pub(crate) fn reset(&mut self) {
        match self {
            Self::TestBoard(board) => board.reset(),
        }
    }
    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        match self {
            Self::TestBoard(board) => board.advance(exec, sink),
        }
    }
}
