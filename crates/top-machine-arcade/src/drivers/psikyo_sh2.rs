// SPDX-License-Identifier: MPL-2.0
//! Single-screen Psikyo SH-2 cabinets on the PS3-V1 and PS5 boards.
//!
//! # Behaviour and quirks
//! 1. Logical switches map to the closed contacts of the JAMMA harness. The
//!    port inverts them, see `top_arcade_psikyo_sh2::Contacts`. Strikers 1945
//!    II and Space Bomber have two buttons, Sol Divide has three and Daraku
//!    four. Gunbird 2 and Strikers 1945 III have three. The lines of the
//!    others stay open. Single-source \[1].
//! 2. The region pads are a solder option. They are a switch of the driver
//!    here, with the export setting as the default, and part of the identity.
//!    The program of the Korean Sol Divide ignores them. The games of PS5
//!    know two international versions, and the two titles number them in
//!    opposite orders. Single-source \[1].
//! 3. A kept EEPROM takes precedence over the factory image of the set. The
//!    program decides whether the contents are valid (U-6530). Sol Divide has
//!    no published image and starts from zeros, as in the comparison.
//! 4. Sol Divide and Daraku use an upright monitor. That of the others is
//!    turned: the left side of the scanned picture is the bottom of the
//!    displayed one. Single-source \[1].
//! 5. One speaker, so both channels of the output carry the same samples.
//! 6. Daraku fits U16 and the games of PS5 fit U1. Its bytes follow those of
//!    the program in their region and go to the auxiliary ROM of the board.
//!
//! # Known unknowns
//! U-6500 covers the raster, U-6522 the speaker, U-6530 the EEPROM and U-6533 the contacts.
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

/// The pads of a game with two international versions.
const fn international(a: u8, b: u8) -> [DipSetting; 3] {
    [
        DipSetting {
            key: "japan",
            bits: 0,
        },
        DipSetting {
            key: "international_a",
            bits: a,
        },
        DipSetting {
            key: "international_b",
            bits: b,
        },
    ]
}

pub const GUNBIRD2_DIPS: DipBank = DipBank {
    switches: &[DipSwitch {
        key: "psikyo_region",
        mask: 3,
        default: 2,
        settings: &international(1, 2),
    }],
};

pub const S1945III_DIPS: DipBank = DipBank {
    switches: &[DipSwitch {
        key: "psikyo_region",
        mask: 3,
        default: 1,
        settings: &international(2, 1),
    }],
};

pub const EEPROM_LEN: usize = 256;

/// Bytes of the two program ROMs. Those of the auxiliary one follow them in
/// the region.
const PROGRAM_LEN: usize = 0x10_0000;

pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::PsikyoSh2,
    epoch: 2,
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

/// The same board in a cabinet with an upright monitor.
pub const LANDSCAPE: DriverInfo = DriverInfo {
    screen: ScreenSpec {
        orientation: ScreenOrientation::Rot0,
        ..DRIVER.screen
    },
    ..DRIVER
};

/// The two titles of PS5 differ in their region pads.
pub const GUNBIRD2_DRIVER: DriverInfo = DriverInfo {
    dips: &[GUNBIRD2_DIPS],
    ..DRIVER
};

pub const S1945III_DRIVER: DriverInfo = DriverInfo {
    dips: &[S1945III_DIPS],
    ..DRIVER
};

pub const S1945II: GameDef = GameDef {
    title: "Strikers 1945 II",
    driver: &DRIVER,
    set: &sets::S1945II,
};

pub const SOLDIVID: GameDef = GameDef {
    title: "Sol Divide: Sword of Darkness",
    driver: &LANDSCAPE,
    set: &sets::SOLDIVID,
};

pub const SOLDIVIDK: GameDef = GameDef {
    title: "Sol Divide: Sword of Darkness (Korea)",
    driver: &LANDSCAPE,
    set: &sets::SOLDIVIDK,
};

pub const DARAKU: GameDef = GameDef {
    title: "Daraku Tenshi: The Fallen Angels",
    driver: &LANDSCAPE,
    set: &sets::DARAKU,
};

pub const SBOMBER: GameDef = GameDef {
    title: "Space Bomber (version B)",
    driver: &DRIVER,
    set: &sets::SBOMBER,
};

pub const SBOMBERA: GameDef = GameDef {
    title: "Space Bomber",
    driver: &DRIVER,
    set: &sets::SBOMBERA,
};

pub const GUNBIRD2: GameDef = GameDef {
    title: "Gunbird 2",
    driver: &GUNBIRD2_DRIVER,
    set: &sets::GUNBIRD2,
};

pub const GUNBIRD2A: GameDef = GameDef {
    title: "Gunbird 2 (set 2)",
    driver: &GUNBIRD2_DRIVER,
    set: &sets::GUNBIRD2A,
};

pub const S1945III: GameDef = GameDef {
    title: "Strikers 1945 III",
    driver: &S1945III_DRIVER,
    set: &sets::S1945III,
};

/// A synthetic cabinet for tests without media. The registry does not list
/// it. See [`sets::DIAGNOSTIC`].
pub const DIAGNOSTIC: GameDef = GameDef {
    title: "Psikyo SH-2 Diagnostic",
    driver: &DRIVER,
    set: &sets::DIAGNOSTIC,
};

/// Logical bit of a key, and its line for players 1 and 2.
type Key = (u16, [u32; 2]);

const STICK: [Key; 5] = [
    (Player::UP, Contacts::UP),
    (Player::DOWN, Contacts::DOWN),
    (Player::LEFT, Contacts::LEFT),
    (Player::RIGHT, Contacts::RIGHT),
    (Player::START, Contacts::START),
];

static JOYSTICK: [Key; 3] = [
    (0x10, Contacts::BUTTON_1),
    (0x20, Contacts::BUTTON_2),
    (0x40, Contacts::BUTTON_3),
];

static FOUR_BUTTONS: [Key; 4] = [
    (0x10, Contacts::BUTTON_1),
    (0x20, Contacts::BUTTON_2),
    (0x40, Contacts::DARAKU_BUTTON_3),
    (0x80, Contacts::DARAKU_BUTTON_4),
];

const CABINET: [(u8, u32); 4] = [
    (Switch::COIN1, Contacts::COIN_1),
    (Switch::COIN2, Contacts::COIN_2),
    (Switch::SERVICE1, Contacts::SERVICE),
    (Switch::TEST, Contacts::TEST),
];

/// The board of a set and the buttons that its harness connects.
fn wiring(game: &GameDef) -> (Profile, &'static [Key]) {
    match game.set.parent.unwrap_or(game.set.set_name) {
        "soldivid" => (Profile::S1945II, &JOYSTICK),
        "daraku" => (Profile::DARAKU, &FOUR_BUTTONS),
        "gunbird2" | "s1945iii" => (Profile::GUNBIRD2, &JOYSTICK),
        _ => (Profile::S1945II, &JOYSTICK[..2]),
    }
}

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) game: &'static GameDef,
    buttons: &'static [Key],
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
        let (program, auxiliary) = regions
            .get(RegionId::MainCpu)
            .and_then(|main| main.split_at_checked(PROGRAM_LEN))
            .ok_or(StateError::Identity)?;
        let (profile, buttons) = wiring(game);
        let board = Board::new(
            profile,
            Media {
                program: program.into(),
                auxiliary: auxiliary.into(),
                graphics: get(RegionId::Graphics)?,
                samples: get(RegionId::Samples)?,
            },
            seed,
            Region::from_pads(dips).ok_or(StateError::InvalidScalar)?,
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
            buttons,
            pixels: vec![0; usize::from(WIDTH) * usize::from(LINES)].into(),
        }))
    }

    fn keys(&self) -> impl Iterator<Item = &'static Key> {
        STICK.iter().chain(self.buttons)
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let closed = self.board.contacts().closed;
        let mut held = CabinetInput::IDLE;
        for &(bit, lines) in self.keys() {
            for (player, line) in held.players.iter_mut().zip(lines) {
                if closed & line != 0 {
                    player.bits |= bit;
                }
            }
        }
        for (bit, line) in CABINET {
            if closed & line != 0 {
                held.switches.bits |= bit;
            }
        }
        held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let mut closed = 0;
        for &(bit, lines) in self.keys() {
            for (player, line) in held.players.iter().zip(lines) {
                if player.bits & bit != 0 {
                    closed |= line;
                }
            }
        }
        for (bit, line) in CABINET {
            if held.switches.bits & bit != 0 {
                closed |= line;
            }
        }
        self.board.set_contacts(Contacts { closed });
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
            self.board.run_to(stop);
            for &(at, sample) in self.board.samples() {
                sink.audio(at, sample);
            }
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
}
