// SPDX-License-Identifier: MPL-2.0
//! Konami Frogger, parent and two Sega-licensed revisions.
//!
//! ## Overview and ports
//! The board owns the dual Z80, 8255 and AY maps, raster, watchdog and
//! crossed data lines. Pass raw socket bytes once. See \[1] for the full map.
//! Cabinet directions occupy bits 0–3 per player. Connect two starts, two
//! coins and service 1. DIP levels are raw, with bits 5–7 unconnected.
//!
//! ## Behaviour and quirks
//! 1. Only the third main socket changes in set 1. Set 2 replaces the
//!    main program and populates a fourth socket. Both inherit the same
//!    sound, graphics and PROM sockets \[2]. CRC strings label diagnostics.
//! 2. A dot is one machine tick. Publish events on their last consumed
//!    tick. The host rotates the visible raster. The driver duplicates mono to stereo.
//! 3. The separate project diagnostic uses two short Z80 programs and
//!    blank graphics. Its members pass through the same signature checks.
//!
//! ## Known unknowns
//! Reset and floating pins U-5800, video levels U-5807, analog mix U-5814.
//!
//! ## References
//! - \[1] `top-arcade-frogger/src/lib.rs` and docs/research/frogger/README.md
//!   (schematics and confidence by circuit).
//! - \[2] MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/galaxian/galaxian.cpp:14096-14153,17007-17009
//!   (single-source socket identities, offsets, set names and rotation).

use crate::{Parameters, Sink};
use alloc::{boxed::Box, vec, vec::Vec};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches, ClockRatio, DipBank, DipSetting, DipSwitch, DriverInfo,
    GameDef, LoadOp, LoadedRegions, PlayerInput, RegionId,
    RegionId::{AudioCpu, Graphics, MainCpu},
    RomEntry, RomFlags, RomRegion, RomSetDef, ScreenOrientation, ScreenSpec, VisibleRect,
};
use top_arcade_frogger::{Board, Event, HEIGHT, Inputs, PIXEL_HZ, Regions, WIDTH};
use top_core::{Exec, Execution};
use top_state::{Pod, StateError, Stateful};

pub use top_arcade_frogger::FRAME_TICKS;
pub const EPOCH: u32 = 1;

macro_rules! raw_bit {
    ($key:literal, $bit:literal) => {
        DipSwitch {
            key: $key,
            mask: 1 << $bit,
            default: 0,
            settings: &[
                DipSetting { key: "0", bits: 0 },
                DipSetting {
                    key: "1",
                    bits: 1 << $bit,
                },
            ],
        }
    };
}

pub const DIPS: DipBank = DipBank {
    switches: &[
        raw_bit!("frogger_dip_0", 0),
        raw_bit!("frogger_dip_1", 1),
        raw_bit!("frogger_dip_2", 2),
        raw_bit!("frogger_dip_3", 3),
        raw_bit!("frogger_dip_4", 4),
        raw_bit!("frogger_dip_5", 5),
        raw_bit!("frogger_dip_6", 6),
        raw_bit!("frogger_dip_7", 7),
    ],
};
const DOT: ClockRatio = ClockRatio::new(PIXEL_HZ as u64, 1);
const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Frogger,
    epoch: EPOCH,
    clock: DOT,
    screen: ScreenSpec {
        width: 256,
        height: 224,
        visible: VisibleRect {
            x: 0,
            y: 0,
            width: 256,
            height: 224,
        },
        orientation: ScreenOrientation::Rot270,
        refresh: ClockRatio::new(2000, 33),
        pixel_clock: DOT,
    },
    dips: &[DIPS],
    nvram: &[],
};

const PROM: RegionId = RegionId::Other(0);
const REGIONS: &[RomRegion] = &[
    RomRegion {
        id: MainCpu,
        length: 0x4000,
        erased: 0xff,
    },
    RomRegion {
        id: AudioCpu,
        length: 0x2000,
        erased: 0xff,
    },
    RomRegion {
        id: Graphics,
        length: 0x1000,
        erased: 0,
    },
    RomRegion {
        id: PROM,
        length: 32,
        erased: 0,
    },
];

const fn socket(
    region: RegionId,
    offset: usize,
    length: usize,
    name: &'static str,
    crc32: u32,
    sha1: [u8; 20],
) -> RomEntry {
    RomEntry {
        region,
        offset,
        length,
        name,
        crc32,
        sha1,
        op: LoadOp::Raw,
        flags: RomFlags::NONE,
    }
}

pub const GAME: GameDef = GameDef {
    title: "Frogger",
    driver: &DRIVER,
    set: &RomSetDef {
        regions: REGIONS,
        entries: &[
            socket(
                MainCpu,
                0x0000,
                0x1000,
                "597696d6",
                0x5976_96d6,
                [
                    0xe7, 0xe0, 0x21, 0x77, 0x6c, 0xad, 0x00, 0xf0, 0x95, 0xa1, 0xeb, 0xbe, 0xf4,
                    0x07, 0xb7, 0xc0, 0xa8, 0xf5, 0xd8, 0x35,
                ],
            ),
            socket(
                MainCpu,
                0x1000,
                0x1000,
                "b6e6fcc3",
                0xb6e6_fcc3,
                [
                    0x5e, 0x86, 0x92, 0xf2, 0xb0, 0xc7, 0xf4, 0xb3, 0x64, 0x2b, 0x3e, 0xe6, 0x67,
                    0x0e, 0x1c, 0x3b, 0x20, 0x02, 0x9c, 0xdc,
                ],
            ),
            socket(
                MainCpu,
                0x2000,
                0x1000,
                "aca22ae0",
                0xaca2_2ae0,
                [
                    0x5a, 0x99, 0x06, 0x0e, 0xa2, 0x50, 0x6a, 0x3a, 0xc7, 0xd6, 0x1c, 0xa5, 0x87,
                    0x6c, 0xe5, 0xcb, 0x3e, 0x49, 0x35, 0x65,
                ],
            ),
            socket(
                AudioCpu,
                0x0000,
                0x0800,
                "e8ab0256",
                0xe8ab_0256,
                [
                    0xf0, 0x90, 0xaf, 0xcf, 0xac, 0xf5, 0xf1, 0x3c, 0xdf, 0xa0, 0xdf, 0xda, 0x8e,
                    0x3f, 0xeb, 0x86, 0x8c, 0x6c, 0xe8, 0xbc,
                ],
            ),
            socket(
                AudioCpu,
                0x0800,
                0x0800,
                "7380a48f",
                0x7380_a48f,
                [
                    0x75, 0x58, 0x2a, 0x94, 0xb6, 0x96, 0x06, 0x2c, 0xbd, 0xb6, 0x6a, 0x4c, 0x5c,
                    0xf0, 0xbc, 0x0b, 0xb9, 0x4f, 0x81, 0xee,
                ],
            ),
            socket(
                AudioCpu,
                0x1000,
                0x0800,
                "31d7eb27",
                0x31d7_eb27,
                [
                    0x2e, 0x1d, 0x34, 0xae, 0x4d, 0xa3, 0x85, 0xfd, 0x7c, 0xac, 0x94, 0x70, 0x7d,
                    0x25, 0xee, 0xdd, 0xf4, 0x60, 0x4e, 0x1a,
                ],
            ),
            socket(
                Graphics,
                0x0000,
                0x0800,
                "05f7d883",
                0x05f7_d883,
                [
                    0x78, 0x83, 0x1f, 0xd2, 0x87, 0xda, 0x18, 0x92, 0x86, 0x51, 0xa8, 0xad, 0xb7,
                    0xe5, 0x78, 0xd2, 0x91, 0x49, 0x3e, 0xff,
                ],
            ),
            socket(
                Graphics,
                0x0800,
                0x0800,
                "f524ee30",
                0xf524_ee30,
                [
                    0xdd, 0x76, 0x89, 0x67, 0xad, 0xd6, 0x14, 0x67, 0xba, 0xa0, 0x8d, 0x59, 0x29,
                    0x00, 0x1f, 0x15, 0x7d, 0x6c, 0xd9, 0x11,
                ],
            ),
            socket(
                PROM,
                0x0000,
                0x0020,
                "413703bf",
                0x4137_03bf,
                [
                    0x66, 0x64, 0x8b, 0x2b, 0x28, 0xd3, 0xdc, 0xbd, 0xa5, 0xbd, 0xb2, 0x60, 0x5d,
                    0x19, 0x77, 0x42, 0x89, 0x39, 0xdd, 0x3c,
                ],
            ),
        ],
        ..RomSetDef::empty("frogger")
    },
};

pub const SEGA_1: GameDef = GameDef {
    title: "Frogger (Sega set 1)",
    driver: &DRIVER,
    set: &RomSetDef {
        parent: Some("frogger"),
        entries: &[socket(
            MainCpu,
            0x2000,
            0x1000,
            "ed866bab",
            0xed86_6bab,
            [
                0x24, 0xe1, 0xbb, 0xde, 0x44, 0xeb, 0x54, 0x80, 0xb7, 0xa0, 0x57, 0x0f, 0xa0, 0xdc,
                0x1d, 0xe3, 0x88, 0xcb, 0x95, 0xba,
            ],
        )],
        ..RomSetDef::empty("froggers1")
    },
};

pub const SEGA_2: GameDef = GameDef {
    title: "Frogger (Sega set 2)",
    driver: &DRIVER,
    set: &RomSetDef {
        parent: Some("frogger"),
        entries: &[
            socket(
                MainCpu,
                0x0000,
                0x1000,
                "efab0c79",
                0xefab_0c79,
                [
                    0x68, 0xc9, 0x9b, 0x6c, 0xdc, 0xb9, 0x39, 0x6b, 0xb4, 0x73, 0x73, 0x9a, 0x62,
                    0xff, 0xc0, 0x09, 0xb4, 0xbf, 0x57, 0xd5,
                ],
            ),
            socket(
                MainCpu,
                0x1000,
                0x1000,
                "aeca9c13",
                0xaeca_9c13,
                [
                    0xcd, 0xf5, 0x60, 0xad, 0xbd, 0x7f, 0x28, 0x13, 0xe8, 0x6e, 0x37, 0x8d, 0xa7,
                    0x78, 0x1c, 0xcc, 0xf7, 0x92, 0x8a, 0x44,
                ],
            ),
            socket(
                MainCpu,
                0x2000,
                0x1000,
                "dd251066",
                0xdd25_1066,
                [
                    0x46, 0x12, 0xe1, 0xfe, 0x1a, 0xb7, 0x18, 0x2a, 0x27, 0x71, 0x40, 0xb1, 0xa1,
                    0x97, 0x6c, 0xc1, 0x7e, 0x07, 0x46, 0xa5,
                ],
            ),
            socket(
                MainCpu,
                0x3000,
                0x1000,
                "bf293a02",
                0xbf29_3a02,
                [
                    0xbe, 0x94, 0xe9, 0xf5, 0xca, 0xa7, 0x4c, 0x3d, 0xe6, 0xfd, 0x95, 0xbd, 0x20,
                    0x92, 0x8f, 0x4a, 0x9c, 0x51, 0x42, 0x27,
                ],
            ),
        ],
        ..RomSetDef::empty("froggers2")
    },
};

pub const DIAGNOSTIC: GameDef = GameDef {
    title: "Frogger board diagnostic",
    driver: &DRIVER,
    set: &RomSetDef {
        regions: REGIONS,
        entries: &[
            socket(
                MainCpu,
                0x0000,
                0x0005,
                "6ae1aecf",
                0x6ae1_aecf,
                [
                    0xe0, 0x34, 0xc6, 0xe7, 0x97, 0xc5, 0x7e, 0xfb, 0x42, 0x94, 0xfa, 0x2a, 0x24,
                    0xb2, 0x7f, 0xf8, 0x70, 0xa5, 0x1a, 0x2a,
                ],
            ),
            socket(
                AudioCpu,
                0x0000,
                0x0019,
                "cfb5de89",
                0xcfb5_de89,
                [
                    0x80, 0x2c, 0xff, 0x8a, 0x7c, 0xcd, 0xd2, 0x92, 0x40, 0x29, 0xf8, 0x66, 0x1e,
                    0x1f, 0xd8, 0x87, 0x48, 0xbc, 0x8b, 0xb5,
                ],
            ),
        ],
        ..RomSetDef::empty("frogger_diag")
    },
};

/// Build the two synthetic diagnostic members in physical socket order.
#[must_use]
pub fn diagnostic_programs() -> [Vec<u8>; 2] {
    // Read the watchdog and loop.
    let main = vec![0x3a, 0, 0x88, 0x18, 0xfb];
    // Enable and sustain an AY channel A test tone, then halt.
    let mut sound = Vec::new();
    for (register, value) in [(0, 127), (7, 62), (8, 15)] {
        sound.extend([0x3e, register, 0xd3, 128, 0x3e, value, 0xd3, 64]);
    }
    sound.push(0x76);
    for byte in &mut sound {
        *byte = (*byte & 0xfc) | [0, 2, 1, 3][usize::from(*byte & 3)];
    }
    [main, sound]
}

pub(crate) fn contacts(input: CabinetInput) -> Inputs {
    let players = [input.players[0], input.players[1]];
    Inputs {
        directions: players.map(|p| p.bits.to_le_bytes()[0] & 15),
        start: players.map(|p| p.bits & PlayerInput::START != 0),
        coin: [CabinetSwitches::COIN1, CabinetSwitches::COIN2]
            .map(|mask| input.switches.bits & mask != 0),
        service: input.switches.bits & CabinetSwitches::SERVICE1 != 0,
    }
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct State {
    #[id(1)]
    pub input: CabinetInput,
    #[id(2)]
    pub board: top_arcade_frogger::Scalars,
}

pub struct Frogger {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    pub(crate) input: CabinetInput,
    pub(crate) board: Board,
    pixels: Box<[u32]>,
}
impl Frogger {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: u8,
    ) -> Result<Box<Self>, StateError> {
        let socket = |id| {
            regions
                .get(id)
                .map(Box::from)
                .ok_or(StateError::InvalidScalar)
        };
        let board = Board::new(
            Regions {
                main: socket(MainCpu)?,
                sound: socket(AudioCpu)?,
                graphics: socket(Graphics)?,
                prom: socket(PROM)?,
            },
            dips,
        )
        .map_err(|_| StateError::InvalidScalar)?;
        let params = Parameters::new(
            game.driver,
            &[dips],
            regions,
            crate::state::DriverConfig::Frogger(*board.config()),
        );
        Ok(Box::new(Self {
            params,
            game,
            input: CabinetInput::IDLE,
            board,
            pixels: vec![0; WIDTH * HEIGHT].into_boxed_slice(),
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
