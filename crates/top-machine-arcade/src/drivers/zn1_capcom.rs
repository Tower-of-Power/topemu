// SPDX-License-Identifier: MPL-2.0
//! Capcom ZN-1 cabinets: a Sony COH-1000C motherboard with a Capcom game
//! board on it.
//!
//! # Used in
//! Battle Arena Toshinden 2 in its five editions, Star Gladiator and Gallop
//! Racer in two each. Street Fighter EX needs a motherboard with more video
//! memory and is not connected.
//!
//! # Overview
//! The motherboard is a `PlayStation` with 4 MiB of RAM, without a disc drive
//! and without pads. Its common part is [`CommonBoard`]. This driver puts the
//! rest behind the endpoint of that board: the cabinet ports, the routing of
//! the serial interface, two security chips and the input controller
//! ([`top_arcade_psx::motherboard`]), an AT28C16 EEPROM, the game data, the
//! page register and the program of the country ([`top_arcade_psx::capcom`]),
//! and the sound section of the game board ([`top_arcade_psx::sound`]).
//!
//! # Register / port map
//! Physical addresses. The modules above have the details.
//!
//! ```text
//! 1F000000..1F7FFFFF  game data, upper half paged
//! 1FA00000..1FA3FFFF  cabinet ports, routing register, coin meters
//! 1FAF0000..1FAF07FF  EEPROM, one byte per address
//! 1FB00000..1FBFFFFF  page register, kicks, sound command, country program
//! 1FC00000..1FC7FFFF  BIOS of the motherboard
//! ```
//!
//! # Time
//! One tick is 1/529,200,000,000 s, the grid of the NTSC `PlayStation`. The
//! sound section has a clock of 120 MHz, and one of its ticks is 4,410 of the
//! board.
//!
//! # Behaviour and quirks
//! 1. Two devices take part in the scheduling of the board. The serial clock
//!    has 16 edges for each byte, which move the security chips and the input
//!    controller. The controller ends its two delays by itself. Both are in
//!    `Endpoint::wait`, and nothing else is.
//! 2. The program of the input controller was never read out. What stands in
//!    its place answers as observed, with two delays from a comparison
//!    (`docs/process/HACKS.md`, U-6000).
//! 3. The select lines of the serial interface select nothing. The routing
//!    register does. When it deselects the controller, an acknowledge that is
//!    still low goes high with the next step of the board.
//! 4. The BIOS looks for a licence text at `1F000004` and `1F000084` and then
//!    jumps through `1F000080`, so that the processor runs code from the game
//!    board (static reading of the BIOS).
//! 5. No device here requests DMA or interrupt 10, and nothing is on serial
//!    interface 1. The comparison names no watchdog on this board and wires
//!    no interrupt but the vertical blank. Single-source \[1].
//! 6. The sound section gives nothing back to the main processor: no port
//!    reads the latch, the Z80 or the DSP. The two windows read as U-6005 says
//!    at every address that the map leaves out. Single-source \[2].
//! 7. The EEPROM and the sound section run late. An access brings them to its
//!    own tick first. The end of a run brings them to the tick of the board,
//!    so that the state, the picture and the sound do not depend on how the
//!    host cuts a run. The board ends a run after the instruction in which
//!    the cut falls. A sound command never goes in ahead of its tick. It can
//!    arrive in the middle of an instruction of the Z80. That instruction goes
//!    on, and its bus cycles after the tick see the new byte. The processor
//!    takes the NMI at its next instruction boundary.
//! 8. The host gets one picture for each 263 lines, the length of a
//!    progressive NTSC field. It is the last **complete** field. The program
//!    can change the length with the GPU: an interlaced field has 262.5 lines.
//!    The pictures then drift against the fields, and now and then the host
//!    gets a field twice or misses one (U-6009). No part of a field is ever
//!    shown with a part of another.
//! 9. The surface has 480 rows, two for each line from line 16 of the field.
//!    An interlaced picture fills every second row.
//! 10. The sound chip of the motherboard goes to the speakers at 0.35 and the
//!     sound section at 1.0. Single-source \[3].
//! 11. The panel switches belong to the launch. Switch 2 starts the test mode
//!     of the BIOS. Single-source \[4].
//! 12. The kick connector starts with button 4 in a cabinet of six buttons
//!     and with button 3 in one of four. Gallop Racer has one player, two
//!     buttons and one coin slot, and nothing on that connector.
//!     Single-source \[4].
//! 13. Gallop Racer has empty ROM sockets in its sound section. The section
//!     stays in reset and is silent. Single-source \[5].
//!
//! # Known unknowns
//! U-6000 covers the serial routing and the controller, U-6002 the sound
//! latch, U-6005 and U-6006 the open addresses and bits, U-6007 the speed of
//! the EEPROM, and U-6009 the pictures for the host.
//!
//! # References
//! MAME 7713cf7196a5f412c206117ce2c0d01320e5379f, `src/mame/sony/zn.cpp`.
//! Behaviour only.
//! - \[1] `:85–127` and `:653–680`.
//! - \[2] `:604–651`.
//! - \[3] `:120–121` and `:599–601`.
//! - \[4] `:2933–3009` and `:3127–3203`.
//! - \[5] `:673–694`.
//! - `docs/research/psx-arcade/README.md` §5.

mod endpoint;
mod picture;
mod state;
#[cfg(test)]
mod tests;

pub use state::{Config, Scalars};

use crate::{Parameters, Sink, state::DriverConfig};
use alloc::boxed::Box;
use endpoint::{Boards, Exchange};
use picture::{HEIGHT, Screen, WIDTH};
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches as Switch, ClockRatio, DipBank, DipSetting, DipSwitch,
    DriverInfo, GameDef, LoadedRegions, NvramDecl, NvramKind, PlayerInput as Player, RegionId,
    ScreenOrientation, ScreenSpec, VisibleRect,
    romset::{capcom_zn as sets, cps2::DEVICE},
};
use top_arcade_psx::{
    capcom::{GameBoard, Kicks, Sockets},
    controller::{Delays, Panel},
    motherboard::{self, Fittings, MainMemory, Memories, Motherboard},
    security::Cipher,
    sound::{Profile, Regions, Sound},
};
use top_core::{Exec, Execution};
use top_eeprom_at28c16::Eeprom;
use top_gte::Gte;
use top_psx::{CommonBoard, MemoryProfile, SerialPort, board::SOUND_ID, clock::SYSTEM_CLOCK_HZ};
use top_psx_gpu::Generation;
use top_r3000::{Coprocessor, Cpu};
use top_state::{MemId, StateError, Stateful};
use top_time::{PsxTimebase, PsxTimingProfile};

const TIME: PsxTimebase = PsxTimebase::new(PsxTimingProfile::Ntsc);
/// Ticks in one second.
const GRID_HZ: u64 = TIME.system_clock() * PsxTimebase::SYSTEM_CLOCK_HZ;
/// Sample rate of the output.
const HOST_HZ: u64 = GRID_HZ / TIME.host_sample();
/// Ticks of one picture (note 8).
const FIELD_LINES: u16 = 263;
const FIELD: u64 = FIELD_LINES as u64 * TIME.line();
/// The last tick that a run can reach.
pub(crate) const HORIZON: u64 = TIME.horizon();

/// The chip is a CXD8561Q.
const GPU: Generation = Generation::Later;
const MEMORIES: MemoryProfile = match MemoryProfile::board([4 << 20, 0], 0x8_0000) {
    Some(memories) => memories,
    None => unreachable!(),
};

const EEPROM_ID: MemId = MemId {
    path: [4, 0, 0, 0],
    key: 1,
};
const _: () = assert!(MemId::ordered(&[
    SOUND_ID,
    EEPROM_ID,
    MemId {
        path: [state::SOUND_ROOT, 0, 0, 0],
        key: 1,
    },
]));
/// 200 µs, as in the comparison (U-6007).
const EEPROM_WRITE: u64 = GRID_HZ / 5_000;
pub const EEPROM_LEN: usize = top_eeprom_at28c16::SIZE;

/// Parts of a hundred of the two sources of sound.
const MOTHERBOARD_GAIN: i32 = 35;
const GAME_BOARD_GAIN: i32 = 100;

const fn switch(key: &'static str, mask: u8, settings: &'static [DipSetting]) -> DipSwitch {
    DipSwitch {
        key,
        mask,
        default: mask,
        settings,
    }
}

/// A closed switch reads low.
const fn contact(mask: u8) -> [DipSetting; 2] {
    [
        DipSetting {
            key: "off",
            bits: mask,
        },
        DipSetting { key: "on", bits: 0 },
    ]
}

/// The four switches at S551.
pub const DIPS: DipBank = DipBank {
    switches: &[
        switch("zn1_sw1", 1, &contact(1)),
        switch("zn1_sw2", 2, &contact(2)),
        switch("zn1_sw3", 4, &contact(4)),
        switch("zn1_sw4", 8, &contact(8)),
    ],
};

// Dots and lines of the surface with its blanks. The chip itself changes the
// length of a dot with the width of the picture.
const LINE_DOTS: u16 = 853;
const ROWS: u16 = 2 * FIELD_LINES;

pub const DRIVER: DriverInfo = DriverInfo {
    board_id: BoardId::Zn1Capcom,
    epoch: 1,
    clock: ClockRatio::new(GRID_HZ, 1),
    screen: ScreenSpec {
        width: LINE_DOTS,
        height: ROWS,
        visible: VisibleRect {
            x: 0,
            y: ROWS - HEIGHT,
            width: WIDTH,
            height: HEIGHT,
        },
        orientation: ScreenOrientation::Rot0,
        refresh: ClockRatio::new(GRID_HZ, FIELD),
        pixel_clock: ClockRatio::new(LINE_DOTS as u64 * ROWS as u64 * GRID_HZ, FIELD),
    },
    dips: &[DIPS],
    nvram: &[NvramDecl {
        key: "eeprom",
        kind: NvramKind::Eeprom28c16,
        length: EEPROM_LEN,
        erased: 0xff,
    }],
};

const fn game(set: &'static sets::GameBoardSet) -> GameDef {
    GameDef {
        title: set.title,
        driver: &DRIVER,
        set: &set.set,
    }
}

pub const TS2: GameDef = game(&sets::TS2);
pub const TS2U: GameDef = game(&sets::TS2U);
pub const TS2UA: GameDef = game(&sets::TS2UA);
pub const TS2J: GameDef = game(&sets::TS2J);
pub const TS2JA: GameDef = game(&sets::TS2JA);
pub const STARGLAD: GameDef = game(&sets::STARGLAD);
pub const STARGLADJ: GameDef = game(&sets::STARGLADJ);
pub const GLPRACR: GameDef = game(&sets::GLPRACR);
pub const GLPRACRJ: GameDef = game(&sets::GLPRACRJ);

/// A synthetic cabinet for tests without media. See [`sets::DIAGNOSTIC`].
pub const DIAGNOSTIC: GameDef = GameDef {
    title: "Capcom ZN-1 Diagnostic",
    driver: &DRIVER,
    set: &sets::DIAGNOSTIC,
};

/// Contacts of one player on the kick connector, D2..0.
const KICKS: u16 = 7;

/// What the harness of a cabinet has wires for (note 12).
#[derive(Clone, Copy, Debug)]
struct Harness {
    players: usize,
    /// Player bits of the buttons.
    buttons: u16,
    /// Player bit of the first button on the kick connector. Those before it
    /// are on the motherboard.
    kick: u16,
    coins: u8,
}

impl Harness {
    const fn of(panel: sets::Panel) -> Self {
        const BOTH: u8 = Switch::COIN1 | Switch::COIN2;
        let (players, buttons, kick, coins) = match panel {
            sets::Panel::SixButtons => (2, Player::BUTTONS, 0x080, BOTH),
            sets::Panel::FourButtons => (2, 0x0f0, 0x040, BOTH),
            sets::Panel::OnePlayer => (1, 0x030, 0x040, Switch::COIN1),
        };
        Self {
            players,
            buttons,
            kick,
            coins,
        }
    }

    /// The part of the input that reaches the boards.
    fn wired(&self, held: CabinetInput) -> CabinetInput {
        const STICK: u16 = Player::UP | Player::DOWN | Player::LEFT | Player::RIGHT;
        let mut wired = CabinetInput::IDLE;
        let players = wired.players.iter_mut().zip(held.players);
        for (to, from) in players.take(self.players) {
            to.bits = from.bits & (STICK | self.buttons | Player::START);
        }
        wired.switches.bits = held.switches.bits & (Switch::TEST | Switch::SERVICE1 | self.coins);
        wired
    }
}

/// The harness and the sound section of a game. The synthetic cabinet is not
/// in the catalogue and has everything.
fn cabinet_of(game: &GameDef) -> (Harness, Profile) {
    let listed = sets::GAMES
        .iter()
        .find(|known| known.set.set_name == game.set.set_name);
    let (panel, profile) = match listed {
        Some(known) if known.sound => (known.panel, Profile::Original),
        Some(known) => (known.panel, Profile::Empty),
        None => (sets::Panel::SixButtons, Profile::Synthetic),
    };
    (Harness::of(panel), profile)
}

/// Contacts of one player on the motherboard.
const KEYS: [(u16, u8); 7] = [
    (Player::UP, 0x01),
    (Player::DOWN, 0x02),
    (Player::LEFT, 0x04),
    (Player::RIGHT, 0x08),
    (0x010, 0x10),
    (0x020, 0x20),
    (0x040, 0x40),
];
const SERVICE: [(u8, u8); 2] = [(Switch::TEST, 0x01), (Switch::SERVICE1, 0x02)];
const COINS: [(u8, u8); 2] = [(Switch::COIN1, 0x10), (Switch::COIN2, 0x20)];

/// The closed contacts on the motherboard and on the game board, for an input
/// that [`Harness::wired`] gave.
fn contacts(harness: &Harness, held: CabinetInput, panel: Panel) -> (motherboard::Cabinet, Kicks) {
    let closed = |rows: &[(u8, u8)]| {
        rows.iter()
            .filter(|(switch, _)| held.switches.bits & switch != 0)
            .fold(0, |bits, (_, contact)| bits | contact)
    };
    let mut cabinet = motherboard::Cabinet {
        players: [0; 4],
        service: closed(&SERVICE),
        system: closed(&COINS),
        panel,
    };
    let mut kicks = Kicks::default();
    for (index, player) in held.players.iter().take(2).enumerate() {
        for (bit, contact) in KEYS {
            if bit < harness.kick && player.bits & bit != 0 {
                cabinet.players[index] |= contact;
            }
        }
        if player.bits & Player::START != 0 {
            cabinet.system |= 1 << index;
        }
        // The comparison connects the kicks to both boards.
        let from_kick = (player.bits & Player::BUTTONS) / harness.kick;
        let pressed = (from_kick & KICKS) as u8;
        cabinet.players[index + 2] = pressed << 4;
        kicks.0[index] = pressed;
    }
    (cabinet, kicks)
}

/// One frame for the speakers (note 10).
fn mix(motherboard: [i16; 2], game: [i16; 2]) -> [i16; 2] {
    [0, 1].map(|side| {
        let sum = i32::from(motherboard[side]) * MOTHERBOARD_GAIN
            + i32::from(game[side]) * GAME_BOARD_GAIN;
        i16::try_from(sum / 100).unwrap_or(if sum < 0 { i16::MIN } else { i16::MAX })
    })
}

/// The geometry engine in the coprocessor socket.
struct Geometry(Gte);

impl Coprocessor for Geometry {
    fn read_data(&mut self, index: u8) -> u32 {
        self.0.read_data(index)
    }

    fn write_data(&mut self, index: u8, value: u32) {
        self.0.write_data(index, value);
    }

    fn read_control(&mut self, index: u8) -> u32 {
        self.0.read_control(index)
    }

    fn write_control(&mut self, index: u8, value: u32) {
        self.0.write_control(index, value);
    }

    fn command(&mut self, operand: u32) -> u8 {
        self.0.command(operand).cycles
    }
}

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    harness: Harness,
    held: CabinetInput,
    cpu: Cpu,
    geometry: Geometry,
    board: CommonBoard<Boards>,
    /// End of the last run. The board is at this tick or after it.
    tick: u64,
    screen: Screen,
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
        let get = |id| regions.get(id).ok_or(StateError::Identity);
        let cipher = |id| {
            let key = get(id)?.try_into().map_err(|_| StateError::Identity)?;
            Ok(Cipher::new(key))
        };
        let (country, data) = (get(sets::COUNTRY)?, get(sets::DATA)?);
        Sockets::new(country, data).map_err(|_| StateError::Identity)?;
        let firmware = get(RegionId::MainCpu)?;
        if firmware.len() != MEMORIES.program_len() as usize {
            return Err(StateError::Identity);
        }
        let seed = match kept {
            Some(bytes) => bytes.try_into().map_err(|_| StateError::InvalidScalar)?,
            None => &[0xff; EEPROM_LEN],
        };
        let (harness, profile) = cabinet_of(game);
        let sound = Sound::new(
            state::SOUND_ROOT,
            profile,
            Regions {
                program: get(RegionId::AudioCpu)?.into(),
                samples: get(RegionId::Samples)?.into(),
                device: get(DEVICE)?.into(),
            },
        )
        .map_err(|_| StateError::Identity)?;
        let config = Config {
            harness,
            sound: *sound.config(),
        };
        let panel = Panel {
            switches: dips & 0x0f,
            ..Panel::default()
        };
        let (contacts, kicks) = contacts(&harness, CabinetInput::IDLE, panel);
        let boards = Boards {
            fittings: Fittings {
                memories: Memories {
                    main: MainMemory::Mebibytes4,
                    large_sound: false,
                    second_video: false,
                },
                ciphers: [cipher(sets::MOTHERBOARD_KEY)?, cipher(sets::GAME_KEY)?],
                delays: Delays::at(SYSTEM_CLOCK_HZ),
            },
            country: country.into(),
            data: data.into(),
            motherboard: Motherboard::new(),
            game: GameBoard::new(),
            exchange: Exchange::IDLE,
            acknowledged: false,
            contacts,
            kicks,
            eeprom: Eeprom::new(EEPROM_ID, EEPROM_WRITE, seed),
            sound,
            held: alloc::vec::Vec::new(),
            serial: SerialPort::new(),
            now: 0,
        };
        let mut board = CommonBoard::new(TIME, GPU, firmware.into(), boards);
        board.picture.wanted = true;
        Ok(Box::new(Self {
            params: Parameters::new(
                game.driver,
                &[dips],
                regions,
                DriverConfig::Zn1Capcom(config),
            ),
            game,
            harness,
            held: CabinetInput::IDLE,
            cpu: Cpu::new(),
            geometry: Geometry(Gte::new()),
            board,
            tick: 0,
            screen: Screen::new(),
        }))
    }

    pub(crate) const fn tick(&self) -> u64 {
        self.tick
    }

    /// The surface as bytes, red first.
    pub(crate) fn frame_rgb(&self) -> alloc::vec::Vec<u8> {
        self.screen.rgb()
    }

    /// Columns in use from the left edge of the surface.
    #[must_use]
    pub const fn width(&self) -> u16 {
        self.screen.width()
    }

    pub(crate) fn eeprom(&self) -> &[u8] {
        self.board.endpoint.eeprom.bytes()
    }

    pub(crate) const fn inputs(&self) -> CabinetInput {
        self.held
    }

    pub(crate) fn set_inputs(&mut self, held: CabinetInput) {
        self.held = self.harness.wired(held);
        let boards = &mut self.board.endpoint;
        let panel = boards.contacts.panel;
        (boards.contacts, boards.kicks) = contacts(&self.harness, self.held, panel);
    }

    pub(crate) fn reset(&mut self) {
        self.cpu = Cpu::new();
        self.geometry = Geometry(Gte::new());
        self.board.reset();
        self.screen.redraw(&mut self.board);
    }

    /// Runs to the first instruction boundary at or after `stop`.
    fn run_to(&mut self, stop: u64) {
        let board = &mut self.board;
        while board.edge() < stop {
            if board.stopped > 0 {
                board.pass_words(stop);
            } else {
                board.begin_stretch(stop);
                self.cpu.set_irq(board.cpu_line());
                self.cpu.run(board, &mut self.geometry);
                // The stretch has charged every clock already.
                board.finish(0);
                board.finish_sound();
                board.serve_transfer();
            }
            self.screen.follow(board);
        }
        let now = board.edge();
        board.endpoint.settle(now);
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let (before, target) = (self.tick, exec.target());
        if target <= before {
            return;
        }
        while self.tick < target {
            let boundary = self.game.driver.next_frame(self.tick);
            let stop = boundary.map_or(target, |at| at.min(target));
            self.run_to(stop);
            self.tick = stop;
            self.hand_out_sound(sink);
            if boundary == Some(stop) {
                let (pixels, width) = self.screen.pixels();
                sink.frame_with_width(stop - 1, pixels, width);
            }
        }
        exec.note_commit(0, target - 1);
        exec.count(|c| c.masters[0].steps += target - before);
    }

    /// Mixes the frames that both halves of the cabinet have made. Both make
    /// every frame before the tick of the board.
    fn hand_out_sound(&mut self, sink: &mut impl Sink) {
        let board = &mut self.board;
        let first = board.sound.next() - board.frames.len() as u64;
        let held = &mut board.endpoint.held;
        debug_assert_eq!(board.frames.len(), held.len());
        for (index, (motherboard, game)) in board.frames.drain(..).zip(held.drain(..)).enumerate() {
            let at = (first + index as u64) * TIME.host_sample();
            sink.audio(at, mix(motherboard, game));
        }
    }
}
