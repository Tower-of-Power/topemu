// SPDX-License-Identifier: MPL-2.0
//! Midway Y-Unit, T-Unit and Wolf Unit cabinets.
//!
//! ## Overview and ports
//! The board supplies xRGB555 scanout and integrated 48 kHz stereo pairs.
//! DSW is little endian. Buttons 1–6 are LP, HP, Block, LK, HK and
//! second Block (Run on Wolf). IN0 carries directions and HP/Block/HK.
//! IN1 combines the door and extra contacts on ADPCM boards. DCS moves
//! the extras to IN2, then Wolf exchanges IN1 and IN2. All are active low.
//!
//! ## Behaviour and quirks
//! 1. Y reads 6 on bits 11:8 in each MK1 response. The high nibble
//!    changes on each falling clock. The T sequence starts at 19 and
//!    shifts in the parity of bits 5:3 across the 56 sampled positions.
//!    The underlying fuse equations remain unknown.
//! 2. Wolf needs authenticated U64 media, including its programmer trailer.
//! 3. Present the active crop on the final tick of each 506 × 289 raster.
//!    A sample whose deadline equals the cut belongs to the next interval.
//!
//! ## Known unknowns
//! U-6460 (sync), U-6480 (missing MK3 PIC), U-6482 (PAL equations).
//!
//! ## References
//! Single-source, MAME 7713cf7196a5f412c206117ce2c0d01320e5379f,
//! src/mame/williams/midyunit.cpp:855–955, midtunit.cpp:89–291,630,
//! midwunit.cpp:136–232,647, `midyunit_m.cpp:445–454`, `midtunit_m.cpp:105–115`.
//! docs/research/midway-mk/README.md:201–207,291–295,352–355,378.

use super::{ArcadeMachine, REGISTRY, Sink};
use crate::{Parameters, state::DriverConfig};
use alloc::{boxed::Box, sync::Arc, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, GameDef, LoadedRegions, PlayerInput,
    RegionId, romset::midway as sets,
};
use top_arcade_midway::{
    Board, FRAME_TICKS, HEIGHT, Inputs, MASTER_HZ, Regions, TUnitBoard, WIDTH, WolfUnitBoard,
    YUnitBoard,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

const _: () = assert!(sets::GRID_HZ == MASTER_HZ && sets::RASTER_TICKS == FRAME_TICKS);

macro_rules! game {
    ($name:ident, $title:literal, $driver:ident) => {
        pub const $name: GameDef = GameDef {
            title: $title,
            set: &sets::$name,
            driver: &sets::$driver,
        };
    };
}

game!(MKLA4, "Mortal Kombat (rev 4.0)", Y_UNIT);
game!(MK, "Mortal Kombat (rev 5.0)", T_ADPCM);
game!(MK2, "Mortal Kombat II (rev L3.1)", T_DCS);
game!(MK3, "Mortal Kombat 3 (rev 2.1)", WOLF_UNIT);
game!(UMK3, "Ultimate Mortal Kombat 3 (rev 1.2)", WOLF_UNIT);

// These discriminants are part of the machine fingerprint.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Wiring {
    Y = 0,
    TAdpcm = 1,
    TDcs = 2,
    Wolf = 3,
}

impl Wiring {
    pub(crate) fn pins(self, held: CabinetInput, dips: u16) -> Inputs {
        let sw = held.switches.bits;
        let mut door = u16::from(sw & (Switch::COIN1 | Switch::COIN2))
            | (u16::from(sw & Switch::TILT != 0) << 3)
            | (u16::from(sw & Switch::TEST != 0) << 4)
            | (u16::from(sw & Switch::SERVICE1 != 0) << 6)
            | (u16::from(sw & Switch::COIN3 != 0) << if self == Self::Y { 8 } else { 7 })
            | (u16::from(self != Self::Y && sw & Switch::COIN4 != 0) << 8);
        let mut sticks = 0;
        let mut extra = 0;
        for (i, player) in held.players[..2].iter().enumerate() {
            let b = player.bits;
            let actions = b >> 4;
            sticks |= ((b & 15) | ((actions & 6) << 3) | ((actions & 16) << 2)) << (8 * i);
            door |= u16::from(b & PlayerInput::START != 0) << (2 + 3 * i);
            let low = (actions & 1) | ((actions >> 2) & 2);
            let sixth = (actions >> 5) & 1;
            if matches!(self, Self::Y | Self::TAdpcm) {
                door |= low << [12, 9][i] | sixth << [15, 11][i];
            } else {
                extra |= (low | sixth << 2) << (4 * i);
            }
        }
        let ports = if self == Self::Wolf {
            [!sticks, !extra, !door]
        } else {
            [!sticks, !door, !extra]
        };
        Inputs { ports, dips }
    }
}

fn y_responses() -> [u16; 23] {
    // Pack the variable D15..12 levels in clock order, first nibble at the top.
    let levels = 0x04fa_029c_e878_89d6_bdef_7ba3_u128;
    core::array::from_fn(|i| {
        (u16::from((levels >> (4 * (22 - i))).to_le_bytes()[0] & 15) << 12) | 0x0600
    })
}

fn t_responses() -> [u8; 56] {
    let mut code = 19u8;
    core::array::from_fn(|_| {
        let output = code;
        code = ((code << 1) & 63) | u8::from((code >> 3).count_ones() & 1 != 0);
        output
    })
}

pub struct Cabinet<B> {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    pub(crate) board: B,
    pub(crate) held: CabinetInput,
    wiring: Wiring,
    dips: u16,
    pub(crate) rgb: Box<[u8]>,
    pixels: Box<[u32]>,
}

/// Only the original Wolf set lacks a verified U64 (U-6480).
#[must_use]
pub fn inventory_only(game: &GameDef) -> bool {
    game.driver.board_id == BoardId::MidwayWolfUnit
        && game
            .set
            .entries
            .iter()
            .any(|e| e.region == sets::PIC && e.flags.contains(top_arcade::RomFlags::NO_DUMP))
}

pub(crate) fn mount(
    game: &'static GameDef,
    regions: &LoadedRegions,
    dips: [u8; 2],
    kept: Option<&[u8]>,
) -> Result<ArcadeMachine, StateError> {
    // A public caller cannot relabel an unverified image as a registered set.
    let game = REGISTRY.game(game.set.set_name).unwrap_or(game);
    let layout = REGISTRY
        .resolve(game.set)
        .map_err(|_| StateError::Identity)?;
    if inventory_only(game) || !regions.assembled_from(&layout) {
        return Err(StateError::Identity);
    }
    let get = |id| regions.get(id).map(Arc::from).ok_or(StateError::Identity);
    let rom = Regions {
        program: get(RegionId::MainCpu)?,
        graphics: get(RegionId::Graphics)?,
        sound: get(RegionId::AudioCpu)?,
    };
    let samples = regions.get(RegionId::Samples);
    macro_rules! cabinet {
        ($variant:ident, $board:expr, $wiring:ident) => {
            Ok(ArcadeMachine::$variant(Cabinet::new(
                game,
                regions,
                dips,
                kept,
                $board,
                Wiring::$wiring,
            )?))
        };
    }
    match (game.driver.board_id, samples) {
        (BoardId::MidwayYUnit, Some(oki)) => cabinet!(
            MidwayYUnit,
            YUnitBoard::new(rom, oki.into(), y_responses()),
            Y
        ),
        (BoardId::MidwayTUnit, Some(oki)) => cabinet!(
            MidwayTUnit,
            TUnitBoard::adpcm(rom, oki.into(), t_responses()),
            TAdpcm
        ),
        (BoardId::MidwayTUnit, None) => cabinet!(MidwayTUnit, TUnitBoard::new(rom), TDcs),
        (BoardId::MidwayWolfUnit, None) => {
            let pic = regions.get(sets::PIC).ok_or(StateError::Identity)?;
            if !layout.loads().iter().any(|l| {
                l.entry.region == sets::PIC
                    && l.signature.is_some_and(|s| {
                        s.length == sets::PIC_LEN && s == top_arcade::Signature::of(pic)
                    })
            }) {
                return Err(StateError::Identity);
            }
            cabinet!(
                MidwayWolfUnit,
                WolfUnitBoard::new(rom, pic).map_err(|_| StateError::Identity)?,
                Wolf
            )
        }
        _ => Err(StateError::Identity),
    }
}

impl<const M: u8> Cabinet<Board<M>> {
    fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: [u8; 2],
        kept: Option<&[u8]>,
        mut board: Board<M>,
        wiring: Wiring,
    ) -> Result<Box<Self>, StateError> {
        if kept.is_some_and(|bytes| !board.load_cmos(bytes)) {
            return Err(StateError::InvalidScalar);
        }
        let params = Parameters::new(
            game.driver,
            &dips,
            regions,
            DriverConfig::Midway(*board.config(), wiring),
        );
        let dips = u16::from_le_bytes(dips);
        let held = CabinetInput::IDLE;
        board.set_inputs(wiring.pins(held, dips));
        Ok(Box::new(Self {
            params,
            game,
            board,
            held,
            wiring,
            dips,
            rgb: vec![0; WIDTH * HEIGHT * 3].into(),
            pixels: vec![0; WIDTH * HEIGHT].into(),
        }))
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        self.held = held;
        self.board.set_inputs(self.wiring.pins(held, self.dips));
    }

    pub(crate) fn refresh(&mut self) {
        for (src, dst) in self
            .board
            .framebuffer()
            .chunks_exact(2)
            .zip(self.rgb.chunks_exact_mut(3))
        {
            let color = u16::from_le_bytes([src[0], src[1]]);
            for (shift, c) in [10, 5, 0].into_iter().zip(dst) {
                let v = ((color >> shift) & 31) as u8;
                *c = v << 3 | v >> 2;
            }
        }
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        const PERIOD: u64 = MASTER_HZ / 48_000;
        let target = exec.target();
        let before = self.board.tick();
        if target <= before {
            return;
        }
        let mut audio = before.div_ceil(PERIOD).max(1).saturating_mul(PERIOD);
        while self.board.tick() < target {
            let frame = self.game.driver.next_frame(self.board.tick());
            let end = target.min(frame.unwrap_or(u64::MAX));
            self.board.run_until(end, |pair| {
                sink.audio(audio, pair);
                audio = audio.saturating_add(PERIOD);
            });
            // The retained picture is also observable at a mid-frame save.
            self.refresh();
            if frame == Some(end) {
                for (p, rgb) in self.pixels.iter_mut().zip(self.rgb.chunks_exact(3)) {
                    *p = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
                }
                sink.frame(end - 1, &self.pixels);
            }
        }
        exec.note_commit(0, target - 1);
        exec.count(|c| c.masters[0].steps += target - before);
    }
}
