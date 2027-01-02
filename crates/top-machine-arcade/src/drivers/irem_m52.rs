// SPDX-License-Identifier: MPL-2.0
//! Irem M52 and M58: Moon Patrol, 10-Yard Fight and their versions.
//!
//! ## Overview and ports
//! The board owns both CPUs, the video and the sound. Each player has a
//! joystick and two buttons. Moon Patrol uses left, right, fire (button 1) and
//! jump (button 2). The cabinet has two starts, two coins and one service
//! switch.
//!
//! ## Behaviour and quirks
//! 1. The DIP banks hold the levels that the program reads. The coinage
//!    names are those of coin mode 1. Coin mode 2 gives the same four
//!    switches another meaning: two for each coin slot.
//! 2. The Williams revision counts its lives from 2 to 5, so it has its own
//!    switch.
//! 3. A tick is one pixel. Events carry their last consumed tick.
//! 4. The project diagnostics have a tone and one colour. On the M52 the
//!    first seven text rows are opaque, so they stay black.
//! 5. The manual of 10-Yard Fight lists switches 1 and 2 of bank 1 as not
//!    used. They have no setting and stay open. The Vs. versions use both.
//! 6. Two Vs. versions stop unless an unused contact of player 1 reads 0, so
//!    the wiring ties it low. The source sees the test in the program.
//! 7. The sprite colour PROM of the sets with the Taito license holds each
//!    half in reverse order. The two contents are equal after the change.
//!
//! ## Known unknowns
//! Switch 4 of bank 2 has no known function in Moon Patrol (U-6595).
//!
//! ## References
//! - \[1] MAME f34f02505e32c1993c6a782b6814232cbfc74e36,
//!   src/mame/irem/m52.cpp:385-656 (ports), 885-965 (screen), iremipt.h
//!   (coinage), m58.cpp:407-506 (ports), 571-784 (sets), single-source.
//! - \[2] `top-arcade-irem-m52/src/lib.rs` and docs/research/irem-m52/README.md.

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec, vec::Vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches, ClockRatio, DipBank, DipSetting, DipSwitch, DriverInfo,
    GameDef, LoadedRegions, PlayerInput, RegionId, ScreenOrientation, ScreenSpec, VisibleRect,
    romset::irem_m52 as sets,
};
use top_arcade_irem_m52::{Board, Event, Inputs, PIXEL_HZ, Regions, Video};
use top_core::{Exec, Execution};
use top_state::{Pod, StateError, Stateful};

pub use top_arcade_irem_m52::{FRAME_TICKS, samples};
pub const EPOCH: u32 = 1;

macro_rules! switch {
    ($key:literal, $mask:literal, $default:literal, $($name:literal = $bits:literal),+) => {
        DipSwitch {
            key: $key,
            mask: $mask,
            default: $default,
            settings: &[$(DipSetting { key: $name, bits: $bits }),+],
        }
    };
}

const LIVES: DipSwitch = switch!(
    "mpatrol_lives",
    0x03,
    0x02,
    "1" = 0,
    "2" = 1,
    "3" = 2,
    "5" = 3
);
const LIVES_WILLIAMS: DipSwitch = switch!(
    "mpatrol_lives_w",
    0x03,
    0x02,
    "2" = 0,
    "3" = 1,
    "4" = 2,
    "5" = 3
);
const BONUS: DipSwitch = switch!(
    "mpatrol_bonus",
    0x0c,
    0x0c,
    "10_30_50" = 0x0c,
    "20_40_60" = 0x08,
    "10" = 0x04,
    "none" = 0
);
/// The combination 80 has no name in the source.
const COINAGE: DipSwitch = switch!(
    "irem_coinage",
    0xf0,
    0xf0,
    "1c1" = 0xf0,
    "2c1" = 0xe0,
    "3c1" = 0xd0,
    "4c1" = 0xc0,
    "5c1" = 0xb0,
    "6c1" = 0xa0,
    "7c1" = 0x90,
    "1c2" = 0x70,
    "1c3" = 0x60,
    "1c4" = 0x50,
    "1c5" = 0x40,
    "1c6" = 0x30,
    "1c7" = 0x20,
    "1c8" = 0x10,
    "free" = 0
);
const FLIP: DipSwitch = switch!("irem_flip", 0x01, 0x01, "off" = 0x01, "on" = 0);
const CABINET: DipSwitch = switch!("irem_cabinet", 0x02, 0, "upright" = 0, "cocktail" = 0x02);
const COIN_MODE: DipSwitch = switch!("irem_coin_mode", 0x04, 0x04, "1" = 0x04, "2" = 0);
const STOP: DipSwitch = switch!("irem_stop", 0x10, 0x10, "off" = 0x10, "on" = 0);
const INVULNERABLE: DipSwitch = switch!("irem_invulnerable", 0x40, 0x40, "off" = 0x40, "on" = 0);
const SERVICE: DipSwitch = switch!("irem_service", 0x80, 0x80, "off" = 0x80, "on" = 0);

const MODES: DipBank = DipBank {
    switches: &[
        FLIP,
        CABINET,
        COIN_MODE,
        switch!("mpatrol_sw2_4", 0x08, 0x08, "off" = 0x08, "on" = 0),
        STOP,
        switch!("mpatrol_sector", 0x20, 0x20, "off" = 0x20, "on" = 0),
        INVULNERABLE,
        SERVICE,
    ],
};

pub const DIPS: &[DipBank] = &[
    DipBank {
        switches: &[LIVES, BONUS, COINAGE],
    },
    MODES,
];
pub const DIPS_WILLIAMS: &[DipBank] = &[
    DipBank {
        switches: &[LIVES_WILLIAMS, BONUS, COINAGE],
    },
    MODES,
];

/// How much time a dead ball costs.
const BALL_DEAD: DipSwitch = switch!(
    "yard_time",
    0x0c,
    0x0c,
    "normal" = 0x0c,
    "1_3" = 0x08,
    "1_5" = 0x04,
    "1_8" = 0
);
const YARD_MODES: DipBank = DipBank {
    switches: &[
        FLIP,
        CABINET,
        COIN_MODE,
        switch!("irem_slow", 0x08, 0x08, "off" = 0x08, "on" = 0),
        STOP,
        switch!("yard_level", 0x20, 0x20, "off" = 0x20, "on" = 0),
        INVULNERABLE,
        SERVICE,
    ],
};
pub const DIPS_YARD: &[DipBank] = &[
    DipBank {
        switches: &[BALL_DEAD, COINAGE],
    },
    YARD_MODES,
];
pub const DIPS_YARD_VS: &[DipBank] = &[
    DipBank {
        switches: &[
            switch!("yard_continue", 0x01, 0x01, "no" = 0x01, "yes" = 0),
            switch!("yard_pause", 0x02, 0x02, "off" = 0x02, "on" = 0),
            BALL_DEAD,
            COINAGE,
        ],
    },
    YARD_MODES,
];

const DOT: ClockRatio = ClockRatio::new(PIXEL_HZ as u64, 1);

const fn driver(video: Video, dips: &'static [DipBank]) -> DriverInfo {
    let [width, height] = match video {
        Video::M52 => [240, 252],
        Video::M58 => [256, 224],
    };
    DriverInfo {
        board_id: BoardId::IremM52,
        epoch: EPOCH,
        clock: DOT,
        screen: ScreenSpec {
            width,
            height,
            visible: VisibleRect {
                x: 0,
                y: 0,
                width,
                height,
            },
            orientation: ScreenOrientation::Rot0,
            refresh: ClockRatio::new(8000, 141),
            pixel_clock: DOT,
        },
        dips,
        nvram: &[],
    }
}

const IREM: DriverInfo = driver(Video::M52, DIPS);
const WILLIAMS: DriverInfo = driver(Video::M52, DIPS_WILLIAMS);
const YARD_58: DriverInfo = driver(Video::M58, DIPS_YARD);
const YARD_VS: DriverInfo = driver(Video::M58, DIPS_YARD_VS);

pub const MPATROL: GameDef = GameDef {
    title: "Moon Patrol",
    driver: &IREM,
    set: &sets::MPATROL,
};
pub const MPATROLW: GameDef = GameDef {
    title: "Moon Patrol (Williams)",
    driver: &WILLIAMS,
    set: &sets::MPATROLW,
};
pub const MRANGER: GameDef = GameDef {
    title: "Moon Ranger (bootleg of Moon Patrol)",
    driver: &IREM,
    set: &sets::MRANGER,
};
pub const DIAGNOSTIC: GameDef = GameDef {
    title: "Irem M52 board diagnostic",
    driver: &IREM,
    set: &sets::DIAGNOSTIC,
};
pub const YARD: GameDef = GameDef {
    title: "10-Yard Fight",
    driver: &YARD_58,
    set: &sets::YARD,
};
pub const YARDJ: GameDef = GameDef {
    title: "10-Yard Fight (Japan)",
    driver: &YARD_58,
    set: &sets::YARDJ,
};
pub const YARD85: GameDef = GameDef {
    title: "10-Yard Fight '85 (US, Taito license)",
    driver: &YARD_58,
    set: &sets::YARD85,
};
pub const VSYARD: GameDef = GameDef {
    title: "Vs 10-Yard Fight",
    driver: &YARD_VS,
    set: &sets::VSYARD,
};
pub const VSYARDJ: GameDef = GameDef {
    title: "Vs 10-Yard Fight (Japan)",
    driver: &YARD_VS,
    set: &sets::VSYARDJ,
};
pub const VSYARDU: GameDef = GameDef {
    title: "Vs 10-Yard Fight (US, Taito license)",
    driver: &YARD_VS,
    set: &sets::VSYARDU,
};
pub const M58_DIAGNOSTIC: GameDef = GameDef {
    title: "Irem M58 board diagnostic",
    driver: &YARD_58,
    set: &sets::M58_DIAGNOSTIC,
};

/// The video board of a game.
fn video(game: &GameDef) -> Video {
    match game.set.parent.unwrap_or(game.set.set_name) {
        "10yard" | "m58_diag" => Video::M58,
        _ => Video::M52,
    }
}

/// Blue.
pub const M58_COLOUR: [u8; 1] = [7];

/// Members of the diagnostic set in socket order: main program, sound
/// program, reset vector of the sound CPU and backdrop colour. The last one
/// is [`M58_COLOUR`] in the set for the M58.
#[must_use]
pub fn diagnostic_programs() -> [Vec<u8>; 4] {
    // Backgrounds off and command 1, then copy input port 0 to work RAM for
    // ever.
    let main = vec![
        0x3e, 0x20, 0xd3, 0xc0, 0x3e, 1, 0x32, 0, 0xd0, 0x3a, 0, 0xd0, 0x32, 0, 0xe0, 0x18, 0xf8,
    ];
    // SEI, then P1 and P2 as outputs, except the input P21.
    let mut sound = vec![0x0f, 0x86, 0x1d, 0x97, 1, 0x86, 0xff, 0x97, 0];
    for (register, value) in [(7, 0xbe), (15, 0x10), (0, 0x40), (8, 15)] {
        // Select the register of AY 45M, then write its value.
        sound.extend([0x86, register, 0x97, 2, 0x86, 0x0d, 0x97, 3]);
        sound.extend([0x86, 0x0c, 0x97, 3, 0x86, value, 0x97, 2]);
        sound.extend([0x86, 9, 0x97, 3, 0x86, 8, 0x97, 3]);
    }
    sound.extend([0x20, 0xfe]);
    [main, sound, vec![0xf0, 0], vec![0x38]]
}

pub(crate) fn contacts(input: CabinetInput) -> Inputs {
    let cabinet = |switch| input.switches.bits & switch != 0;
    let [first, second] = [input.players[0], input.players[1]].map(|player| {
        let held = |control, bit: u8| u8::from(player.bits & control != 0) << bit;
        held(PlayerInput::RIGHT, 0)
            | held(PlayerInput::LEFT, 1)
            | held(PlayerInput::DOWN, 2)
            | held(PlayerInput::UP, 3)
            | held(0x20, 5)
            | held(0x10, 7)
    });
    let start = |player: usize| input.players[player].bits & PlayerInput::START != 0;
    Inputs {
        ports: [
            u8::from(start(0))
                | u8::from(start(1)) << 1
                | u8::from(cabinet(CabinetSwitches::SERVICE1)) << 2
                | u8::from(cabinet(CabinetSwitches::COIN1)) << 3,
            first,
            second | u8::from(cabinet(CabinetSwitches::COIN2)) << 4,
        ],
    }
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct State {
    #[id(1)]
    pub input: CabinetInput,
    #[id(2)]
    pub board: top_arcade_irem_m52::Scalars,
}

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    pub(crate) input: CabinetInput,
    pub(crate) board: Board,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: [u8; 2],
    ) -> Result<Box<Self>, StateError> {
        let socket = |id| {
            regions
                .get(id)
                .map(Box::from)
                .ok_or(StateError::InvalidScalar)
        };
        let video = video(game);
        let mut levels = dips;
        for (bits, bank) in levels.iter_mut().zip(game.driver.dips) {
            // A switch without a setting stays open.
            *bits |= !bank.switches.iter().fold(0, |mask, s| mask | s.mask);
        }
        let mut proms: Box<[u8]> = socket(sets::PROMS)?;
        if matches!(game.set.set_name, "vs10yardu" | "10yard85") {
            proms[0x200..0x220]
                .chunks_exact_mut(16)
                .for_each(<[u8]>::reverse);
        }
        let mut board = Board::new(
            video,
            Regions {
                main: socket(RegionId::MainCpu)?,
                sound: socket(RegionId::AudioCpu)?,
                text: socket(sets::TEXT)?,
                sprites: socket(sets::SPRITES)?,
                backgrounds: socket(sets::BACKGROUNDS).unwrap_or_default(),
                proms,
            },
            levels,
        )
        .map_err(|_| StateError::InvalidScalar)?;
        if matches!(game.set.set_name, "vs10yard" | "vs10yardu") {
            board.tie_low(1, 0x10);
        }
        let params = Parameters::new(
            game.driver,
            &dips,
            regions,
            crate::state::DriverConfig::IremM52(*board.config()),
        );
        let screen = video.screen();
        Ok(Box::new(Self {
            params,
            game,
            input: CabinetInput::IDLE,
            board,
            pixels: vec![0; screen.width * screen.height].into_boxed_slice(),
        }))
    }

    pub(crate) fn set_inputs(&mut self, input: CabinetInput) {
        self.input = input;
        self.board.set_inputs(contacts(input));
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let ticks = exec.target() - self.board.tick();
        if ticks == 0 {
            return;
        }
        self.board.advance(ticks, |tick, event| match event {
            Event::Frame(rgb) => {
                for (out, pixel) in self.pixels.iter_mut().zip(rgb.chunks_exact(3)) {
                    *out = u32::from_be_bytes([255, pixel[0], pixel[1], pixel[2]]);
                }
                sink.frame(tick - 1, &self.pixels);
            }
            Event::Mono(value) => sink.audio(tick - 1, [value; 2]),
        });
        exec.note_commit(0, self.board.tick() - 1);
        exec.count(|c| c.masters[0].steps += ticks);
    }
}
