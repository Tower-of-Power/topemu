// SPDX-License-Identifier: MPL-2.0
//! Irem M52, M57, M58 and Traverse USA boards: Moon Patrol, Alpha One,
//! Tropical Angel, 10-Yard Fight, Traverse USA, Shot Rider and their versions.
//!
//! ## Overview and ports
//! The board owns both CPUs, the video and the sound. Each player has a
//! joystick and two buttons. Moon Patrol uses left, right, fire (button 1) and
//! jump (button 2). Traverse USA and Shot Rider use left, right, accelerator
//! (button 1) and brake (button 2). The cabinet has two starts, two coins and
//! one service switch. Shot Rider has no service switch. Tropical Angel uses
//! left, right and the two buttons. Alpha One has no service switch and uses
//! the whole joystick.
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
//! 8. A sealed module has the CPU and the first program ROM of `MotoRace` USA
//!    and of one Shot Rider set. It exchanges address and data lines. After
//!    the change the ROM is equal to the one of the parent set (measured).
//! 9. The monitors of Traverse USA and Shot Rider stand on one side. Shot
//!    Rider also has a mirror.
//! 10. `MotoRace` USA has no switch for the title, and it stays open. So do
//!     the seven switches of Shot Rider without a known function.
//! 11. Switch 4 of bank 2 selects an analogue accelerator in Tropical Angel. It
//!     stays open, which selects the button. The pedal is not in the model.
//! 12. The program of Alpha One gives 1 credit for most of the 32 codes of its
//!     two coin switches. The settings here have one code for each price. Four
//!     switches of bank 1 are not used, and they stay open.
//!
//! ## Known unknowns
//! Switch 4 of bank 2 has no known function in Moon Patrol (U-6595). Nor do
//! switches 6 to 8 of bank 1 and 5 to 8 of bank 2 in Shot Rider. How Tropical
//! Angel reads its accelerator is not known either.
//!
//! ## References
//! - \[1] MAME f34f02505e32c1993c6a782b6814232cbfc74e36,
//!   src/mame/irem/m52.cpp:385-855 (ports), 885-979 (screen), iremipt.h
//!   (coinage), m57.cpp:395-497 (ports), m58.cpp:407-506 (ports), 571-784
//!   (sets), travrusa.cpp:476-645 (ports), 978-1015 (modules and monitors),
//!   single-source.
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

const ZIPPY_ROAD: DipBank = DipBank {
    switches: &[
        switch!(
            "zippy_collision",
            0x03,
            0x03,
            "8" = 3,
            "10" = 2,
            "12" = 1,
            "14" = 0
        ),
        switch!("zippy_fuel", 0x04, 0x04, "low" = 0x04, "high" = 0),
        switch!("zippy_continue", 0x08, 0, "no" = 0x08, "yes" = 0),
        // The combinations 10, 80 and 90 are not used.
        switch!(
            "zippy_coinage",
            0xf0,
            0xf0,
            "1c1" = 0xf0,
            "2c1" = 0xe0,
            "3c1" = 0xd0,
            "4c1" = 0xc0,
            "5c1" = 0xb0,
            "6c1" = 0xa0,
            "1c2" = 0x70,
            "1c3" = 0x60,
            "1c4" = 0x50,
            "1c5" = 0x40,
            "1c6" = 0x30,
            "1c7" = 0x20,
            "free" = 0
        ),
    ],
};
const ZIPPY_SPEED: DipSwitch = switch!("zippy_speed", 0x08, 0x08, "mph" = 0x08, "kmh" = 0);
pub const DIPS_TRAVERSE: &[DipBank] = &[
    ZIPPY_ROAD,
    DipBank {
        switches: &[
            FLIP,
            CABINET,
            COIN_MODE,
            ZIPPY_SPEED,
            STOP,
            switch!("zippy_title", 0x20, 0x20, "traverse" = 0x20, "zippy" = 0),
            INVULNERABLE,
            SERVICE,
        ],
    },
];
pub const DIPS_MOTORACE: &[DipBank] = &[
    ZIPPY_ROAD,
    DipBank {
        switches: &[
            FLIP,
            CABINET,
            COIN_MODE,
            ZIPPY_SPEED,
            STOP,
            INVULNERABLE,
            SERVICE,
        ],
    },
];
pub const DIPS_SHOT: &[DipBank] = &[
    DipBank {
        switches: &[
            switch!(
                "shot_coin_a",
                0x07,
                0x07,
                "1c1" = 7,
                "2c1" = 6,
                "3c1" = 2,
                "4c1" = 4,
                "5c1" = 0,
                "1c2" = 3,
                "1c3" = 5,
                "1c5" = 1
            ),
            switch!(
                "shot_coin_b",
                0x18,
                0x18,
                "1c1" = 0x18,
                "2c1" = 0x10,
                "3c1" = 0,
                "1c2" = 0x08
            ),
        ],
    },
    DipBank {
        switches: &[
            FLIP,
            switch!("shot_speed", 0x02, 0x02, "kmh" = 0x02, "mph" = 0),
            switch!("shot_collision", 0x04, 0x04, "10" = 0x04, "15" = 0),
            switch!("shot_cabinet", 0x08, 0x08, "upright" = 0x08, "cocktail" = 0),
        ],
    },
];

pub const DIPS_ALPHA: &[DipBank] = &[
    DipBank {
        switches: &[
            switch!(
                "alpha_lives",
                0x03,
                0x02,
                "2" = 3,
                "3" = 2,
                "4" = 1,
                "5" = 0
            ),
            switch!(
                "alpha_cabinet",
                0x04,
                0x04,
                "upright" = 0x04,
                "cocktail" = 0
            ),
            switch!("alpha_continue", 0x10, 0, "yes" = 0, "no" = 0x10),
        ],
    },
    DipBank {
        switches: &[
            switch!(
                "alpha_coin_a",
                0x0f,
                0,
                "1c1" = 0,
                "2c1" = 0x0d,
                "3c1" = 0x0c,
                "4c1" = 0x0b
            ),
            switch!(
                "alpha_coin_b",
                0xf0,
                0,
                "1c1" = 0,
                "1c2" = 0xd0,
                "1c3" = 0xc0,
                "1c4" = 0xb0,
                "1c5" = 0xa0,
                "1c6" = 0x90,
                "1c7" = 0x80
            ),
        ],
    },
];

pub const DIPS_ANGEL: &[DipBank] = &[
    DipBank {
        switches: &[
            // The time of the first course names the setting.
            switch!(
                "angel_time",
                0x03,
                0x03,
                "180" = 3,
                "160" = 2,
                "140" = 1,
                "120" = 0
            ),
            switch!("angel_crash", 0x04, 0x04, "5" = 0x04, "10" = 0),
            switch!("angel_sound", 0x08, 0x08, "motor" = 0x08, "music" = 0),
            // The combinations 10, 20, 80 and 90 are not used.
            switch!(
                "angel_coinage",
                0xf0,
                0xf0,
                "1c1" = 0xf0,
                "2c1" = 0xe0,
                "3c1" = 0xd0,
                "4c1" = 0xc0,
                "5c1" = 0xb0,
                "6c1" = 0xa0,
                "1c2" = 0x70,
                "1c3" = 0x60,
                "1c4" = 0x50,
                "1c5" = 0x40,
                "1c6" = 0x30,
                "free" = 0
            ),
        ],
    },
    DipBank {
        switches: &[FLIP, CABINET, COIN_MODE, STOP, INVULNERABLE, SERVICE],
    },
];

const DOT: ClockRatio = ClockRatio::new(PIXEL_HZ as u64, 1);

const fn driver(video: Video, dips: &'static [DipBank]) -> DriverInfo {
    let (width, height, orientation) = match video {
        Video::M52 => (240, 252, ScreenOrientation::Rot0),
        Video::Alpha => (240, 256, ScreenOrientation::Rot0),
        Video::M57 => (240, 240, ScreenOrientation::Rot0),
        Video::M58 => (256, 224, ScreenOrientation::Rot0),
        Video::Traverse => (240, 256, ScreenOrientation::Rot90),
        Video::ShotRider | Video::ShotRiderBootleg => (240, 256, ScreenOrientation::Rot90FlipX),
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
            orientation,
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
const TRAVERSE: DriverInfo = driver(Video::Traverse, DIPS_TRAVERSE);
const MOTORACE_USA: DriverInfo = driver(Video::Traverse, DIPS_MOTORACE);
const SHOT: DriverInfo = driver(Video::ShotRider, DIPS_SHOT);
const ANGEL: DriverInfo = driver(Video::M57, DIPS_ANGEL);
const ALPHA: DriverInfo = driver(Video::Alpha, DIPS_ALPHA);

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
pub const TRAVRUSA: GameDef = GameDef {
    title: "Traverse USA / Zippy Race",
    driver: &TRAVERSE,
    set: &sets::TRAVRUSA,
};
pub const TRAVRUSAB: GameDef = GameDef {
    title: "Traverse USA (bootleg, set 1)",
    driver: &TRAVERSE,
    set: &sets::TRAVRUSAB,
};
pub const TRAVRUSAB2: GameDef = GameDef {
    title: "Traverse USA (bootleg, set 2)",
    driver: &TRAVERSE,
    set: &sets::TRAVRUSAB2,
};
pub const MOTOTOUR: GameDef = GameDef {
    title: "MotoTour / Zippy Race (Tecfri license)",
    driver: &TRAVERSE,
    set: &sets::MOTOTOUR,
};
pub const MOTORACE: GameDef = GameDef {
    title: "MotoRace USA",
    driver: &MOTORACE_USA,
    set: &sets::MOTORACE,
};
pub const SHTRIDER: GameDef = GameDef {
    title: "Shot Rider",
    driver: &SHOT,
    set: &sets::SHTRIDER,
};
pub const SHTRIDERA: GameDef = GameDef {
    title: "Shot Rider (Sigma license)",
    driver: &SHOT,
    set: &sets::SHTRIDERA,
};
pub const SHTRIDERB: GameDef = GameDef {
    title: "Shot Rider (bootleg)",
    driver: &SHOT,
    set: &sets::SHTRIDERB,
};
pub const TRAVRUSA_DIAGNOSTIC: GameDef = GameDef {
    title: "Irem Traverse USA board diagnostic",
    driver: &TRAVERSE,
    set: &sets::TRAVRUSA_DIAGNOSTIC,
};
pub const TROANGEL: GameDef = GameDef {
    title: "Tropical Angel",
    driver: &ANGEL,
    set: &sets::TROANGEL,
};
pub const NEWTANGL: GameDef = GameDef {
    title: "New Tropical Angel",
    driver: &ANGEL,
    set: &sets::NEWTANGL,
};
pub const M57_DIAGNOSTIC: GameDef = GameDef {
    title: "Irem M57 board diagnostic",
    driver: &ANGEL,
    set: &sets::M57_DIAGNOSTIC,
};
pub const ALPHA1V: GameDef = GameDef {
    title: "Alpha One (Vision Electronics)",
    driver: &ALPHA,
    set: &sets::ALPHA1V,
};

/// The video board of a game.
pub(crate) fn video(game: &GameDef) -> Video {
    match game.set.parent.unwrap_or(game.set.set_name) {
        "10yard" | "m58_diag" => Video::M58,
        "alpha1v" => Video::Alpha,
        "troangel" | "m57_diag" => Video::M57,
        "travrusa" | "travrusa_diag" => Video::Traverse,
        "shtrider" => Video::ShotRider,
        "shtriderb" => Video::ShotRiderBootleg,
        _ => Video::M52,
    }
}

/// Blue.
pub const M58_COLOUR: [u8; 1] = [7];

/// Members of the diagnostic set in socket order: main program, sound
/// program, reset vector of the sound CPU and backdrop colour. The last one
/// is [`M58_COLOUR`] in the sets for the M57 and the M58.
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

pub(crate) fn contacts(video: Video, input: CabinetInput) -> Inputs {
    let held = |player: usize, control, bit: u8| {
        u8::from(input.players[player].bits & control != 0) << bit
    };
    let cabinet = |switch, bit: u8| u8::from(input.switches.bits & switch != 0) << bit;
    let buttons = match video {
        Video::Alpha => [7, 4],
        Video::M52 | Video::M57 | Video::M58 => [7, 5],
        _ => [5, 7],
    };
    let sides = |player| {
        held(player, PlayerInput::RIGHT, 0)
            | held(player, PlayerInput::LEFT, 1)
            | held(player, 0x10, buttons[0])
            | held(player, 0x20, buttons[1])
    };
    let stick = |player| {
        sides(player) | held(player, PlayerInput::DOWN, 2) | held(player, PlayerInput::UP, 3)
    };
    let system = held(0, PlayerInput::START, 0)
        | held(1, PlayerInput::START, 1)
        | cabinet(CabinetSwitches::COIN1, 3);
    let service = system | cabinet(CabinetSwitches::SERVICE1, 2);
    let coin = cabinet(CabinetSwitches::COIN2, 4);
    Inputs {
        ports: match video {
            Video::M52 | Video::M58 => [service, stick(0), stick(1) | coin],
            Video::Alpha => [
                system | cabinet(CabinetSwitches::COIN2, 2),
                stick(0),
                stick(1),
            ],
            Video::M57 | Video::Traverse => [service, sides(0), sides(1) | coin],
            Video::ShotRider | Video::ShotRiderBootleg => [
                system | cabinet(CabinetSwitches::COIN2, 7),
                sides(0) | held(1, 0x20, 2) | held(1, 0x10, 3),
                held(1, PlayerInput::LEFT, 2) | held(1, PlayerInput::RIGHT, 3),
            ],
        },
    }
}

/// The bits of `value` at the positions in `order`, highest first.
fn pick(value: usize, order: &[u8]) -> usize {
    order
        .iter()
        .fold(0, |out, bit| out << 1 | (value >> bit & 1))
}

/// Undo the wiring of the CPU module, which covers the first program ROM.
fn unscramble(set: &str, program: &mut [u8]) {
    let (address, data): (&[u8], _) = match set {
        "motorace" => (
            &[9, 7, 5, 3, 1, 12, 10, 8, 6, 4, 2, 0, 11],
            [2, 7, 4, 1, 6, 3, 0, 5],
        ),
        "shtridera" => (
            &[12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
            [7, 5, 6, 3, 4, 2, 1, 0],
        ),
        _ => return,
    };
    let sealed = program[..0x2000].to_vec();
    for (at, byte) in sealed.into_iter().enumerate() {
        program[pick(at, address)] = pick(byte.into(), &data).to_le_bytes()[0];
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
        let mut main: Box<[u8]> = socket(RegionId::MainCpu)?;
        unscramble(game.set.set_name, &mut main);
        let mut proms: Box<[u8]> = socket(sets::PROMS)?;
        if matches!(game.set.set_name, "vs10yardu" | "10yard85") {
            proms[0x200..0x220]
                .chunks_exact_mut(16)
                .for_each(<[u8]>::reverse);
        }
        let mut board = Board::new(
            video,
            Regions {
                main,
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
        self.board.set_inputs(contacts(video(self.game), input));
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

#[test]
fn a_sealed_program_has_other_address_and_data_lines() {
    let mut rom = alloc::vec![0; 0x2001];
    (rom[1], rom[0x800], rom[0x2000]) = (0x20, 0x04, 0x55);
    unscramble("motorace", &mut rom);
    // A0 and A11, D5 and D2.
    assert_eq!([rom[2], rom[1], rom[0], rom[0x2000]], [1, 0x80, 0, 0x55]);
    assert_eq!(rom.iter().filter(|&&byte| byte != 0).count(), 3);
    unscramble("shtridera", &mut rom);
    assert_eq!([rom[2], rom[1]], [1, 0x80]);
    (rom[3], rom[4]) = (0x20, 0x08);
    unscramble("shtridera", &mut rom);
    assert_eq!([rom[3], rom[4]], [0x40, 0x10]);
    unscramble("travrusa", &mut rom);
    assert_eq!([rom[3], rom[4]], [0x40, 0x10]);
}
