// SPDX-License-Identifier: MPL-2.0
//! Psikyo SH-2 cabinets on the PS3-V1, PS5, PS5V2 and PS4 boards.
//!
//! # Behaviour and quirks
//! 1. Logical switches map to the closed contacts of the JAMMA harness. The
//!    port inverts them, see `top_arcade_psikyo_sh2::Contacts`. Strikers 1945
//!    II and Space Bomber have two buttons, Gunbarich has one and Daraku
//!    four. The others have three. The lines without a button stay open. The
//!    sticks of TGM2 close one contact at a time. Single-source \[1].
//!    G-Taste is for one player.
//! 2. The region pads are a solder option. They are a switch of the driver
//!    here, with the export setting as the default, and part of the identity.
//!    The program of the Korean Sol Divide ignores them. The games of PS5,
//!    Dragon Blaze and Gunbarich know two international versions. Gunbird 2
//!    numbers them in the opposite order of the others. TGM2 reads the pads
//!    and ignores them, so it has no switch. Nothing is known about those of
//!    G-Taste. They stay closed here. Single-source \[1].
//! 3. A kept EEPROM takes precedence over the factory image of the set. The
//!    program decides whether the contents are valid (U-6530). Sol Divide has
//!    no published image and starts from zeros, as in the comparison.
//! 4. Sol Divide, Daraku, TGM2 and G-Taste use an upright monitor. That of
//!    the others is turned: the left side of the scanned picture is the bottom
//!    of the displayed one. TGM2 alone shows 240 lines. Single-source \[1].
//! 5. A board with one screen has one speaker, so both channels of the output
//!    carry the same samples. PS4 has a speaker for each screen: the left
//!    channel is the one below the left screen.
//! 6. Daraku fits U16 and the games of PS5 fit U1. Its bytes follow those of
//!    the program in their region and go to the auxiliary ROM of the board.
//! 7. G-Taste has a cabinet with a Mahjong panel and one with a joystick and
//!    one button. They differ in the harness, so the choice is a switch of
//!    the driver and part of the identity. The panel is the default. Its
//!    Start key is the start contact of player 1. The other 19 come from
//!    [`Cabinet::set_mahjong`]. Single-source \[1].
//! 8. Hot Debut has two upright screens next to each other and four players
//!    with four answers and Start. Each player has a coin line. There are two
//!    service switches. The picture of the driver holds both screens, the
//!    left one first, so a line of it has the dots of both. Players 1 and 2
//!    sit at the left one, 3 and 4 at the right one (U-6534). The contact for
//!    the debug menu stays open. Single-source \[1].
//!
//! # Known unknowns
//! U-6500 covers the raster, U-6522 the speaker, U-6530 the EEPROM, U-6533 the contacts and
//! U-6534 the sides of the two screens.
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
use top_arcade_psikyo_sh2::{
    Board, Clock, Contacts, Harness, Media, Profile, Raster, Region, panel,
};
use top_core::{Exec, Execution};
use top_state::{StateError, Stateful};

/// Dots of one screen.
const WIDTH: u16 = 320;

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

/// The two cabinets of G-Taste.
const WITH_PANEL: u8 = 0;
const WITH_JOYSTICK: u8 = 1;

pub const MJGTASTE_DIPS: DipBank = DipBank {
    switches: &[DipSwitch {
        key: "mjgtaste_controls",
        mask: WITH_JOYSTICK,
        default: WITH_PANEL,
        settings: &[
            DipSetting {
                key: "panel",
                bits: WITH_PANEL,
            },
            DipSetting {
                key: "joystick",
                bits: WITH_JOYSTICK,
            },
        ],
    }],
};

/// Keys of the Mahjong panel without Start, by bit: A to N, Chi, Pon, Kan,
/// Reach and Ron.
pub const MAHJONG_KEYS: u32 = panel::KEYS & !panel::START;

pub const EEPROM_LEN: usize = 256;

/// Bytes of the two program ROMs. Those of the auxiliary one follow them in
/// the region.
const PROGRAM_LEN: usize = 0x10_0000;

const fn driver(
    raster: Raster,
    orientation: ScreenOrientation,
    dips: &'static [DipBank],
) -> DriverInfo {
    let refresh = raster.refresh();
    let screens = raster.screens() as u16;
    DriverInfo {
        board_id: BoardId::PsikyoSh2,
        epoch: 2,
        clock: Clock::new(raster).grid(),
        screen: ScreenSpec {
            width: raster.line_dots() * screens,
            height: raster.lines(),
            visible: VisibleRect {
                x: 0,
                y: raster.lines() - raster.visible_lines(),
                width: WIDTH * screens,
                height: raster.visible_lines(),
            },
            orientation,
            refresh,
            pixel_clock: ClockRatio::new(
                raster.line_dots() as u64
                    * screens as u64
                    * raster.lines() as u64
                    * refresh.numerator.get(),
                refresh.denominator.get(),
            ),
        },
        dips,
        nvram: &[NvramDecl {
            key: "eeprom",
            kind: NvramKind::Eeprom93c56,
            length: EEPROM_LEN,
            erased: 0xff,
        }],
    }
}

pub const DRIVER: DriverInfo = driver(Raster::Single224, ScreenOrientation::Rot90, &[DIPS]);

/// The same board in a cabinet with an upright monitor.
pub const LANDSCAPE: DriverInfo = driver(Raster::Single224, ScreenOrientation::Rot0, &[DIPS]);

pub const GUNBIRD2_DRIVER: DriverInfo = driver(
    Raster::Single224,
    ScreenOrientation::Rot90,
    &[GUNBIRD2_DIPS],
);

/// Strikers 1945 III, and the games of Psikyo on PS5V2.
pub const S1945III_DRIVER: DriverInfo = driver(
    Raster::Single224,
    ScreenOrientation::Rot90,
    &[S1945III_DIPS],
);

pub const TGM2_DRIVER: DriverInfo = driver(Raster::Single240, ScreenOrientation::Rot0, &[]);

pub const MJGTASTE_DRIVER: DriverInfo =
    driver(Raster::Single224, ScreenOrientation::Rot0, &[MJGTASTE_DIPS]);

pub const HOTDEBUT_DRIVER: DriverInfo = driver(Raster::Dual240, ScreenOrientation::Rot0, &[]);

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

pub const DRAGNBLZ: GameDef = GameDef {
    title: "Dragon Blaze",
    driver: &S1945III_DRIVER,
    set: &sets::DRAGNBLZ,
};

pub const GNBARICH: GameDef = GameDef {
    title: "Gunbarich",
    driver: &S1945III_DRIVER,
    set: &sets::GNBARICH,
};

pub const TGM2: GameDef = GameDef {
    title: "Tetris: The Absolute - The Grand Master 2",
    driver: &TGM2_DRIVER,
    set: &sets::TGM2,
};

pub const TGM2P: GameDef = GameDef {
    title: "Tetris: The Absolute - The Grand Master 2 Plus",
    driver: &TGM2_DRIVER,
    set: &sets::TGM2P,
};

pub const MJGTASTE: GameDef = GameDef {
    title: "Mahjong G-Taste",
    driver: &MJGTASTE_DRIVER,
    set: &sets::MJGTASTE,
};

pub const HOTDEBUT: GameDef = GameDef {
    title: "Quiz de Idol! Hot Debut",
    driver: &HOTDEBUT_DRIVER,
    set: &sets::HOTDEBUT,
};

/// Monitors next to each other in the picture of this cabinet.
#[must_use]
pub const fn monitors(game: &GameDef) -> u16 {
    game.driver.screen.visible.width / WIDTH
}

/// A synthetic cabinet for tests without media. The registry does not list
/// it. See [`sets::DIAGNOSTIC`].
pub const DIAGNOSTIC: GameDef = GameDef {
    title: "Psikyo SH-2 Diagnostic",
    driver: &DRIVER,
    set: &sets::DIAGNOSTIC,
};

/// Logical bit of a key, and its line for each player. A player without the
/// key has 0.
type Key = (u16, [u64; 4]);

const fn two([first, second]: [u64; 2]) -> [u64; 4] {
    [first, second, 0, 0]
}

static STICK: [Key; 5] = [
    (Player::UP, two(Contacts::UP)),
    (Player::DOWN, two(Contacts::DOWN)),
    (Player::LEFT, two(Contacts::LEFT)),
    (Player::RIGHT, two(Contacts::RIGHT)),
    (Player::START, two(Contacts::START)),
];

/// What a Mahjong cabinet has besides the keys of [`MAHJONG_KEYS`].
static PANEL: [Key; 1] = [(Player::START, two([Contacts::panel(panel::START), 0]))];

static JOYSTICK: [Key; 3] = [
    (0x10, two(Contacts::BUTTON_1)),
    (0x20, two(Contacts::BUTTON_2)),
    (0x40, two(Contacts::BUTTON_3)),
];

static FOUR_BUTTONS: [Key; 4] = [
    (0x10, two(Contacts::BUTTON_1)),
    (0x20, two(Contacts::BUTTON_2)),
    (0x40, two(Contacts::DARAKU_BUTTON_3)),
    (0x80, two(Contacts::DARAKU_BUTTON_4)),
];

/// What each player of a PS4 cabinet has without a stick.
static START_ONLY: [Key; 1] = [(Player::START, Contacts::START_PS4)];

static ANSWERS: [Key; 4] = [
    (0x10, Contacts::ANSWERS[0]),
    (0x20, Contacts::ANSWERS[1]),
    (0x40, Contacts::ANSWERS[2]),
    (0x80, Contacts::ANSWERS[3]),
];

/// The switches of a cabinet. Those of PS4 follow the four of every board.
static CABINET: [(u8, u64); 7] = [
    (Switch::COIN1, Contacts::COIN_1),
    (Switch::COIN2, Contacts::COIN_2),
    (Switch::SERVICE1, Contacts::SERVICE),
    (Switch::TEST, Contacts::TEST),
    (Switch::COIN3, Contacts::COIN_3),
    (Switch::COIN4, Contacts::COIN_4),
    (Switch::SERVICE2, Contacts::SERVICE_2),
];

/// What a cabinet connects to its board.
pub(crate) struct Wiring {
    pub profile: Profile,
    region: Region,
    stick: &'static [Key],
    pub buttons: &'static [Key],
    switches: &'static [(u8, u64)],
    pub players: usize,
}

/// The board of a set with its pads and its harness. `None` for switches that
/// the set does not have.
pub(crate) fn wiring(game: &GameDef, dips: &[u8]) -> Option<Wiring> {
    let name = game.set.parent.unwrap_or(game.set.set_name);
    if name == "mjgtaste" {
        let joystick = Wiring {
            profile: Profile::DRAGNBLZ,
            region: Region::JAPAN,
            stick: &STICK,
            buttons: &JOYSTICK[..1],
            switches: &CABINET[..4],
            players: 1,
        };
        return match dips {
            [WITH_PANEL] => Some(Wiring {
                profile: Profile::MJGTASTE,
                stick: &PANEL,
                buttons: &[],
                ..joystick
            }),
            [WITH_JOYSTICK] => Some(joystick),
            _ => None,
        };
    }
    if name == "hotdebut" {
        return dips.is_empty().then_some(Wiring {
            profile: Profile::HOTDEBUT,
            region: Region::JAPAN,
            stick: &START_ONLY,
            buttons: &ANSWERS,
            switches: &CABINET,
            players: 4,
        });
    }
    let region = match dips {
        [] => Region::JAPAN,
        [pads] => Region::from_pads(*pads)?,
        _ => return None,
    };
    let (profile, buttons): (_, &[Key]) = match name {
        "soldivid" => (Profile::S1945II, &JOYSTICK),
        "daraku" => (Profile::DARAKU, &FOUR_BUTTONS),
        "gunbird2" | "s1945iii" => (Profile::GUNBIRD2, &JOYSTICK),
        "dragnblz" => (Profile::DRAGNBLZ, &JOYSTICK),
        "gnbarich" => (Profile::DRAGNBLZ, &JOYSTICK[..1]),
        "tgm2" => (Profile::TGM2, &JOYSTICK),
        _ => (Profile::S1945II, &JOYSTICK[..2]),
    };
    Some(Wiring {
        profile,
        region,
        stick: &STICK,
        buttons,
        switches: &CABINET[..4],
        players: 2,
    })
}

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) game: &'static GameDef,
    wiring: Wiring,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: &[u8],
        kept: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        let wiring = wiring(game, dips).ok_or(StateError::InvalidScalar)?;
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
        let board = Board::new(
            wiring.profile,
            Media {
                program: program.into(),
                auxiliary: auxiliary.into(),
                graphics: get(RegionId::Graphics)?,
                samples: get(RegionId::Samples)?,
            },
            seed,
            wiring.region,
        )
        .map_err(|_| StateError::Identity)?;
        let visible = game.driver.screen.visible;
        Ok(Box::new(Self {
            params: Parameters::new(
                game.driver,
                dips,
                regions,
                DriverConfig::PsikyoSh2(*board.config()),
            ),
            board,
            game,
            wiring,
            pixels: vec![0; usize::from(visible.width) * usize::from(visible.height)].into(),
        }))
    }

    fn keys(&self) -> impl Iterator<Item = &'static Key> {
        self.wiring.stick.iter().chain(self.wiring.buttons)
    }

    /// Held keys of [`MAHJONG_KEYS`]. `None` in a cabinet without a panel.
    #[must_use]
    pub fn mahjong(&self) -> Option<u32> {
        let panel = self.wiring.profile.harness() == Harness::MahjongEncoder;
        let keys = (self.board.contacts().closed >> 8) & u64::from(MAHJONG_KEYS);
        panel.then_some(u32::try_from(keys).unwrap_or(0))
    }

    pub(crate) fn set_mahjong(&mut self, keys: u32) -> Result<(), StateError> {
        self.mahjong().ok_or(StateError::Identity)?;
        if keys & !MAHJONG_KEYS != 0 {
            return Err(StateError::InvalidScalar);
        }
        let others = self.board.contacts().closed & !Contacts::panel(MAHJONG_KEYS);
        self.board.set_contacts(Contacts {
            closed: others | Contacts::panel(keys),
        });
        Ok(())
    }

    /// Players with a harness of their own.
    #[must_use]
    pub const fn players(&self) -> usize {
        self.wiring.players
    }

    pub(crate) fn inputs(&self) -> CabinetInput {
        let closed = self.board.contacts().closed;
        let mut held = CabinetInput::IDLE;
        for &(bit, lines) in self.keys() {
            for (player, line) in held.players[..self.wiring.players].iter_mut().zip(lines) {
                if closed & line != 0 {
                    player.bits |= bit;
                }
            }
        }
        for &(bit, line) in self.wiring.switches {
            if closed & line != 0 {
                held.switches.bits |= bit;
            }
        }
        held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        let mut closed = self.mahjong().map_or(0, Contacts::panel);
        for &(bit, lines) in self.keys() {
            for (player, line) in held.players[..self.wiring.players].iter().zip(lines) {
                if player.bits & bit != 0 {
                    closed |= line;
                }
            }
        }
        for &(bit, line) in self.wiring.switches {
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
