// SPDX-License-Identifier: MPL-2.0
//! Atari System 2: Paperboy and the diagnostic of this project.
//!
//! ## Overview and ports
//! The board owns both processors, the video, the sound and the EEPROM. This
//! file holds what differs between cabinets: slapstic, speech chip, switches,
//! contacts and analog controls.
//!
//! | Paperboy | Board |
//! | --- | --- |
//! | Left button, right button (buttons 1, 2) | `1800` bits 7, 6, low when pressed |
//! | Self-test switch (test) | `1800` bit 15, low when on |
//! | Left, right, auxiliary coin (coins 1–3) | `1840` bits 6, 7, 5, low when closed |
//! | Handlebar X, Y | ADC channels 0, 1, `10`–`F0`, `80` at rest |
//!
//! ## Behaviour and quirks
//! 1. The cabinet has no start contact.
//! 2. The handlebar turns two potentiometers and returns to its centre. X
//!    grows to the right, Y grows when the player pulls. The machine takes
//!    any byte, so a tool can go past the mechanical stops.
//! 3. A bit of a DIP bank is 1 when its switch is on. Switch 8 is bit 0.
//! 4. A new board gets the EEPROM image of its set. A saved image wins.
//! 5. The picture is shown at the end of each field of 416 lines. A sample
//!    whose tick is the cut belongs to the next interval.
//! 6. The project diagnostic shows the handlebar as the colour of the
//!    backdrop and plays a tone.
//!
//! ## Known unknowns
//! Bonus coin code `C0` has no documented meaning.
//!
//! ## References
//! - \[1] MAME 7b4d4c14e943847628522d5b9ea053600ac4faf1,
//!   src/mame/atari/atarisy2.cpp:808-896 (contacts and switches of Paperboy),
//!   1254-1262 (parts of its board), single-source.
//! - \[2] `top-arcade-atarisy2/src/lib.rs` and
//!   docs/research/atari-system-2/README.md.

use crate::{
    Parameters, Sink,
    debug::{self, Cpu, Debuggable, EditError, Isa, Space, report_access, report_instruction},
    state::DriverConfig,
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::cell::OnceCell;
use top_arcade::{
    BoardId, CabinetInput, CabinetSwitches, ClockRatio, DipBank, DipSetting, DipSwitch, DriverInfo,
    GameDef, LoadedRegions, NvramDecl, NvramKind, RegionId, ScreenOrientation, ScreenSpec,
    VisibleRect, romset::atarisy2 as sets,
};
use top_arcade_atarisy2::{
    self as board, Access, Board, FIELD, HEIGHT, Inputs, MASTER_HZ, Part, Processor, Profile,
    Regions, Scalars, WIDTH, Watch, color,
};
use top_core::{Exec, Execution, Size};
use top_state::{Pod, StateError, Stateful};

pub use top_arcade_atarisy2::SAMPLE;
/// Analog value of a handlebar axis that nobody touches.
pub const YOKE_REST: u8 = 0x80;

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

/// Switch bank 6/7A of Paperboy and 720 Degrees.
const COINS: DipBank = DipBank {
    switches: &[
        switch!(
            "atarisy2_coinage",
            0x03,
            0,
            "1c1" = 0,
            "2c1" = 0x01,
            "3c1" = 0x02,
            "4c1" = 0x03
        ),
        switch!(
            "atarisy2_right_coin",
            0x0c,
            0,
            "x1" = 0,
            "x4" = 0x04,
            "x5" = 0x08,
            "x6" = 0x0c
        ),
        switch!("atarisy2_left_coin", 0x10, 0, "x1" = 0, "x2" = 0x10),
        switch!(
            "atarisy2_bonus_coins",
            0xe0,
            0,
            "none" = 0,
            "1_2" = 0x20,
            "1_3" = 0xa0,
            "1_4" = 0x40,
            "1_5" = 0x80,
            "2_4" = 0x60,
            "c0" = 0xc0,
            "free" = 0xe0
        ),
    ],
};

/// The switch banks of Paperboy, 6/7A and 5/6A.
pub const PAPERBOY_DIPS: &[DipBank] = &[
    COINS,
    DipBank {
        switches: &[
            switch!(
                "paperboy_difficulty",
                0x03,
                0,
                "easy" = 0x01,
                "medium" = 0x02,
                "medium_hard" = 0,
                "hard" = 0x03
            ),
            switch!(
                "paperboy_bonus_life",
                0x0c,
                0,
                "10000" = 0x08,
                "15000" = 0,
                "20000" = 0x0c,
                "none" = 0x04
            ),
            switch!(
                "paperboy_lives",
                0x30,
                0,
                "3" = 0x20,
                "4" = 0,
                "5" = 0x30,
                "infinite" = 0x10
            ),
            switch!("paperboy_sw2", 0x40, 0x40, "off" = 0, "on" = 0x40),
            switch!("paperboy_sw1", 0x80, 0x80, "off" = 0, "on" = 0x80),
        ],
    },
];

const fn driver(dips: &'static [DipBank]) -> DriverInfo {
    DriverInfo {
        board_id: BoardId::AtariSystem2,
        epoch: 1,
        clock: ClockRatio::new(MASTER_HZ, 1),
        screen: ScreenSpec {
            width: 640,
            height: 416,
            visible: VisibleRect {
                x: 0,
                y: 0,
                width: 512,
                height: 384,
            },
            orientation: ScreenOrientation::Rot0,
            refresh: ClockRatio::new(MASTER_HZ, FIELD),
            pixel_clock: ClockRatio::new(16_000_000, 1),
        },
        dips,
        nvram: &[NvramDecl {
            key: "eeprom",
            kind: NvramKind::ParallelEeprom,
            length: 512,
            erased: 0xff,
        }],
    }
}

const PAPERBOY_CABINET: DriverInfo = driver(PAPERBOY_DIPS);

macro_rules! game {
    ($set:ident, $title:literal, $driver:ident) => {
        pub const $set: GameDef = GameDef {
            title: $title,
            driver: &$driver,
            set: &sets::$set,
        };
    };
}
game!(PAPERBOY, "Paperboy (rev 3)", PAPERBOY_CABINET);
game!(PAPERBOYR2, "Paperboy (rev 2)", PAPERBOY_CABINET);
game!(PAPERBOYR1, "Paperboy (rev 1)", PAPERBOY_CABINET);
game!(
    DIAGNOSTIC,
    "Atari System 2 board diagnostic",
    PAPERBOY_CABINET
);

/// Members of the diagnostic set in socket order: first instruction and main
/// program of the T-11, program and vectors of the 6502.
///
/// The main program leaves X, Y and the contacts of `1800` at 0200, 0202 and
/// 0204 of the work RAM.
#[must_use]
pub fn diagnostic_programs() -> [Vec<u8>; 4] {
    // T-11 instructions, where `a` is an absolute address.
    const JUMP: u16 = 0o000_137;
    const MOVE_NUMBER_TO_A: u16 = 0o012_737;
    const MOVE_A_TO_A: u16 = 0o013_737;
    const MOVE_A_TO_R0: u16 = 0o013_700;
    const MOVE_A_TO_R1: u16 = 0o013_701;
    const MOVE_R0_TO_A: u16 = 0o010_037;
    const MOVE_R1_TO_A: u16 = 0o010_137;
    const MOVE_NUMBER_TO_R2: u16 = 0o012_702;
    const COUNT_R2_TO_ZERO: u16 = 0o077_201;
    const CLEAR_BITS_OF_R0: u16 = 0o042_700;
    const CLEAR_BITS_OF_R1: u16 = 0o042_701;
    const SET_BITS_OF_R1: u16 = 0o052_701;
    const MERGE_R0_INTO_R1: u16 = 0o050_001;
    const SWAP_BYTES_OF_R1: u16 = 0o000_301;
    // After the addresses that the slapstic answers to.
    const MAIN: u16 = 0x8180;
    const LOOP: u16 = MAIN + 6;

    let words = |list: &[u16]| list.iter().flat_map(|word| word.to_le_bytes()).collect();
    let main = [
        // Release the 6502.
        [MOVE_NUMBER_TO_A, 0, 0x15a0].as_slice(),
        // Convert X, then Y.
        &[MOVE_NUMBER_TO_A, 0, 0x1480],
        &[MOVE_NUMBER_TO_R2, 0x0400, COUNT_R2_TO_ZERO],
        &[MOVE_A_TO_R0, 0x1400],
        &[MOVE_NUMBER_TO_A, 0, 0x1482],
        &[MOVE_NUMBER_TO_R2, 0x0400, COUNT_R2_TO_ZERO],
        &[MOVE_A_TO_R1, 0x1400],
        &[MOVE_R0_TO_A, 0x0200, MOVE_R1_TO_A, 0x0202],
        &[MOVE_A_TO_A, 0x1800, 0x0204],
        // Red and green from Y, blue from X, at full intensity.
        &[CLEAR_BITS_OF_R0, 0xff00, SWAP_BYTES_OF_R1],
        &[CLEAR_BITS_OF_R1, 0x00ff, MERGE_R0_INTO_R1],
        &[SET_BITS_OF_R1, 0x000f, MOVE_R1_TO_A, 0x1100],
        // Keep the watchdog quiet.
        &[MOVE_NUMBER_TO_A, 0, 0x1800, JUMP, LOOP],
    ]
    .concat();
    let sound = vec![
        0xa9, 0x01, 0x8d, 0x7e, 0x18, // sound on
        0xa9, 0x03, 0x8d, 0x0f, 0x18, // POKEY out of initialization
        0xa9, 0xaf, 0x8d, 0x01, 0x18, // pure tone at full volume
        0xa9, 0x40, 0x8d, 0x00, 0x18, // divider
        0x4c, 0x14, 0xf0, // wait here
    ];
    [
        words(&[JUMP, MAIN]),
        words(&main),
        sound,
        words(&[0xf014, 0xf000, 0xf014]),
    ]
}

/// What the player holds. Axes of ADC channels that the cabinet does not use
/// stay at `FF`.
#[derive(Clone, Copy, Debug, Pod)]
pub(crate) struct Held {
    #[id(1)]
    pub input: CabinetInput,
    #[id(2)]
    pub axes: [u8; 4],
}

impl Held {
    const IDLE: Self = Self {
        input: CabinetInput::IDLE,
        axes: [YOKE_REST, YOKE_REST, 0xff, 0xff],
    };

    pub(crate) fn pins(&self) -> Inputs {
        let buttons = self.input.players[0].bits;
        let cabinet = self.input.switches.bits;
        let low = |held: bool, bit: u16| if held { bit } else { 0 };
        let contacts = low(buttons & 0x10 != 0, 0x0080)
            | low(buttons & 0x20 != 0, 0x0040)
            | low(cabinet & CabinetSwitches::TEST != 0, 0x8000);
        let coins = low(cabinet & CabinetSwitches::COIN1 != 0, 0x40)
            | low(cabinet & CabinetSwitches::COIN2 != 0, 0x80)
            | low(cabinet & CabinetSwitches::COIN3 != 0, 0x20);
        Inputs {
            switches: !contacts,
            coins: !coins.to_le_bytes()[0],
            analog: self.axes,
            ..Inputs::RELEASED
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct State {
    #[id(1)]
    pub held: Held,
    #[id(2)]
    pub board: Scalars,
}

pub struct Cabinet {
    pub(crate) params: Parameters,
    pub(crate) game: &'static GameDef,
    pub(crate) board: Board,
    pub(crate) held: Held,
    /// The picture at the cut as RGB, once somebody asked for it.
    pub(crate) rgb: OnceCell<Box<[u8]>>,
    pixels: Box<[u32]>,
}

impl Cabinet {
    pub(crate) fn new(
        game: &'static GameDef,
        regions: &LoadedRegions,
        dips: [u8; 2],
        kept: Option<&[u8]>,
    ) -> Result<Box<Self>, StateError> {
        let profile = Profile {
            slapstic: Part::P105,
            speech: true,
        };
        let get = |id| regions.get(id).ok_or(StateError::Identity);
        let (main, sound) = (get(RegionId::MainCpu)?, get(RegionId::AudioCpu)?);
        let rom = Regions {
            program: main.get(0x8000..0x1_0000).ok_or(StateError::Identity)?,
            banked: main.get(0x1_0000..).ok_or(StateError::Identity)?,
            sound: sound.get(0x4000..).ok_or(StateError::Identity)?,
            tiles: get(RegionId::Graphics)?,
            sprites: get(sets::SPRITES)?,
            characters: get(sets::CHARACTERS)?,
        };
        let eeprom = match kept {
            Some(image) => image,
            None => get(RegionId::NvramDefault)?,
        };
        let eeprom: &[u8; 512] = eeprom.try_into().map_err(|_| StateError::InvalidScalar)?;
        let board = Board::new(profile, &rom, dips, eeprom).map_err(|_| StateError::Identity)?;
        let config = DriverConfig::AtariSystem2(*board.config());
        let mut cabinet = Box::new(Self {
            params: Parameters::new(game.driver, &dips, regions, config),
            game,
            board,
            held: Held::IDLE,
            rgb: OnceCell::new(),
            pixels: vec![0; WIDTH * HEIGHT].into(),
        });
        cabinet.hold(Held::IDLE);
        Ok(cabinet)
    }

    fn hold(&mut self, held: Held) {
        self.held = held;
        self.board.set_inputs(held.pins());
    }

    pub(crate) fn set_inputs(&mut self, input: CabinetInput) {
        self.hold(Held { input, ..self.held });
    }

    /// Sets the handlebar, X first.
    pub(crate) fn set_yoke(&mut self, [x, y]: [u8; 2]) {
        self.hold(Held {
            axes: [x, y, 0xff, 0xff],
            ..self.held
        });
    }

    /// Position of the handlebar, X first.
    #[must_use]
    pub const fn yoke(&self) -> [u8; 2] {
        [self.held.axes[0], self.held.axes[1]]
    }

    /// The picture at the cut. In the middle of a field it is the part drawn
    /// so far.
    pub(crate) fn frame_rgb(&self) -> &[u8] {
        self.rgb.get_or_init(|| {
            let words = self.board.picture().chunks_exact(2);
            words
                .flat_map(|word| color(u16::from_le_bytes([word[0], word[1]])))
                .collect()
        })
    }

    /// Converts the picture of a finished field for the output.
    fn finish_picture(&mut self) {
        let words = self.board.picture().chunks_exact(2);
        for (word, pixel) in words.zip(self.pixels.iter_mut()) {
            let [red, green, blue] = color(u16::from_le_bytes([word[0], word[1]]));
            *pixel = u32::from_be_bytes([255, red, green, blue]);
        }
    }

    pub(crate) fn advance<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let target = exec.target();
        let before = self.board.tick();
        if target <= before {
            return;
        }
        self.rgb = OnceCell::new();
        if X::OBSERVED {
            self.advance_watched(exec, sink);
            return;
        }
        while self.board.tick() < target {
            let frame = self.game.driver.next_frame(self.board.tick());
            let end = target.min(frame.unwrap_or(u64::MAX));
            self.board
                .run_until(end, |tick, sample| sink.audio(tick, sample));
            if frame == Some(end) {
                self.finish_picture();
                sink.frame(end - 1, &self.pixels);
            }
        }
        exec.note_commit(0, target - 1);
        exec.count(|c| c.masters[0].steps += target - before);
    }

    /// The same with a report of each instruction and access. The observer
    /// can lower the target.
    fn advance_watched<X: Exec>(&mut self, exec: &mut Execution<'_, X>, sink: &mut impl Sink) {
        let before = self.board.tick();
        while self.board.tick() < exec.target() {
            let frame = self.game.driver.next_frame(self.board.tick());
            let mut watch = Reports {
                exec,
                end: frame.unwrap_or(u64::MAX),
            };
            self.board
                .run_watched(&mut watch, |tick, sample| sink.audio(tick, sample));
            if frame == Some(self.board.tick()) {
                self.finish_picture();
                sink.frame(self.board.tick() - 1, &self.pixels);
            }
        }
        let steps = self.board.tick() - before;
        exec.count(|c| c.masters[0].steps += steps);
    }
}

/// Turns the reports of the board into events of the kernel.
struct Reports<'a, 'x, X: Exec> {
    exec: &'a mut Execution<'x, X>,
    /// End of the field.
    end: u64,
}

/// Index of the T-11 bus in [`SPACES`]. That of the 6502 is next.
const MAIN_BUS: u8 = board::Space::MainBus as u8;

impl<X: Exec> Watch for Reports<'_, '_, X> {
    const ACTIVE: bool = true;

    fn end(&self) -> u64 {
        self.exec.target().min(self.end)
    }

    fn instruction(&mut self, start: &board::Instruction) {
        let master = start.processor as u8;
        let data = [start.stack, start.opcode];
        report_instruction(self.exec, master, start.pc, data, start.at);
    }

    fn access(&mut self, access: &Access) {
        let access = debug::Access {
            master: access.processor as u8,
            bus: MAIN_BUS + access.processor as u8,
            address: access.address.into(),
            place: access.place.map(|(space, at)| (space as u8, at)),
            size: if access.word { Size::Word } else { Size::Byte },
            data: access.data.into(),
            write: access.write,
            pc: access.pc.map(u32::from),
            at: access.at,
        };
        report_access(self.exec, &access);
    }
}

static CPUS: [Cpu; 2] = [
    Cpu {
        name: "T-11",
        isa: Isa::T11,
        bus: MAIN_BUS,
    },
    Cpu {
        name: "6502",
        isa: Isa::Mos6502,
        bus: MAIN_BUS + 1,
    },
];

/// The spaces of the board, in its order.
static SPACES: [Space; board::Space::ALL.len()] = {
    const NAMES: [&str; board::Space::ALL.len()] = [
        "EEPROM",
        "T-11 bus",
        "6502 bus",
        "Work RAM",
        "Palette RAM",
        "Alphanumerics RAM",
        "Motion object RAM",
        "Playfield RAM",
        "Sound RAM",
        "Banked ROM",
    ];
    let mut spaces = [Space {
        name: "",
        size: 0,
        memory: false,
    }; NAMES.len()];
    let mut index = 0;
    while index < spaces.len() {
        let space = board::Space::ALL[index];
        spaces[index] = Space {
            name: NAMES[index],
            size: space.size(),
            memory: space.is_memory(),
        };
        index += 1;
    }
    spaces
};

fn space(index: u8) -> Option<board::Space> {
    board::Space::ALL.get(usize::from(index)).copied()
}

const fn processor(index: u8) -> Processor {
    if index == 0 {
        Processor::Main
    } else {
        Processor::Sound
    }
}

impl Debuggable for Cabinet {
    fn cpus(&self) -> &'static [Cpu] {
        &CPUS
    }

    fn spaces(&self) -> &'static [Space] {
        &SPACES
    }

    fn peek(&self, index: u8, address: u32) -> Option<u8> {
        self.board.peek(space(index)?, address)
    }

    fn poke(&mut self, index: u8, address: u32, data: u8) -> bool {
        space(index).is_some_and(|space| self.board.poke(space, address, data))
    }

    fn registers(&self, cpu: u8) -> Vec<(&'static str, u16)> {
        self.board.registers(processor(cpu))
    }

    fn set_register(&mut self, cpu: u8, name: &str, value: u32) -> Result<(), EditError> {
        self.board
            .set_register(processor(cpu), name, value)
            .map_err(|error| match error {
                board::EditError::Invalid => EditError::Invalid,
                board::EditError::Busy => EditError::Busy,
            })
    }

    fn between_instructions(&self, cpu: u8) -> bool {
        self.board.between_instructions(processor(cpu))
    }

    fn next_at(&self, cpu: u8) -> u64 {
        self.board.next_at(processor(cpu))
    }

    fn beam(&self) -> (u16, u16) {
        self.board.beam()
    }

    fn next_line(&self) -> u64 {
        self.board.next_line()
    }
}
