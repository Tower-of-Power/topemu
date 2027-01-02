// SPDX-License-Identifier: MPL-2.0
//! Saved layouts of a board. Path 1 is the board, 2 the CPU, 3 the video chip,
//! 4 the sound chip, 5 the EEPROM and 6 the speaker.
//!
//! # Behaviour and quirks
//! 1. The place of the beam follows from the tick, so it is not saved. The
//!    same holds for the objects of each line, which come from the memories.
//! 2. The picture is a memory. A cut inside a field shows lines of two
//!    fields, and the old ones cannot be drawn again.
//! 3. A state is refused unless the board could have stopped like that:
//!    grants agree with the requests of the CPU, and everything that the
//!    board settles before a cut is settled.
//! 4. ROMs are not saved. The machine compares their hashes.
//! 5. The boards have the same scalars. The set keeps their states apart.
//!    The PS6807 has a smaller memory and a wider picture than the PS6406B,
//!    so the schema of a state differs too.
//! 6. The closed contacts must be ones that the harness of the set can close.
//! 7. Only PS4 can move the sample pages and the panel columns from where
//!    they are at power-on.

use crate::{
    Board, Clock, Irq, Profile, Region,
    board::{CPU, SERIAL},
    bus::{AHEAD, Registers},
    clock::LOCAL,
    map::Map,
    sound::Sound,
};
use top_audio::StereoBox;
use top_eeprom_93c46::{Bytes256, Eeprom93c56, State56};
use top_sh7604::Sh7604;
use top_state::{
    MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Schema, Visitor},
};
use top_time::Time;
use top_ymf278b::Ymf278b;

const SPEAKER: [u8; 4] = *b"APSR";

/// What is fixed while a board lives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Config {
    pub(crate) profile: Profile,
    pub(crate) region: Region,
}

impl Config {
    /// Ordered CPU revisions for the save and rewind identities.
    #[must_use]
    pub fn cpu_revisions() -> u64 {
        top_sh7604::CONTINUATION_REVISIONS
            .into_iter()
            .fold(0, |packed, revision| (packed << 16) | u64::from(revision))
    }

    #[must_use]
    pub const fn profile(&self) -> Profile {
        self.profile
    }

    #[must_use]
    pub const fn region(&self) -> Region {
        self.region
    }
}

#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    pub(crate) board: Registers,
    #[id(2)]
    pub(crate) cpu: top_sh7604::Scalars,
    #[id(3)]
    pub(crate) eeprom: State56,
    #[id(4)]
    pub(crate) sound: top_ymf278b::State,
    #[id(5)]
    pub(crate) speaker: StereoBox,
}

impl Board {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut cpu = *self.cpu.state();
        self.cpu.save_scalars(&mut cpu);
        let mut eeprom = State56::reset();
        self.io.eeprom.save_scalars(&mut eeprom);
        let (sound, speaker) = self.io.sound.save();
        Scalars {
            board: self.io.regs,
            cpu,
            eeprom,
            sound,
            speaker,
        }
    }
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, Registers, [1, 0, 0, 0], Board::CHUNK, Board::VERSION);
        $visit!(
            cpu,
            top_sh7604::Scalars,
            [2, 0, 0, 0],
            Sh7604::CHUNK,
            Sh7604::VERSION
        );
        $visit!(
            sound,
            top_ymf278b::State,
            [4, 0, 0, 0],
            Ymf278b::CHUNK,
            Ymf278b::VERSION
        );
        $visit!(
            eeprom,
            State56,
            [5, 0, 0, 0],
            Eeprom93c56::CHUNK,
            Eeprom93c56::VERSION
        );
        $visit!(speaker, StereoBox, [6, 0, 0, 0], SPEAKER, 1_u16);
    };
}

impl Stateful for Board {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"APSB";
    const VERSION: u16 = 3;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.io.regs = s.board;
        self.cpu.load_scalars(&s.cpu);
        self.io.eeprom.load_scalars(&s.eeprom);
        self.io.sound.load(&s.sound, s.speaker);
        self.io.resume();
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        let tick = s.board.tick;
        let clock = Clock::new(config.profile.raster());
        let map = Map::of(config.profile.board());
        let irq = s.board.pending.has(Irq::Sound);
        if !Sound::valid(&s.sound, s.speaker, clock, tick, irq) {
            return Err(StateError::InvalidScalar);
        }
        let cut = clock.clock_from(tick);
        Sh7604::validate_cut(&s.cpu, &CPU, Time::arcade(tick))?;
        Eeprom93c56::validate(&s.eeprom, &Bytes256)?;
        let programs = s
            .eeprom
            .busy_until()
            .is_none_or(|end| (cut..=cut + SERIAL.write_all).contains(&end));
        if !programs
            || s.cpu.nmi_seen() != 0
            || s.cpu.now % LOCAL != 0
            || s.cpu.now > (cut + AHEAD) * LOCAL
            || !s.board.contacts.valid(config.profile.harness())
            || !s.board.selects(config.profile.board())
            || !s.board.valid(&s.cpu, cut, &map)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, config: &Config, cut: Time) -> Result<(), StateError> {
        if cut != Time::arcade(s.board.tick) {
            return Err(StateError::InvalidScalar);
        }
        Self::validate(s, config)
    }

    fn validate_attachments(&self, s: &Scalars) -> Result<(), StateError> {
        self.cpu.validate_attachments(&s.cpu)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.io.work);
        self.cpu.blocks(&mut f);
        self.io.video.blocks(&mut f);
        self.io.eeprom.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.io.work);
        self.cpu.blocks_mut(&mut f);
        self.io.video.blocks_mut(&mut f);
        self.io.eeprom.blocks_mut(f);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Board {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

#[test]
fn board_layouts_are_locked() {
    macro_rules! check {
        ($field:ident,$ty:ty,$path:expr,$tag:expr,$version:expr) => {
            file::assert_locked_layout($tag, $version, file::layout::<$ty>());
        };
    }
    instances!(check);
}
