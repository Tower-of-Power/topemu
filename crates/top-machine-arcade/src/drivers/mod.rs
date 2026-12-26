// SPDX-License-Identifier: MPL-2.0
//! Closed board dispatch. Select the driver once per interval.

pub mod cps1;
pub mod model1;
pub mod test_board;

use crate::Parameters;
use top_arcade::{CabinetInput, DipBank, DipSetting, DipSwitch, DriverRegistry, GameDef};
use top_core::{Exec, Execution};
use top_state::StateError;
use top_time::Time;

pub const MACHINE_TAG: [u8; 4] = *b"ARCD";

macro_rules! switch {
    ($key:literal,$bit:literal) => {
        DipSwitch {
            key: $key,
            mask: 1 << $bit,
            default: 1 << $bit,
            settings: &[
                DipSetting {
                    key: "off",
                    bits: 1 << $bit,
                },
                DipSetting { key: "on", bits: 0 },
            ],
        }
    };
}
const SWITCH_BANK: DipBank = DipBank {
    switches: &[
        switch!("sw1", 0),
        switch!("sw2", 1),
        switch!("sw3", 2),
        switch!("sw4", 3),
        switch!("sw5", 4),
        switch!("sw6", 5),
        switch!("sw7", 6),
        switch!("sw8", 7),
    ],
};

pub static REGISTRY: DriverRegistry = DriverRegistry {
    games: &[
        test_board::GAME,
        cps1::FFIGHT,
        cps1::SF2,
        cps1::SF2EE,
        cps1::SF2UE,
        cps1::SF2CE,
    ],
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

#[allow(clippy::large_enum_variant)] // Keep the existing inline test board.
pub enum ArcadeMachine {
    TestBoard(test_board::TestBoard),
    Cps1(alloc::boxed::Box<cps1::Cabinet>),
    Model1(alloc::boxed::Box<model1::Cabinet>),
}

impl ArcadeMachine {
    #[must_use]
    pub const fn game(&self) -> &'static GameDef {
        match self {
            Self::TestBoard(_) => &test_board::GAME,
            Self::Cps1(c) => c.game,
            Self::Model1(c) => c.game,
        }
    }
    #[must_use]
    pub const fn now(&self) -> Time {
        match self {
            Self::TestBoard(board) => Time::arcade(board.now),
            Self::Cps1(c) => Time::arcade(c.board.tick()),
            Self::Model1(c) => Time::arcade(c.board.tick()),
        }
    }
    #[must_use]
    pub fn frame_rgb(&self) -> Option<&[u8]> {
        match self {
            Self::TestBoard(_) => None,
            Self::Cps1(c) => Some(c.board.frame_rgb()),
            Self::Model1(c) => Some(c.board.frame_rgb()),
        }
    }
    #[must_use]
    pub fn nvram(&self) -> &[u8] {
        match self {
            Self::TestBoard(board) => &board.state.nvram,
            Self::Cps1(_) => &[],
            Self::Model1(c) => c.board.battery(),
        }
    }
    #[must_use]
    pub fn eeprom(&self) -> Option<&[u8]> {
        match self {
            Self::Model1(c) => Some(c.board.eeprom()),
            _ => None,
        }
    }
    #[must_use]
    pub fn inputs(&self) -> CabinetInput {
        match self {
            Self::TestBoard(board) => board.state.input,
            Self::Cps1(c) => c.inputs(),
            Self::Model1(c) => c.inputs(),
        }
    }
    pub(crate) const fn params(&self) -> &Parameters {
        match self {
            Self::TestBoard(board) => &board.params,
            Self::Cps1(c) => &c.params,
            Self::Model1(c) => &c.params,
        }
    }
    pub(crate) fn set_inputs(&mut self, inputs: CabinetInput) -> Result<(), StateError> {
        if !inputs.valid() {
            return Err(StateError::InvalidScalar);
        }
        match self {
            Self::TestBoard(board) => board.state.input = inputs,
            Self::Cps1(c) => c.set_inputs(inputs),
            Self::Model1(c) => c.set_inputs(inputs),
        }
        Ok(())
    }
    pub(crate) fn reset(&mut self) {
        match self {
            Self::TestBoard(board) => board.reset(),
            Self::Cps1(c) => c.board.reset(),
            Self::Model1(c) => c.board.reset(),
        }
    }
    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        match self {
            Self::TestBoard(board) => board.advance(exec, sink),
            Self::Cps1(c) => c.advance(exec, sink),
            Self::Model1(c) => c.advance(exec, sink),
        }
    }
}
