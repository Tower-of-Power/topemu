// SPDX-License-Identifier: MPL-2.0
//! Closed board dispatch. Select the driver once per interval.

pub mod atarisy2;
pub mod atomiswave;
pub mod cps1;
pub mod cps2;
pub mod cps3;
pub mod frogger;
pub mod irem_m52;
pub mod midway;
pub mod model1;
pub mod naomi;
pub mod psikyo_sh2;
pub mod system32;
pub mod test_board;
pub mod zn1_capcom;

use crate::Parameters;
use alloc::borrow::Cow;
use top_arcade::romset::{atomiswave as aw_sets, naomi::cartridges as naomi_carts};
use top_arcade::{CabinetInput, DipBank, DriverRegistry, GameDef};
use top_core::{Exec, Execution, MediaFault};
use top_state::StateError;
use top_time::Time;

pub const MACHINE_TAG: [u8; 4] = *b"ARCD";

const SWITCH_BANK: DipBank = DipBank {
    switches: &top_arcade::active_low_switches(0xff),
};

// The CP System II and III cabinets join these below.
const LISTED: DriverRegistry = DriverRegistry {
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
        cps3::TEST,
        frogger::GAME,
        frogger::SEGA_1,
        frogger::SEGA_2,
        frogger::DIAGNOSTIC,
        irem_m52::MPATROL,
        irem_m52::MPATROLW,
        irem_m52::MRANGER,
        irem_m52::DIAGNOSTIC,
        irem_m52::YARD,
        irem_m52::YARDJ,
        irem_m52::YARD85,
        irem_m52::VSYARD,
        irem_m52::VSYARDJ,
        irem_m52::VSYARDU,
        irem_m52::M58_DIAGNOSTIC,
        irem_m52::TRAVRUSA,
        irem_m52::TRAVRUSAB,
        irem_m52::TRAVRUSAB2,
        irem_m52::MOTOTOUR,
        irem_m52::MOTORACE,
        irem_m52::SHTRIDER,
        irem_m52::SHTRIDERA,
        irem_m52::SHTRIDERB,
        irem_m52::TRAVRUSA_DIAGNOSTIC,
        irem_m52::ALPHA1V,
        irem_m52::TROANGEL,
        irem_m52::NEWTANGL,
        irem_m52::M57_DIAGNOSTIC,
        system32::RADM,
        system32::SPIDMAN,
        system32::SPIDMANU,
        system32::HOLO,
        atomiswave::DIAGNOSTIC_GAME,
        aw_sets::DOLPHIN.game,
        aw_sets::DEMOFIST.game,
        aw_sets::RUMBLEF.game,
        aw_sets::KOFNW.game,
        aw_sets::KOFNWJ.game,
        aw_sets::KOV7SPRT.game,
        aw_sets::GGISUKA.game,
        aw_sets::MAXSPEED.game,
        aw_sets::VFURLONG.game,
        aw_sets::SALMANKT.game,
        aw_sets::FTSPEED.game,
        aw_sets::GGX15.game,
        aw_sets::FOTNS.game,
        aw_sets::RANGRMSN.game,
        aw_sets::SPRTSHOT.game,
        aw_sets::XTRMHUNT.game,
        aw_sets::NGBC.game,
        aw_sets::NGBCJ.game,
        aw_sets::KOFXI.game,
        aw_sets::MSLUG6.game,
        aw_sets::SAMSPTK.game,
        aw_sets::RUMBLEF2.game,
        aw_sets::ANMLBSKT.game,
        aw_sets::ANMLBSKTA.game,
        aw_sets::BLOKPONG.game,
        aw_sets::WAIDRIVE.game,
        aw_sets::XTRMHNT2.game,
        aw_sets::DIRTYPIG.game,
        aw_sets::CLAYCHAL.game,
        aw_sets::BASSCHALO.game,
        aw_sets::BASSCHAL.game,
        aw_sets::RUMBLEFP.game,
        aw_sets::RUMBLF2P.game,
        aw_sets::SUSHIBAR.game,
        naomi::DIAGNOSTIC_GAME,
        naomi_carts::VIRNBA.game,
        naomi_carts::PSTONE.game,
        naomi_carts::mask::TOYFIGHT.game,
        naomi_carts::mask::VTENNIS.game,
        naomi_carts::mask::SGTETRIS.game,
        naomi_carts::mask::VONOT.game,
        naomi_carts::mask::SLASHO.game,
        naomi_carts::mask::CSMASH.game,
        naomi_carts::mask::SPAWN.game,
        naomi_carts::mask::PUYODA.game,
        naomi_carts::mask::PSTONE2.game,
        naomi_carts::mask::CSPIKE.game,
        naomi_carts::mask::GGX.game,
        naomi_carts::mask::HMGEO.game,
        naomi::IKARUGA_GAME,
        midway::MK,
        midway::MKLA4,
        midway::MK2,
        midway::MK3,
        midway::UMK3,
        atarisy2::PAPERBOY,
        atarisy2::PAPERBOYR2,
        atarisy2::PAPERBOYR1,
        atarisy2::SSPRINT,
        atarisy2::SSPRINT3,
        atarisy2::SSPRINT1,
        atarisy2::SSPRINTG,
        atarisy2::SSPRINTG1,
        atarisy2::SSPRINTF,
        atarisy2::SSPRINTS,
        atarisy2::CSPRINT,
        atarisy2::CSPRINT2,
        atarisy2::CSPRINT1,
        atarisy2::CSPRINTG,
        atarisy2::CSPRINTG1,
        atarisy2::CSPRINTF,
        atarisy2::CSPRINTS,
        atarisy2::CSPRINTS1,
        atarisy2::SEVEN20,
        atarisy2::SEVEN20R3,
        atarisy2::SEVEN20R2,
        atarisy2::SEVEN20R1,
        atarisy2::SEVEN20G,
        atarisy2::SEVEN20GR1,
        atarisy2::APB,
        atarisy2::APB6,
        atarisy2::APB5,
        atarisy2::APB4,
        atarisy2::APB3,
        atarisy2::APB2,
        atarisy2::APB1,
        atarisy2::APBG,
        atarisy2::APBF,
        atarisy2::DIAGNOSTIC,
        psikyo_sh2::S1945II,
        psikyo_sh2::SOLDIVID,
        psikyo_sh2::SOLDIVIDK,
        psikyo_sh2::DARAKU,
        psikyo_sh2::SBOMBER,
        psikyo_sh2::SBOMBERA,
        psikyo_sh2::GUNBIRD2,
        psikyo_sh2::GUNBIRD2A,
        psikyo_sh2::S1945III,
        psikyo_sh2::DRAGNBLZ,
        psikyo_sh2::GNBARICH,
        psikyo_sh2::TGM2,
        psikyo_sh2::TGM2P,
        zn1_capcom::TS2,
        zn1_capcom::TS2U,
        zn1_capcom::TS2UA,
        zn1_capcom::TS2J,
        zn1_capcom::TS2JA,
        zn1_capcom::STARGLAD,
        zn1_capcom::STARGLADJ,
        zn1_capcom::GLPRACR,
        zn1_capcom::GLPRACRJ,
    ],
    auxiliary: &[
        top_arcade::romset::cps2::TEST_DEVICE,
        top_arcade::romset::cps2::QSOUND,
        atomiswave::AWBIOS,
        atomiswave::AWBIOS_DIAGNOSTIC,
        naomi::NAOMI,
        naomi::MIE,
        naomi::NAOMI_BIOS_DIAGNOSTIC,
        top_arcade::romset::capcom_zn::COH1000C,
    ],
};

static GAMES: [GameDef; LISTED.games.len() + cps2::GAMES.len() + cps3::GAMES.len()] =
    joined([LISTED.games, cps2::GAMES, cps3::GAMES]);

pub static REGISTRY: DriverRegistry = DriverRegistry {
    games: &GAMES,
    auxiliary: LISTED.auxiliary,
};

const fn joined<const N: usize>(lists: [&[GameDef]; 3]) -> [GameDef; N] {
    let mut games = [test_board::GAME; N];
    let (mut list, mut to) = (0, 0);
    while list < lists.len() {
        let mut from = 0;
        while from < lists[list].len() {
            let game = &lists[list][from];
            games[to] = GameDef {
                title: game.title,
                driver: game.driver,
                set: game.set,
            };
            from += 1;
            to += 1;
        }
        list += 1;
    }
    games
}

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
    IremM52(alloc::boxed::Box<irem_m52::Cabinet>),
    System32(alloc::boxed::Box<system32::Cabinet>),
    Model1(alloc::boxed::Box<model1::Cabinet>),
    Atomiswave(alloc::boxed::Box<atomiswave::Cabinet>),
    Naomi(alloc::boxed::Box<naomi::Cabinet>),
    MidwayYUnit(alloc::boxed::Box<midway::Cabinet<top_arcade_midway::YUnitBoard>>),
    MidwayTUnit(alloc::boxed::Box<midway::Cabinet<top_arcade_midway::TUnitBoard>>),
    MidwayWolfUnit(alloc::boxed::Box<midway::Cabinet<top_arcade_midway::WolfUnitBoard>>),
    AtariSystem2(alloc::boxed::Box<atarisy2::Cabinet>),
    PsikyoSh2(alloc::boxed::Box<psikyo_sh2::Cabinet>),
    Zn1Capcom(alloc::boxed::Box<zn1_capcom::Cabinet>),
}

impl ArcadeMachine {
    #[must_use]
    pub const fn game(&self) -> &'static GameDef {
        match self {
            Self::TestBoard(_) => &test_board::GAME,
            Self::Cps1(c) => c.game,
            Self::Cps2(c) => c.game,
            Self::Cps3(c) => c.game,
            Self::Frogger(c) => c.game,
            Self::IremM52(c) => c.game,
            Self::System32(c) => c.game,
            Self::Model1(c) => c.game,
            Self::Atomiswave(c) => c.game,
            Self::Naomi(c) => c.game,
            Self::MidwayYUnit(c) => c.game,
            Self::MidwayTUnit(c) => c.game,
            Self::MidwayWolfUnit(c) => c.game,
            Self::AtariSystem2(c) => c.game,
            Self::PsikyoSh2(c) => c.game,
            Self::Zn1Capcom(c) => c.game,
        }
    }
    /// The machine runs the Proved paths of its board (ADR-0076).
    #[must_use]
    pub const fn balanced(&self) -> bool {
        match self {
            Self::Cps3(c) => c.board.balanced(),
            Self::System32(c) => c.board.balanced(),
            Self::PsikyoSh2(c) => c.board.balanced(),
            Self::Atomiswave(c) => c.balanced(),
            Self::Naomi(c) => c.balanced(),
            _ => false,
        }
    }
    /// Instructions of a board with Holly that ran in the blocks it has now.
    #[cfg(test)]
    pub(crate) fn block_instructions(&self) -> u64 {
        match self {
            Self::Atomiswave(c) => c.block_instructions(),
            Self::Naomi(c) => c.block_instructions(),
            _ => 0,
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
            Self::IremM52(c) => Time::arcade(c.board.tick()),
            Self::System32(c) => Time::arcade(c.board.tick()),
            Self::Model1(c) => Time::arcade(c.board.tick()),
            Self::Atomiswave(c) => Time::arcade(c.tick()),
            Self::Naomi(c) => Time::arcade(c.tick()),
            Self::MidwayYUnit(c) => Time::arcade(c.board.tick()),
            Self::MidwayTUnit(c) => Time::arcade(c.board.tick()),
            Self::MidwayWolfUnit(c) => Time::arcade(c.board.tick()),
            Self::AtariSystem2(c) => Time::arcade(c.board.tick()),
            Self::PsikyoSh2(c) => Time::arcade(c.board.tick()),
            Self::Zn1Capcom(c) => Time::arcade(c.tick()),
        }
    }
    #[must_use]
    pub fn frame_rgb(&self) -> Option<Cow<'_, [u8]>> {
        let rgb: &[u8] = match self {
            Self::TestBoard(_) => return None,
            Self::Cps1(c) => c.board.frame_rgb(),
            Self::Cps2(c) => c.board.frame_rgb(),
            Self::Cps3(c) => c.board.frame_rgb(),
            Self::Frogger(c) => c.board.frame_rgb(),
            Self::IremM52(c) => c.board.frame_rgb(),
            Self::System32(c) => c.board.frame_rgb(),
            Self::Model1(c) => c.board.frame_rgb(),
            Self::Atomiswave(c) => c.frame_rgb(),
            Self::Naomi(c) => c.frame_rgb(),
            Self::MidwayYUnit(c) => &c.rgb,
            Self::MidwayTUnit(c) => &c.rgb,
            Self::MidwayWolfUnit(c) => &c.rgb,
            Self::AtariSystem2(c) => return Some(c.frame_rgb().into()),
            Self::PsikyoSh2(c) => c.board.frame_rgb(),
            Self::Zn1Capcom(c) => return Some(c.frame_rgb().into()),
        };
        Some(rgb.into())
    }
    #[must_use]
    pub fn nvram(&self) -> &[u8] {
        match self {
            Self::TestBoard(board) => &board.state.nvram,
            Self::Cps1(_) | Self::Frogger(_) | Self::IremM52(_) => &[],
            Self::Cps2(c) => c.board.nvram(),
            Self::Cps3(c) => c.board.settings(),
            Self::System32(c) => c.board.eeprom(),
            Self::Model1(c) => c.board.battery(),
            Self::Atomiswave(c) => c.sram(),
            Self::Naomi(c) => c.sram(),
            Self::MidwayYUnit(c) => c.board.cmos(),
            Self::MidwayTUnit(c) => c.board.cmos(),
            Self::MidwayWolfUnit(c) => c.board.cmos(),
            Self::AtariSystem2(c) => c.board.eeprom(),
            Self::PsikyoSh2(c) => c.board.eeprom(),
            Self::Zn1Capcom(c) => c.eeprom(),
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
    /// Whether the machine is a GD-ROM set that started with its game in the
    /// DIMM memory ([`naomi::retained`]).
    #[must_use]
    pub fn starts_in_dimm_memory(&self) -> bool {
        matches!(self, Self::Naomi(c) if c.starts_in_dimm_memory())
    }
    /// The serial memory of a cartridge that has one.
    #[must_use]
    pub fn cart_serial(&self) -> Option<&[u8]> {
        match self {
            Self::Naomi(c) => c.cart_serial(),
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
            Self::IremM52(c) => c.input,
            Self::System32(c) => c.inputs(),
            Self::Model1(c) => c.inputs(),
            Self::Atomiswave(c) => c.inputs(),
            Self::Naomi(c) => c.inputs(),
            Self::MidwayYUnit(c) => c.held,
            Self::MidwayTUnit(c) => c.held,
            Self::MidwayWolfUnit(c) => c.held,
            Self::AtariSystem2(c) => c.held.input,
            Self::PsikyoSh2(c) => c.inputs(),
            Self::Zn1Capcom(c) => c.inputs(),
        }
    }
    pub(crate) const fn params(&self) -> &Parameters {
        match self {
            Self::TestBoard(board) => &board.params,
            Self::Cps1(c) => &c.params,
            Self::Cps2(c) => &c.params,
            Self::Cps3(c) => &c.params,
            Self::Frogger(c) => &c.params,
            Self::IremM52(c) => &c.params,
            Self::System32(c) => &c.params,
            Self::Model1(c) => &c.params,
            Self::Atomiswave(c) => &c.params,
            Self::Naomi(c) => &c.params,
            Self::MidwayYUnit(c) => &c.params,
            Self::MidwayTUnit(c) => &c.params,
            Self::MidwayWolfUnit(c) => &c.params,
            Self::AtariSystem2(c) => &c.params,
            Self::PsikyoSh2(c) => &c.params,
            Self::Zn1Capcom(c) => &c.params,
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
            Self::IremM52(c) => c.set_inputs(inputs),
            Self::System32(c) => c.set_inputs(inputs),
            Self::Model1(c) => c.set_inputs(inputs),
            Self::Atomiswave(c) => c.set_inputs(inputs),
            Self::Naomi(c) => c.set_inputs(inputs),
            Self::MidwayYUnit(c) => c.set_inputs(inputs),
            Self::MidwayTUnit(c) => c.set_inputs(inputs),
            Self::MidwayWolfUnit(c) => c.set_inputs(inputs),
            Self::AtariSystem2(c) => c.set_inputs(inputs),
            Self::PsikyoSh2(c) => c.set_inputs(inputs),
            Self::Zn1Capcom(c) => c.set_inputs(inputs),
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
            Self::IremM52(c) => c.board.reset(),
            Self::System32(c) => c.board.reset(),
            Self::Model1(c) => c.board.reset(),
            Self::Atomiswave(c) => c.reset(),
            Self::Naomi(c) => c.reset(),
            Self::MidwayYUnit(c) => c.board.reset(),
            Self::MidwayTUnit(c) => c.board.reset(),
            Self::MidwayWolfUnit(c) => c.board.reset(),
            Self::AtariSystem2(c) => c.board.reset(),
            Self::PsikyoSh2(c) => c.board.reset(),
            Self::Zn1Capcom(c) => c.reset(),
        }
    }
    /// Why the host could not read the disc of the cabinet.
    pub(crate) fn media_fault(&self) -> Option<&MediaFault> {
        match self {
            Self::Cps3(c) => c.board.media_fault(),
            _ => None,
        }
    }
    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        match self {
            Self::TestBoard(board) => board.advance(exec, sink),
            Self::Cps1(c) => c.advance(exec, sink),
            Self::Cps2(c) => c.advance(exec, sink),
            Self::Cps3(c) => c.advance(exec, sink),
            Self::Frogger(c) => c.advance(exec, sink),
            Self::IremM52(c) => c.advance(exec, sink),
            Self::System32(c) => c.advance(exec, sink),
            Self::Model1(c) => c.advance(exec, sink),
            Self::Atomiswave(c) => c.advance(exec, sink),
            Self::Naomi(c) => c.advance(exec, sink),
            Self::MidwayYUnit(c) => c.advance(exec, sink),
            Self::MidwayTUnit(c) => c.advance(exec, sink),
            Self::MidwayWolfUnit(c) => c.advance(exec, sink),
            Self::AtariSystem2(c) => c.advance(exec, sink),
            Self::PsikyoSh2(c) => c.advance(exec, sink),
            Self::Zn1Capcom(c) => c.advance(exec, sink),
        }
    }
}
