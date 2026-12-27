// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0052 §3, and their validation (note 7 of the crate header).

use sha2::{Digest, Sha256};
use top_gamecom::{MACHINE_TAG, input::Inputs, profile::Model};
use top_sm85::{Layout, Sm85, Snapshot};
use top_sm8521::{clock::HALF_TICKS_PER_SUB_PERIOD, file::RegisterFile};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{GamecomTimebase, Time};

use crate::{
    BEHAVIOUR_EPOCH,
    machine::{Machine, Media, TICKS_PER_PERIOD, TICKS_PER_SECOND},
};

const BOARD_CHUNK: [u8; 4] = *b"GCBD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Game.com SM8521; 1 KiB RAM, 16 KiB video RAM, 8 KiB extended RAM, 256 KiB system ROM, plain ROM slots";
/// Memory starts at zero (note 8).
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// No instruction takes more cycles than its 8-bit count, and no cycle is
/// longer than one on the sub oscillator.
const LONGEST_STEP: u64 = u8::MAX as u64 * HALF_TICKS_PER_SUB_PERIOD as u64 * TICKS_PER_PERIOD;
const _: () = assert!(LONGEST_STEP <= u64::MAX - (GamecomTimebase::HORIZON - 1));

/// Launch inputs a state must agree with.
pub struct Parameters {
    model: Model,
    /// The internal ROM, the system ROM and the two slots.
    media: [Medium; 4],
    tables: u64,
    fingerprint: [u8; 16],
}

fn medium(bytes: Option<&[u8]>) -> Medium {
    bytes.map_or(
        Medium {
            hash: [0; 32],
            len: 0,
        },
        |bytes| Medium {
            hash: Sha256::digest(bytes).into(),
            len: bytes.len() as u64,
        },
    )
}

impl Parameters {
    pub(crate) fn new(model: Model, media: &Media) -> Self {
        let [one, two] = &media.cartridges;
        let media = [
            Some(&*media.internal_rom),
            Some(&*media.system_rom),
            one.as_ref().map(crate::Cartridge::rom),
            two.as_ref().map(crate::Cartridge::rom),
        ]
        .map(medium);
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update([model as u8]);
        hash.update(tables.to_be_bytes());
        hash.update(TICKS_PER_SECOND.to_be_bytes());
        hash.update([POWER.profile as u8]);
        hash.update(POWER.seed.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for image in &media {
            hash.update(image.hash);
            hash.update(image.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            model,
            media,
            tables,
            fingerprint,
        }
    }

    pub(crate) const fn model(&self) -> Model {
        self.model
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) fn detached(&self) -> Self {
        Self {
            media: self.media.each_ref().map(|medium| Medium {
                hash: medium.hash,
                len: medium.len,
            }),
            ..*self
        }
    }

    /// Passes the launch identity to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: POWER,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "model",
                    bytes: &[self.model as u8],
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media,
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    model: Model,
    /// The step boundary the machine is at, at or after the cut.
    #[id(2)]
    now: u64,
}

/// What the picture and audio path holds.
#[derive(Clone, Copy, Pod)]
struct PathScalars {
    /// The sound level last given out.
    #[id(1)]
    level: u16,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    registers: RegisterFile,
    #[id(4)]
    inputs: Inputs,
    #[id(5)]
    path: PathScalars,
}

impl Scalars {
    /// A pending release on the cable can only come from the reset button.
    /// The external receive pin keeps its level across that reset.
    pub(crate) fn registers_at_reset(&self) -> bool {
        let mut reset = RegisterFile::reset();
        reset.uart.receive_pin = self.registers.uart.receive_pin;
        self.registers == reset
    }
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(
            board,
            BoardScalars,
            [0, 0, 0, 0],
            BOARD_CHUNK,
            BOARD_VERSION
        );
        $visit!(cpu, Snapshot, [1, 0, 0, 0], Sm85::CHUNK, Sm85::VERSION);
        $visit!(registers, RegisterFile, [2, 0, 0, 0], *b"GCMC", 2_u16);
        $visit!(inputs, Inputs, [4, 0, 0, 0], *b"GCIN", 1_u16);
        $visit!(path, PathScalars, [6, 0, 0, 0], *b"GCAV", 1_u16);
    };
}

impl Machine {
    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Captures every scalar of the machine.
    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        Scalars {
            board: BoardScalars {
                model: self.params.model,
                now: self.now,
            },
            cpu: self.board.cpu.snapshot(),
            registers: self.board.memory.registers,
            inputs: self.board.memory.inputs,
            path: PathScalars { level: self.level },
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.now = s.board.now;
        self.board.cpu.load_scalars(&s.cpu);
        self.board.memory.registers = s.registers;
        self.board.memory.inputs = s.inputs;
        self.level = s.path.level;
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        Sm85::validate(&s.cpu, &Layout::SM8500_SERIES)?;
        if s.board.model == params.model
            && s.registers.is_valid()
            && s.path.level <= crate::MAX_LEVEL
            && s.board.now % TICKS_PER_PERIOD == 0
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let ahead = s.board.now.checked_sub(cut.edge);
        if GamecomTimebase.is_live(cut) && ahead.is_some_and(|ticks| ticks < LONGEST_STEP) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.board.memory.blocks(&mut f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.board.memory.blocks_mut(&mut f);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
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

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
