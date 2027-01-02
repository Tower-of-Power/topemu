// SPDX-License-Identifier: MPL-2.0
//! Saved state of the cabinet: one instance per unit, and their validation.

use super::{
    Cabinet, Geometry, Harness, TIME, contacts,
    endpoint::{Exchange, sound_tick},
};
use top_arcade::CabinetInput;
use top_arcade_psx::{
    capcom::GameBoard,
    motherboard::Motherboard,
    sound::{self, Sound},
};
use top_eeprom_at28c16::Eeprom;
use top_gte::Gte;
use top_mdec::Mdec;
use top_psx::{BoardState, SerialPort, state::LONGEST_PART};
use top_psx_gpu::Gpu;
use top_psx_spu::Spu;
use top_r3000::Cpu;
use top_state::{
    MemBlock, Pod, Put, StateError, Stateful,
    file::{self, Schema, Visitor},
    scalar_hash,
};
use top_time::{DomainId, Time};

/// First part of the path of the sound section.
pub(super) const SOUND_ROOT: u8 = 5;
const BOARDS_CHUNK: [u8; 4] = *b"AZN1";

/// What a state must agree with, besides the identity of the launch.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub(super) harness: Harness,
    pub(super) sound: sound::Config,
}

/// The motherboard and the game board outside their chips.
#[derive(Clone, Copy, Pod)]
pub struct BoardsState {
    #[id(1)]
    motherboard: Motherboard,
    #[id(2)]
    game: GameBoard,
    #[id(3)]
    exchange: Exchange,
    #[id(4)]
    acknowledged: bool,
    #[id(5)]
    serial: SerialPort,
    /// What the players hold. The operator switches belong to the launch.
    #[id(6)]
    held: CabinetInput,
}

/// Every scalar of the cabinet.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardState,
    #[id(2)]
    cpu: top_r3000::Snapshot,
    #[id(3)]
    geometry: top_gte::Snapshot,
    #[id(4)]
    mdec: top_mdec::Snapshot,
    #[id(5)]
    gpu: top_psx_gpu::State,
    #[id(6)]
    spu: top_psx_spu::State,
    #[id(7)]
    eeprom: top_eeprom_at28c16::State,
    #[id(8)]
    section: sound::Scalars,
    #[id(9)]
    boards: BoardsState,
}

// The sound section has instances of its own between the last two.
macro_rules! first_instances {
    ($visit:ident) => {
        $visit!(
            board,
            BoardState,
            [1, 0, 0, 0],
            BoardState::CHUNK,
            BoardState::VERSION
        );
        $visit!(cpu, top_r3000::Snapshot, [1, 1, 0, 0], *b"PXCP", 1_u16);
        $visit!(geometry, top_gte::Snapshot, [1, 2, 0, 0], *b"PXGT", 1_u16);
        $visit!(mdec, top_mdec::Snapshot, [1, 3, 0, 0], *b"PXMD", 1_u16);
        $visit!(gpu, top_psx_gpu::State, [2, 0, 0, 0], *b"PXGP", 3_u16);
        $visit!(spu, top_psx_spu::State, [3, 0, 0, 0], *b"PXSP", 1_u16);
        $visit!(
            eeprom,
            top_eeprom_at28c16::State,
            super::EEPROM_ID.path,
            Eeprom::CHUNK,
            Eeprom::VERSION
        );
    };
}

macro_rules! last_instances {
    ($visit:ident) => {
        $visit!(boards, BoardsState, [6, 0, 0, 0], BOARDS_CHUNK, 1_u16);
    };
}

#[test]
fn board_layout_is_locked() {
    file::assert_locked_layout(BOARDS_CHUNK, 1, file::layout::<BoardsState>());
}

/// The chips that check their own state, filled from it.
struct Chips {
    cpu: Cpu,
    geometry: Gte,
    mdec: Mdec,
    gpu: Gpu,
    spu: Spu,
}

impl Chips {
    fn restore(s: &Scalars) -> Result<Self, StateError> {
        let mut chips = Self {
            cpu: Cpu::new(),
            geometry: Gte::new(),
            mdec: Mdec::new(),
            gpu: Gpu::new(super::GPU),
            spu: Spu::new(),
        };
        chips.cpu.restore(&s.cpu)?;
        chips.geometry.restore(s.geometry)?;
        chips.mdec.restore(s.mdec)?;
        chips.gpu.restore(&s.gpu)?;
        chips.spu.restore(&s.spu)?;
        Ok(chips)
    }
}

#[cfg(test)]
impl Scalars {
    /// A byte is on its way over serial interface 0.
    pub(super) fn byte_moves(&self) -> bool {
        self.boards.exchange.wait().is_some()
    }

    pub(super) const fn eeprom_writes(&self) -> bool {
        self.eeprom.deadline().is_some()
    }

    pub(super) fn set_eeprom(&mut self, chip: &Eeprom) {
        chip.save_scalars(&mut self.eeprom);
    }
}

impl Scalars {
    /// Checks a state at `cut`. Everything that waits for an access has been
    /// brought to the tick of the board (note 7 of the driver).
    pub(crate) fn validate_cut(&self, config: &Config, cut: Time) -> Result<(), StateError> {
        let chips = Chips::restore(self)?;
        let now = self.board.check(&chips.gpu, TIME)?;
        Sound::validate(&self.section, &config.sound)?;
        Eeprom::validate(&self.eeprom, &())?;
        let ahead = now.checked_sub(cut.edge);
        let held = self.boards.held;
        if cut.domain == DomainId::Arcade
            && now < TIME.horizon()
            && ahead.is_some_and(|ticks| ticks < LONGEST_PART * TIME.system_clock())
            && self.section.tick() == sound_tick(now)
            && self
                .eeprom
                .deadline()
                .is_none_or(|end| now < end && end - now <= super::EEPROM_WRITE)
            && held.valid()
            && config.harness.wired(held) == held
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    pub(crate) fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        first_instances!(describe);
        sound::Scalars::describe_instances(SOUND_ROOT, w);
        last_instances!(describe);
    }

    pub(crate) fn hashes(&self, mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, scalar_hash($path, $tag, &self.$field));
            };
        }
        first_instances!(hash);
        self.section.hashes(SOUND_ROOT, &mut f);
        last_instances!(hash);
    }

    pub(crate) fn visit_file<V: Visitor>(&mut self, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut self.$field,
                )?;
            };
        }
        first_instances!(visit);
        self.section.visit_file(SOUND_ROOT, visitor)?;
        last_instances!(visit);
        Ok(())
    }
}

impl Cabinet {
    pub(crate) fn scalars(&self) -> Scalars {
        let board = &self.board;
        let boards = &board.endpoint;
        let mut eeprom = top_eeprom_at28c16::State::IDLE;
        boards.eeprom.save_scalars(&mut eeprom);
        Scalars {
            board: board.state(),
            cpu: *self.cpu.snapshot(),
            geometry: self.geometry.0.snapshot(),
            mdec: board.mdec.snapshot(),
            gpu: *board.gpu.state(),
            spu: *board.spu.state(),
            eeprom,
            section: boards.sound.scalars(),
            boards: BoardsState {
                motherboard: boards.motherboard,
                game: boards.game,
                exchange: boards.exchange,
                acknowledged: boards.acknowledged,
                serial: boards.serial,
                held: self.held,
            },
        }
    }

    /// Loads a checked state at tick `cut`. The memories are loaded already.
    pub(crate) fn load_scalars(&mut self, s: &Scalars, cut: u64) {
        let Ok(chips) = Chips::restore(s) else {
            unreachable!("the kernel validates a state before it loads it");
        };
        self.tick = cut;
        self.cpu = chips.cpu;
        self.geometry = Geometry(chips.geometry);
        let board = &mut self.board;
        board.set_state(&s.board);
        board.mdec = chips.mdec;
        board.gpu = chips.gpu;
        board.spu = chips.spu;
        board.frames.clear();
        let now = board.edge();
        let boards = &mut board.endpoint;
        boards.eeprom.load_scalars(&s.eeprom);
        boards.sound.load_scalars(&s.section);
        boards.held.clear();
        boards.now = now;
        boards.motherboard = s.boards.motherboard;
        boards.game = s.boards.game;
        boards.exchange = s.boards.exchange;
        boards.acknowledged = s.boards.acknowledged;
        boards.serial = s.boards.serial;
        self.held = s.boards.held;
        let panel = boards.contacts.panel;
        (boards.contacts, boards.kicks) = contacts(&self.harness, self.held, panel);
        self.screen.redraw(&mut self.board);
    }

    pub(crate) fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.board.ram);
        f(&self.board.scratchpad);
        f(self.board.video_memory.block());
        f(self.board.sound_memory.block());
        self.board.endpoint.eeprom.blocks(&mut f);
        self.board.endpoint.sound.blocks(f);
    }

    pub(crate) fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.board.ram);
        f(&mut self.board.scratchpad);
        f(self.board.video_memory.block_mut());
        f(self.board.sound_memory.block_mut());
        self.board.endpoint.eeprom.blocks_mut(&mut f);
        self.board.endpoint.sound.blocks_mut(f);
    }
}
