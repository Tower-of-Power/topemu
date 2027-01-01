// SPDX-License-Identifier: MPL-2.0
//! The board as one saved part: its own registers, its memories and each
//! fitted chip. The ROMs, the DIP switches and the profile are its identity.

use top_6502::{Cpu, M6502, Snapshot};
use top_pokey::{Pokey, PokeyState};
use top_slapstic::{Part, Slapstic};
use top_state::file::{self, Schema, Visitor};
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Stateful, xxh64};
use top_t11::T11;
use top_time::Time;
use top_tms5220::Tms5220;
use top_ym2151::Ym2151;

use crate::{
    Board, Inputs, MODE, Profile, Regions, T11_CLOCK,
    bus::{CONVERSION, Main, WATCHDOG, line_at},
    sound::{HALF_CLOCK, SoundRegisters},
    video::Control,
};

/// The YM2151 crate leaves its identity to the board. CPS-1 uses the same.
const YM2151: ([u8; 4], u16) = (*b"YM21", 1);
/// Longer than any instruction, in T-11 clocks.
const INSTRUCTION: u64 = 200;
/// The first tick that a saved board cannot have, 29 years after power-on. No
/// sum of a tick and a period wraps below it.
pub(crate) const MAX_TICK: u64 = 1 << 62;

pub(crate) fn ram(unit: u8, key: u8, size: usize) -> MemBlock {
    MemBlock::new(
        MemId {
            path: [unit, 0, 0, 0],
            key,
        },
        MemClass::Volatile,
        size,
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Config {
    #[id(1)]
    pub(crate) slapstic: Part,
    #[id(2)]
    pub(crate) speech: bool,
    #[id(3)]
    pub(crate) dips: [u8; 2],
    #[id(4)]
    hashes: [u64; 6],
    #[id(5)]
    versions: [u16; 6],
}

impl Config {
    pub(crate) fn new(profile: Profile, regions: &Regions<'_>, dips: [u8; 2]) -> Self {
        Self {
            slapstic: profile.slapstic,
            speech: profile.speech,
            dips,
            hashes: regions.all().map(|region| xxh64(0, region)),
            versions: [
                T11::VERSION,
                Cpu::<M6502>::VERSION,
                YM2151.1,
                Pokey::VERSION,
                Tms5220::VERSION,
                Slapstic::VERSION,
            ],
        }
    }
}

/// The fields of the board itself. Each chip has a schema of its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    config: Config,
    #[id(2)]
    main: Main,
    #[id(3)]
    inputs: Inputs,
    #[id(4)]
    video: Control,
    #[id(5)]
    sound: SoundRegisters,
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: Registers,
    #[id(2)]
    main: T11,
    #[id(3)]
    sound: Snapshot,
    #[id(4)]
    music: Ym2151,
    #[id(5)]
    effects: [PokeyState; 2],
    #[id(6)]
    speech: Tms5220,
    #[id(7)]
    slapstic: Slapstic,
}

fn part(
    visitor: &mut impl Visitor,
    path: [u8; 4],
    (tag, version): ([u8; 4], u16),
    state: &mut impl Pod,
) -> Result<(), file::Error> {
    let schema = Schema {
        tag,
        version,
        previous: None,
    };
    visitor.instance(path, &schema, state)
}

impl Scalars {
    /// Visits the board and each chip, in path order.
    ///
    /// # Errors
    /// Passes on the error of the visitor.
    pub fn visit_file(&mut self, visitor: &mut impl Visitor) -> Result<(), file::Error> {
        let board = (Board::CHUNK, Board::VERSION);
        part(visitor, [1, 0, 0, 0], board, &mut self.board)?;
        let chip = (T11::CHUNK, T11::VERSION);
        part(visitor, [5, 0, 0, 0], chip, &mut self.main)?;
        let chip = (Cpu::<M6502>::CHUNK, Cpu::<M6502>::VERSION);
        part(visitor, [6, 0, 0, 0], chip, &mut self.sound)?;
        part(visitor, [7, 0, 0, 0], YM2151, &mut self.music)?;
        let chip = (Pokey::CHUNK, Pokey::VERSION);
        part(visitor, [8, 0, 0, 0], chip, &mut self.effects[0])?;
        part(visitor, [8, 0, 1, 0], chip, &mut self.effects[1])?;
        let chip = (Tms5220::CHUNK, Tms5220::VERSION);
        part(visitor, [9, 0, 0, 0], chip, &mut self.speech)?;
        let chip = (Slapstic::CHUNK, Slapstic::VERSION);
        part(visitor, [10, 0, 0, 0], chip, &mut self.slapstic)
    }

    pub fn hashes(&self, mut visit: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($unit:literal, $instance:literal, $tag:expr, $value:expr) => {{
                let path = [$unit, 0, $instance, 0];
                visit(path, $tag, top_state::scalar_hash(path, $tag, $value));
            }};
        }
        hash!(1, 0, Board::CHUNK, &self.board);
        hash!(5, 0, T11::CHUNK, &self.main);
        hash!(6, 0, Cpu::<M6502>::CHUNK, &self.sound);
        hash!(7, 0, YM2151.0, &self.music);
        hash!(8, 0, Pokey::CHUNK, &self.effects[0]);
        hash!(8, 1, Pokey::CHUNK, &self.effects[1]);
        hash!(9, 0, Tms5220::CHUNK, &self.speech);
        hash!(10, 0, Slapstic::CHUNK, &self.slapstic);
    }

    #[must_use]
    pub const fn inputs(&self) -> Inputs {
        self.board.inputs
    }

    #[must_use]
    pub const fn tick(&self) -> u64 {
        self.board.main.tick
    }
}

impl Main {
    fn valid(&self) -> bool {
        self.tick < MAX_TICK
            && self.at >= self.tick
            && self.at - self.tick <= INSTRUCTION * T11_CLOCK
            && self.watchdog >= self.tick
            && self.watchdog <= self.at.saturating_add(WATCHDOG)
            && self.converted_at <= self.at.saturating_add(CONVERSION)
            && self.banks.iter().all(|&bank| bank < 64)
            && self.enables < 16
            && self.requests < 16
    }
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"AAS2";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.hw.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &Scalars) {
        let hw = &mut self.hw;
        hw.main = src.board.main;
        hw.inputs = src.board.inputs;
        hw.video.control = src.board.video;
        hw.sound.registers = src.board.sound;
        self.cpu = src.main;
        hw.sound.cpu.load_scalars(&src.sound);
        hw.sound.music = src.music;
        for (pokey, state) in hw.sound.pokeys.iter_mut().zip(&src.effects) {
            pokey.load_scalars(state);
        }
        hw.sound.speech = src.speech;
        hw.slapstic = src.slapstic;
    }

    fn validate(src: &Scalars, cfg: &Config) -> Result<(), StateError> {
        let board = &src.board;
        if board.config != *cfg {
            return Err(StateError::Identity);
        }
        let last = src.tick().saturating_sub(1);
        if !board.main.valid()
            || !board.video.valid(line_at(last))
            || !board.sound.valid(last, cfg.speech)
            || !src.music.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        src.main.validate(MODE)?;
        Cpu::<M6502>::validate(&src.sound, &())?;
        for state in &src.effects {
            Pokey::validate(state, &())?;
            let mut pokey = Pokey::new();
            pokey.load_scalars(state);
            if pokey.half_clock() != last / HALF_CLOCK {
                return Err(StateError::InvalidScalar);
            }
        }
        src.speech.validate()?;
        src.slapstic.validate(cfg.slapstic)
    }

    fn validate_cut(src: &Scalars, cfg: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(src.tick()) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(src, cfg)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut visit: F) {
        let hw = &self.hw;
        visit(&hw.work);
        visit(&hw.video.palette);
        visit(&hw.video.characters);
        visit(&hw.video.objects);
        visit(&hw.video.playfield);
        visit(&hw.video.frame);
        visit(&hw.sound.work);
        visit(&hw.sound.eeprom);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut visit: F) {
        let hw = &mut self.hw;
        visit(&mut hw.work);
        visit(&mut hw.video.palette);
        visit(&mut hw.video.characters);
        visit(&mut hw.video.objects);
        visit(&mut hw.video.playfield);
        visit(&mut hw.video.frame);
        visit(&mut hw.sound.work);
        visit(&mut hw.sound.eeprom);
        hw.video.restored();
    }
}

impl Board {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let hw = &self.hw;
        let mut effects = [PokeyState::default(); 2];
        for (pokey, state) in hw.sound.pokeys.iter().zip(&mut effects) {
            pokey.save_scalars(state);
        }
        Scalars {
            board: Registers {
                config: hw.config,
                main: hw.main,
                inputs: hw.inputs,
                video: hw.video.control,
                sound: hw.sound.registers,
            },
            main: self.cpu,
            sound: hw.sound.cpu.snapshot(),
            music: hw.sound.music,
            effects,
            speech: hw.sound.speech,
            slapstic: hw.slapstic,
        }
    }
}
