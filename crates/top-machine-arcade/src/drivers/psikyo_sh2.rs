// SPDX-License-Identifier: MPL-2.0
//! Single-screen Psikyo SH-2 cabinets on the PS3-V1 board.
//!
//! # Behaviour and quirks
//! 1. Logical switches map to the closed contacts of the JAMMA harness. The
//!    port inverts them, see `top_arcade_psikyo_sh2::Contacts`. Strikers 1945
//!    II has two buttons. The line of the third one stays open.
//! 2. The region pad is a solder option. It is a switch of the driver here,
//!    with the export setting as the default, and it is part of the identity.
//! 3. A kept EEPROM takes precedence over the factory image of the set. The
//!    program decides whether the contents are valid (U-6530).
//! 4. The monitor is turned. The left side of the scanned picture is the
//!    bottom of the displayed one. Single-source \[1].
//! 5. The sound chip is not connected yet. The output is silence at 48 kHz,
//!    with sample n at the last tick that starts before n / 48000 s.
//!
//! # Known unknowns
//! U-6500 covers the raster, U-6530 the EEPROM and U-6533 the contacts.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §§2, 7 and its source keys.
//! - `docs/research/psikyo-sh2/plan.md` §3.

use crate::{Parameters, Sink, state::DriverConfig};
use alloc::{boxed::Box, vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DipBank, DipSetting, DipSwitch,
    DriverInfo, GameDef, LoadedRegions, NvramDecl, NvramKind, PlayerInput as Player, RegionId,
    ScreenOrientation, ScreenSpec, VisibleRect, romset::psikyo_sh2 as sets,
};
use top_arcade_psikyo_sh2::{Board, Clock, Contacts, Media, Profile, Raster, Region};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

const RASTER: Raster = Profile::S1945II.raster();
const WIDTH: u16 = 320;
const LINES: u16 = RASTER.visible_lines();
const SAMPLE_RATE: u64 = 48_000;

const WORLD: u8 = 1;

pub const DIPS: DipBank = DipBank {
    switches: &[DipSwitch {
        key: "region",
        mask: WORLD,
        default: WORLD,
        settings: &[
            DipSetting {
                key: "japan",
                bits: 0,
            },
            DipSetting {
                key: "world",
                bits: WORLD,
            },
        ],
    }],
};

pub const EEPROM_LEN: usize = 256;

pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::PsikyoSh2,
    epoch: 1,
    clock: Clock::new(RASTER).grid(),
    screen: ScreenSpec {
        width: RASTER.line_dots(),
        height: RASTER.lines(),
        visible: VisibleRect {
            x: 0,
            y: RASTER.lines() - LINES,
            width: WIDTH,
            height: LINES,
        },
        orientation: ScreenOrientation::Rot90,
        refresh: RASTER.refresh(),
        pixel_clock: ClockRatio::new(
            RASTER.line_dots() as u64 * RASTER.lines() as u64 * RASTER.refresh().numerator.get(),
            RASTER.refresh().denominator.get(),
        ),
    },
    dips: &[DIPS],
    nvram: &[NvramDecl {
        key: "eeprom",
        kind: NvramKind::Eeprom93c56,
        length: EEPROM_LEN,
        erased: 0xff,
    }],
};

pub const S1945II: GameDef = GameDef {
    title: "Strikers 1945 II",
    driver: &DRIVER,
    set: &sets::S1945II,
};

/// A synthetic cabinet for tests without media. The registry does not list
/// it. See [`sets::DIAGNOSTIC`].
pub const DIAGNOSTIC: GameDef = GameDef {
    title: "Psikyo SH-2 Diagnostic",
    driver: &DRIVER,
    set: &sets::DIAGNOSTIC,
};

/// Logical bit and contact of each direction, button and start key.
const KEYS: [(u16, u8); 7] = [
    (Player::UP, Contacts::UP),
    (Player::DOWN, Contacts::DOWN),
    (Player::LEFT, Contacts::LEFT),
    (Player::RIGHT, Contacts::RIGHT),
    (0x10, Contacts::BUTTON_1),
    (0x20, Contacts::BUTTON_2),
    (Player::START, Contacts::START),
];

const CABINET: [(u8, u8); 4] = [
    (Switch::COIN1, Contacts::COIN_1),
    (Switch::COIN2, Contacts::COIN_2),
    (Switch::SERVICE1, Contacts::SERVICE),
    (Switch::TEST, Contacts::TEST),
];

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) game: &'static GameDef,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: u8,
        kept: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        let layout = crate::REGISTRY
            .resolve(game.set)
            .map_err(|_| StateError::Identity)?;
        if !regions.assembled_from(&layout) {
            return Err(StateError::Identity);
        }
        let get = |id| regions.get(id).map(Box::from).ok_or(StateError::Identity);
        let seed: &[u8; EEPROM_LEN] = kept
            .or_else(|| regions.get(RegionId::NvramDefault))
            .ok_or(StateError::Identity)?
            .try_into()
            .map_err(|_| StateError::InvalidScalar)?;
        let board = Board::new(
            Profile::S1945II,
            Media {
                program: get(RegionId::MainCpu)?,
                auxiliary: Box::default(),
                graphics: get(RegionId::Graphics)?,
                samples: get(RegionId::Samples)?,
            },
            seed,
            if dips & WORLD == 0 {
                Region::Japan
            } else {
                Region::World
            },
        )
        .map_err(|_| StateError::Identity)?;
        Ok(Box::new(Self {
            params: Parameters::new(
                game.driver,
                &[dips],
                regions,
                DriverConfig::PsikyoSh2(*board.config()),
            ),
            board,
            game,
            pixels: vec![0; usize::from(WIDTH) * usize::from(LINES)].into(),
        }))
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let contacts = self.board.contacts();
        let mut held = CabinetInput::IDLE;
        for (player, closed) in held.players.iter_mut().zip(contacts.players) {
            for (bit, contact) in KEYS {
                if closed & contact != 0 {
                    player.bits |= bit;
                }
            }
        }
        for (bit, contact) in CABINET {
            if contacts.cabinet & contact != 0 {
                held.switches.bits |= bit;
            }
        }
        held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let mut contacts = Contacts::default();
        for (closed, player) in contacts.players.iter_mut().zip(held.players) {
            for (bit, contact) in KEYS {
                if player.bits & bit != 0 {
                    *closed |= contact;
                }
            }
        }
        for (bit, contact) in CABINET {
            if held.switches.bits & bit != 0 {
                contacts.cabinet |= contact;
            }
        }
        self.board.set_contacts(contacts);
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let target = exec.target();
        let before = self.board.tick();
        if target <= before {
            return;
        }
        while self.board.tick() < target {
            let boundary = self.game.driver.next_frame(self.board.tick());
            let stop = boundary.map_or(target, |at| at.min(target));
            self.silence(self.board.tick(), stop, sink);
            self.board.run_to(stop);
            if boundary == Some(stop) {
                for (pixel, rgb) in self
                    .pixels
                    .iter_mut()
                    .zip(self.board.frame_rgb().chunks_exact(3))
                {
                    *pixel = u32::from_be_bytes([255, rgb[0], rgb[1], rgb[2]]);
                }
                sink.frame(stop - 1, &self.pixels);
            }
        }
        exec.note_commit(0, target - 1);
        exec.count(|c| c.masters[0].steps += target - before);
    }

    /// Output samples of the ticks from `from` up to `to`.
    fn silence(&self, from: u64, to: u64, sink: &mut impl Sink) {
        let clock = u128::from(self.game.driver.clock.numerator.get());
        let rate = u128::from(SAMPLE_RATE);
        let count = |tick: u64| u128::from(tick) * rate / clock;
        for n in count(from) + 1..=count(to) {
            let at = (n * clock).div_ceil(rate) - 1;
            sink.audio(u64::try_from(at).unwrap_or(u64::MAX), [0; 2]);
        }
    }
}
