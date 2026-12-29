// SPDX-License-Identifier: MPL-2.0
//! Closed board dispatch. Select the driver once per interval.

pub mod atomiswave;
pub mod cps1;
pub mod cps2;
pub mod cps3;
pub mod frogger;
pub mod model1;
pub mod naomi;
pub mod system32;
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
        cps1::SF2HF,
        cps1::SF2RB,
        cps1::SF2M4,
        cps1::SF2M5,
        cps1::SF2M6,
        cps1::SF2M7,
        cps1::SF2YYC,
        cps1::SF2KORYU,
        cps2::GAME,
        cps2::SSF2,
        cps2::SSF2U,
        cps2::SSF2T,
        cps2::SFA,
        cps2::SFA2,
        cps2::SFA3,
        cps2::VSAV,
        cps2::MVSC,
        cps2::XMVSF,
        cps2::MSH,
        cps2::DSTLK,
        cps2::AVSP,
        cps2::DDSOM,
        cps2::DDTOD,
        cps2::PROGEAR,
        cps2::NINETEEN_XX,
        cps2::NINETEEN_44,
        cps2::GIGAWING,
        cps2::SPF2T,
        cps2::SSF2UD,
        cps2::PROGEARUD,
        cps3::TEST,
        cps3::SFIII3,
        cps3::SFIII3N,
        cps3::JOJOBA,
        cps3::JOJOBAR1,
        frogger::GAME,
        frogger::SEGA_1,
        frogger::SEGA_2,
        frogger::DIAGNOSTIC,
        system32::RADM,
        system32::SPIDMAN,
        system32::SPIDMANU,
        system32::HOLO,
        atomiswave::DIAGNOSTIC_GAME,
        naomi::DIAGNOSTIC_GAME,
    ],
    auxiliary: &[
        top_arcade::romset::cps2::TEST_DEVICE,
        top_arcade::romset::cps2::QSOUND,
        atomiswave::AWBIOS_DIAGNOSTIC,
        naomi::NAOMI_BIOS_DIAGNOSTIC,
    ],
};

/// Times are ticks since power-on. Pixels are opaque `0xAARRGGBB` in
/// raster order before rotation. Audio is signed stereo PCM.
pub trait Sink {
    fn frame(&mut self, tick: u64, pixels: &[u32]);
    /// Full surface with a variable active width starting at column zero.
    fn frame_with_width(&mut self, tick: u64, pixels: &[u32], _width: u16) {
        self.frame(tick, pixels);
    }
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
    Cps2(alloc::boxed::Box<cps2::Cabinet>),
    Cps3(alloc::boxed::Box<cps3::Cabinet>),
    Frogger(alloc::boxed::Box<frogger::Frogger>),
    System32(alloc::boxed::Box<system32::Cabinet>),
    Model1(alloc::boxed::Box<model1::Cabinet>),
    Atomiswave(alloc::boxed::Box<atomiswave::Cabinet>),
    Naomi(alloc::boxed::Box<naomi::Cabinet>),
}

impl ArcadeMachine {
    #[must_use]
    pub const fn game(&self) -> &'static GameDef {
        match self {
            Self::TestBoard(_) => &test_board::GAME,
            Self::Cps1(c) => c.game,
            Self::Cps2(c) => c.game,
            Self::Cps3(_) => &cps3::TEST,
            Self::Frogger(c) => c.game,
            Self::System32(c) => c.game,
            Self::Model1(c) => c.game,
            Self::Atomiswave(c) => c.game,
            Self::Naomi(c) => c.game,
        }
    }
    #[must_use]
    pub const fn now(&self) -> Time {
        match self {
            Self::TestBoard(board) => Time::arcade(board.now),
            Self::Cps1(c) => Time::arcade(c.board.tick()),
            Self::Cps2(c) => Time::arcade(c.board.tick()),
            Self::Cps3(c) => Time::arcade(c.board.tick()),
            Self::Frogger(c) => Time::arcade(c.board.tick()),
            Self::System32(c) => Time::arcade(c.board.tick()),
            Self::Model1(c) => Time::arcade(c.board.tick()),
            Self::Atomiswave(c) => Time::arcade(c.tick()),
            Self::Naomi(c) => Time::arcade(c.tick()),
        }
    }
    #[must_use]
    pub fn frame_rgb(&self) -> Option<&[u8]> {
        match self {
            Self::TestBoard(_) => None,
            Self::Cps1(c) => Some(c.board.frame_rgb()),
            Self::Cps2(c) => Some(c.board.frame_rgb()),
            Self::Cps3(c) => Some(c.board.frame_rgb()),
            Self::Frogger(c) => Some(c.board.frame_rgb()),
            Self::System32(c) => Some(c.board.frame_rgb()),
            Self::Model1(c) => Some(c.board.frame_rgb()),
            Self::Atomiswave(c) => Some(c.frame_rgb()),
            Self::Naomi(c) => Some(c.frame_rgb()),
        }
    }
    #[must_use]
    pub fn nvram(&self) -> &[u8] {
        match self {
            Self::TestBoard(board) => &board.state.nvram,
            Self::Cps1(_) | Self::Frogger(_) => &[],
            Self::Cps2(c) => c.board.nvram(),
            Self::Cps3(c) => c.board.settings(),
            Self::System32(c) => c.board.eeprom(),
            Self::Model1(c) => c.board.battery(),
            Self::Atomiswave(c) => c.sram(),
            Self::Naomi(c) => c.sram(),
        }
    }
    #[must_use]
    pub fn eeprom(&self) -> Option<&[u8]> {
        match self {
            Self::Model1(c) => Some(c.board.eeprom()),
            Self::Naomi(c) => Some(c.eeprom_main()),
            _ => None,
        }
    }
    #[must_use]
    pub fn eeprom_mie(&self) -> Option<&[u8]> {
        match self {
            Self::Naomi(c) => Some(c.eeprom_mie()),
            _ => None,
        }
    }
    #[must_use]
    pub fn inputs(&self) -> CabinetInput {
        match self {
            Self::TestBoard(board) => board.state.input,
            Self::Cps1(c) => c.inputs(),
            Self::Cps2(c) => c.inputs(),
            Self::Cps3(c) => c.inputs(),
            Self::Frogger(c) => c.input,
            Self::System32(c) => c.inputs(),
            Self::Model1(c) => c.inputs(),
            Self::Atomiswave(c) => c.inputs(),
            Self::Naomi(c) => c.inputs(),
        }
    }
    pub(crate) const fn params(&self) -> &Parameters {
        match self {
            Self::TestBoard(board) => &board.params,
            Self::Cps1(c) => &c.params,
            Self::Cps2(c) => &c.params,
            Self::Cps3(c) => &c.params,
            Self::Frogger(c) => &c.params,
            Self::System32(c) => &c.params,
            Self::Model1(c) => &c.params,
            Self::Atomiswave(c) => &c.params,
            Self::Naomi(c) => &c.params,
        }
    }
    pub(crate) fn set_inputs(&mut self, inputs: CabinetInput) -> Result<(), StateError> {
        if !inputs.valid() {
            return Err(StateError::InvalidScalar);
        }
        match self {
            Self::TestBoard(board) => board.state.input = inputs,
            Self::Cps1(c) => c.set_inputs(inputs),
            Self::Cps2(c) => c.set_inputs(inputs),
            Self::Cps3(c) => c.set_inputs(inputs),
            Self::Frogger(c) => c.set_inputs(inputs),
            Self::System32(c) => c.set_inputs(inputs),
            Self::Model1(c) => c.set_inputs(inputs),
            Self::Atomiswave(c) => c.set_inputs(inputs),
            Self::Naomi(c) => c.set_inputs(inputs),
        }
        Ok(())
    }
    pub(crate) fn reset(&mut self) {
        match self {
            Self::TestBoard(board) => board.reset(),
            Self::Cps1(c) => c.board.reset(),
            Self::Cps2(c) => c.board.reset(),
            Self::Cps3(c) => c.board.reset(),
            Self::Frogger(c) => c.board.reset(),
            Self::System32(c) => c.board.reset(),
            Self::Model1(c) => c.board.reset(),
            Self::Atomiswave(c) => c.reset(),
            Self::Naomi(c) => c.reset(),
        }
    }
    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        match self {
            Self::TestBoard(board) => board.advance(exec, sink),
            Self::Cps1(c) => c.advance(exec, sink),
            Self::Cps2(c) => c.advance(exec, sink),
            Self::Cps3(c) => c.advance(exec, sink),
            Self::Frogger(c) => c.advance(exec, sink),
            Self::System32(c) => c.advance(exec, sink),
            Self::Model1(c) => c.advance(exec, sink),
            Self::Atomiswave(c) => c.advance(exec, sink),
            Self::Naomi(c) => c.advance(exec, sink),
        }
    }
}
