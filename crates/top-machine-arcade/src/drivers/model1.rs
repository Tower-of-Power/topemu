// SPDX-License-Identifier: MPL-2.0
//! # Model 1 single-cabinet adapter
//!
//! ## Overview and ports
//! The first I/O PCB samples P/Q/R or three switch banks at 8001..8003
//! and the selected ADC bank at C000..C003. The board owns polarity,
//! execution of all five TGP programs and scanout.
//!
//! ## Behaviour and quirks
//! 1. P0..4 select coin 1/2, test, service and start. The two-player
//!    panel adds P5 start and Q/R controls. On the driving panel buttons
//!    1..4 are the views and 5/6 are downshift/upshift.
//! 2. Analog changes take effect at the published cut. A digital change
//!    leaves converter levels alone. Only board pins enter snapshots.
//! 3. The 64 KiB battery and 128-byte I/O EEPROM are independent. Only a
//!    fresh racing cabinet takes the declared EEPROM seed.
//!
//! ## Known unknowns
//! These two synthetic socket layouts exercise the vr and vf wiring outside
//! the registry. U-5774 and the missing member inventory block admission.
//! EEPROM durations are diagnostic stimuli pending U-5762.
//!
//! ## References
//! - docs/research/model1/README.md:75-96,184-230,241-300,437-443 (single-source).
//! - docs/research/model1/plan.md:92-108,146-193.
//! - crates/top-arcade-model1/src/tests.rs:15-20 (synthetic durations).

use crate::{Parameters, Sink, state::DriverConfig};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DriverInfo, GameDef,
    LoadedRegions, NvramDecl, NvramKind, PlayerInput as Player, RegionId, RomRegion, RomSetDef,
    ScreenOrientation, ScreenSpec, VisibleRect,
};
use top_arcade_model1::{
    Board, EepromTiming, Event, FRAME_TICKS, HEIGHT, Inputs, MASTER_HZ, Regions, WIDTH,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Model1,
    epoch: 1,
    clock: ClockRatio::new(MASTER_HZ as u64, 1),
    screen: ScreenSpec {
        width: 656,
        height: 424,
        visible: VisibleRect {
            x: 0,
            y: 0,
            width: 496,
            height: 384,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(MASTER_HZ as u64, FRAME_TICKS),
        pixel_clock: ClockRatio::new(16_000_000, 1),
    },
    dips: &[super::SWITCH_BANK; 3],
    nvram: &[
        NvramDecl {
            key: "battery",
            kind: NvramKind::BatterySram,
            length: 0x1_0000,
            erased: 0xff,
        },
        NvramDecl {
            key: "eeprom",
            kind: NvramKind::Eeprom93c46,
            length: 128,
            erased: 0xff,
        },
    ],
};

const COPRO: RegionId = RegionId::Other(1);
const COPRO_TABLE: RegionId = RegionId::Other(2);
const GEOMETRY_1: RegionId = RegionId::Other(3);
const GEOMETRY_2: RegionId = RegionId::Other(4);
const GEOMETRY_TABLES: RegionId = RegionId::Other(5);
const RASTER_TABLE: RegionId = RegionId::Other(6);
const PCM_2: RegionId = RegionId::Other(7);
const IO: RegionId = RegionId::Other(8);
const COPRO_DATA: RegionId = RegionId::Other(9);
const COMM: RegionId = RegionId::Other(10);

const fn socket(id: RegionId, length: usize) -> RomRegion {
    RomRegion {
        id,
        length,
        erased: 0,
    }
}

// Complete synthetic regions, without archive names, members or signatures.
// Both boards use the same twelve sockets. Only racing adds the final three.
const SOCKETS: &[RomRegion] = &[
    socket(RegionId::MainCpu, 0x200_0000),
    socket(RegionId::Graphics, 0x100_0000),
    socket(COPRO, 0x2000),
    socket(COPRO_TABLE, 0x4_0000),
    socket(GEOMETRY_1, 0x2000),
    socket(GEOMETRY_2, 0x2000),
    socket(GEOMETRY_TABLES, 0x8_0000),
    socket(RASTER_TABLE, 0x2_0000),
    socket(RegionId::AudioCpu, 0xc_0000),
    socket(RegionId::Samples, 0x40_0000),
    socket(PCM_2, 0x40_0000),
    socket(IO, 0x1_0000),
    socket(COPRO_DATA, 0x20_0000),
    socket(COMM, 0x2_0000),
    socket(RegionId::NvramDefault, 128),
];

/// Unregistered diagnostic cabinet with wheel, pedals and local link RAM.
pub static RACING: GameDef = GameDef {
    title: "Model 1 driving diagnostics",
    driver: &DRIVER,
    set: &RomSetDef {
        regions: SOCKETS,
        ..RomSetDef::empty("model1_driving_diagnostics")
    },
};

/// Unregistered diagnostic cabinet with two three-button panels.
pub static FIGHTING: GameDef = GameDef {
    title: "Model 1 two-player diagnostics",
    driver: &DRIVER,
    set: &RomSetDef {
        regions: SOCKETS.split_at(12).0,
        ..RomSetDef::empty("model1_two_player_diagnostics")
    },
};

#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
enum Panel {
    Driving = 1,
    TwoPlayer = 2,
}

impl Panel {
    fn for_game(game: &GameDef) -> Result<Self, StateError> {
        if core::ptr::eq(game, &raw const RACING) {
            Ok(Self::Driving)
        } else if core::ptr::eq(game, &raw const FIGHTING) {
            Ok(Self::TwoPlayer)
        } else {
            Err(StateError::Identity)
        }
    }

    fn regions(self, rom: &LoadedRegions) -> Result<Regions, StateError> {
        let get = |id| rom.get(id).map(Box::from).ok_or(StateError::Identity);
        let driving = self == Self::Driving;
        let eeprom_seed = rom
            .get(RegionId::NvramDefault)
            .map(<[u8; 128]>::try_from)
            .transpose()
            .map_err(|_| StateError::Identity)?;
        Ok(Regions {
            main: get(RegionId::MainCpu)?,
            polygons: get(RegionId::Graphics)?,
            copro_program: get(COPRO)?,
            copro_table: get(COPRO_TABLE)?,
            copro_data: driving.then(|| get(COPRO_DATA)).transpose()?,
            geometry: [get(GEOMETRY_1)?, get(GEOMETRY_2)?],
            geometry_tables: get(GEOMETRY_TABLES)?,
            raster_table: get(RASTER_TABLE)?,
            sound: get(RegionId::AudioCpu)?,
            samples: [get(RegionId::Samples)?, get(PCM_2)?],
            io: get(IO)?,
            comm: driving.then(|| get(COMM)).transpose()?,
            eeprom_seed,
        })
    }
}

/// Instantaneous, unscaled ADC readings in wheel, accelerator and brake order.
pub type DrivingInputs = [u8; 3];
pub const REST: DrivingInputs = [0x80, 0x30, 0x30];

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) game: &'static GameDef,
    panel: Panel,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: [u8; 3],
        battery: Option<&[u8]>,
        eeprom: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        let panel = Panel::for_game(game)?;
        if !regions.matches_regions(game.set.regions) {
            return Err(StateError::Identity);
        }
        let timing = EepromTiming {
            write: 400,
            erase: 800,
            write_all: 1200,
            erase_all: 1600,
        };
        let mut board =
            Board::new(panel.regions(regions)?, dips, timing).map_err(|_| StateError::Identity)?;
        board.mount_saves(battery, eeprom)?;
        let mut cabinet = Box::new(Self {
            params: Parameters::new(
                &DRIVER,
                &dips,
                regions,
                DriverConfig::Model1(*board.config(), panel as u8),
            ),
            board,
            game,
            panel,
            pixels: vec![0; WIDTH * HEIGHT].into(),
        });
        if panel == Panel::Driving {
            cabinet.set_driving_inputs(REST)?;
        }
        Ok(cabinet)
    }

    #[must_use]
    pub fn driving_inputs(&self) -> Option<DrivingInputs> {
        let [wheel, accelerator, brake, ..] = self.board.inputs().analog;
        (self.panel == Panel::Driving).then_some([wheel, accelerator, brake])
    }

    pub(crate) fn set_driving_inputs(&mut self, axes: DrivingInputs) -> Result<(), StateError> {
        if self.panel != Panel::Driving {
            return Err(StateError::InvalidScalar);
        }
        let mut pins = self.board.inputs();
        pins.analog[..3].copy_from_slice(&axes);
        self.board.set_inputs(pins);
        Ok(())
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let switches = held.switches.bits;
        let [one, two, ..] = held.players;
        let mut p = (switches & (Switch::COIN1 | Switch::COIN2))
            | (u8::from(switches & Switch::TEST != 0) << 2)
            | (u8::from(switches & Switch::SERVICE1 != 0) << 3)
            | (u8::from(one.bits & Player::START != 0) << 4);
        let pressed = match self.panel {
            Panel::Driving => {
                let buttons = ((one.bits & Player::BUTTONS) >> 4).to_le_bytes()[0];
                p |= (buttons & 7) << 5;
                [p, ((buttons >> 3) & 1) | (buttons & 0x30), 0]
            }
            Panel::TwoPlayer => {
                p |= u8::from(two.bits & Player::START != 0) << 5;
                [p, player_pins(one), player_pins(two)]
            }
        };
        self.board.set_inputs(Inputs {
            pressed,
            ..self.board.inputs()
        });
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let [p, q, r] = self.board.inputs().pressed;
        let mut held = CabinetInput::IDLE;
        held.switches.bits = (p & 3)
            | (u8::from(p & 4 != 0) * Switch::TEST)
            | (u8::from(p & 8 != 0) * Switch::SERVICE1);
        held.players[0].bits = u16::from(p & 0x10 != 0) * Player::START;
        match self.panel {
            Panel::Driving => {
                let buttons = (p >> 5) | ((q & 1) << 3) | (q & 0x30);
                held.players[0].bits |= u16::from(buttons) << 4;
            }
            Panel::TwoPlayer => {
                held.players[1].bits = u16::from(p & 0x20 != 0) * Player::START;
                for (player, pins) in held.players.iter_mut().zip([q, r]) {
                    player.bits |= u16::from(pins & 7) << 4;
                    for (bit, mask) in DIRECTIONS {
                        if pins & bit != 0 {
                            player.bits |= mask;
                        }
                    }
                }
            }
        }
        held
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let before = self.board.tick();
        let target = exec.target();
        while self.board.tick() < target {
            let now = self.board.tick();
            let span = (target - now).min(FRAME_TICKS - now % FRAME_TICKS);
            self.board.advance(span, |cut, event| {
                if let Event::Stereo(sample) = event {
                    sink.audio(cut - 1, sample);
                }
            });
            if self.board.tick() % FRAME_TICKS == 0 {
                for (pixel, rgb) in self
                    .pixels
                    .iter_mut()
                    .zip(self.board.frame_rgb().chunks_exact(3))
                {
                    *pixel = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
                }
                sink.frame(self.board.tick() - 1, &self.pixels);
            }
        }
        if target > before {
            exec.note_commit(0, target - 1);
            exec.count(|c| c.masters[0].steps += target - before);
        }
    }
}

const DIRECTIONS: [(u8, u16); 4] = [
    (0x10, Player::DOWN),
    (0x20, Player::UP),
    (0x40, Player::RIGHT),
    (0x80, Player::LEFT),
];

fn player_pins(player: Player) -> u8 {
    let mut pins = (player.bits >> 4).to_le_bytes()[0] & 7;
    for (bit, mask) in DIRECTIONS {
        if player.bits & mask != 0 {
            pins |= bit;
        }
    }
    pins
}
