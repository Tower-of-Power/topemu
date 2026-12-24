// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0048 section 3, and their validation (note 6 of the crate header).

use sha2::{Digest, Sha256};
use top_audio::a2600::TiaMixer;
use top_i8244::I8244;
use top_mcs48::Mcs48;
use top_odyssey2::{
    MACHINE_TAG,
    cartridge::Board,
    controls::{ExternalRam, Joysticks, Keyboard},
    profile::Model,
};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{Odyssey2Timebase, Time};

use crate::{
    BEHAVIOUR_EPOCH, Cartridge, CharacterRom, Firmware, Machine,
    machine::{timebase, video_model},
    output::{SOUND_REVISION, sound_valid},
    run::valid_cut,
};

const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const SLOT_PATH: [u8; 4] = [3, 0, 0, 0];
const CONTROLS_PATH: [u8; 4] = [4, 0, 0, 0];
const AUDIO_PATH: [u8; 4] = [5, 0, 0, 0];

const BOARD_CHUNK: [u8; 4] = *b"O2BD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Odyssey2/Videopac 8048 + 8244/8245; 128 byte external RAM, 48 key keyboard, two joysticks, cartridge slot";

/// Both RAMs start at zero (note 5), whatever the host's fill choice.
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// Launch inputs a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    pub(crate) model: Model,
    /// Board in the slot, if a cartridge is inserted.
    board: Option<Board>,
    /// Digest and length of the firmware, the character ROM and the
    /// cartridge. An empty slot has length zero.
    media: [([u8; 32], u64); 3],
    geometry: [u8; 2],
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(
        model: Model,
        firmware: &Firmware,
        characters: &CharacterRom,
        cartridge: Option<&Cartridge>,
    ) -> Self {
        let medium = |bytes: &[u8]| (Sha256::digest(bytes).into(), bytes.len() as u64);
        let media = [
            medium(firmware),
            medium(&characters.0),
            cartridge.map_or(([0; 32], 0), |cartridge| medium(cartridge.dump())),
        ];
        let board = cartridge.map(Cartridge::board);
        let geometry = [
            match model {
                Model::Odyssey2 => 0,
                Model::VideopacG7000 => 1,
                Model::PhilipsC52 => 2,
                Model::OdysseyBrazil => 3,
            },
            match board {
                None => 0,
                Some(Board::Standard) => 1,
                Some(Board::DecodesA10) => 2,
                Some(Board::DecodesA10Padded) => 3,
                Some(Board::DataReadable) => 4,
                Some(Board::Latched) => 5,
            },
        ];
        let tables = Machine::resource_table().fingerprint();
        let (numerator, denominator) = timebase(model).rate();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(geometry);
        hash.update(tables.to_be_bytes());
        hash.update(numerator.to_be_bytes());
        hash.update(denominator.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update(SOUND_REVISION.to_be_bytes());
        for (digest, len) in &media {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            model,
            board,
            media,
            geometry,
            tables,
            fingerprint,
        }
    }

    const fn timebase(&self) -> Odyssey2Timebase {
        timebase(self.model)
    }

    /// Pass the launch identity to the state file codec.
    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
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
                    name: "geometry",
                    bytes: &self.geometry,
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
                IdentityField {
                    name: "sound projection",
                    bytes: &SOUND_REVISION.to_be_bytes(),
                },
            ],
            manifest: &self.media.map(|(hash, len)| Medium { hash, len }),
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct BoardScalars {
    /// Tick at which the next machine cycle begins: the cut.
    #[id(1)]
    cycle: u64,
    #[id(2)]
    ram: ExternalRam,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct SlotScalars {
    /// Bank latch of the latched board, zero on every other.
    #[id(1)]
    bank_latch: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct ControlScalars {
    #[id(1)]
    keyboard: Keyboard,
    #[id(2)]
    joysticks: Joysticks,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: top_mcs48::Registers,
    #[id(3)]
    video: top_i8244::Registers,
    #[id(4)]
    slot: SlotScalars,
    #[id(5)]
    controls: ControlScalars,
    /// The sound path: held level, open frame and its partial area.
    #[id(6)]
    audio: TiaMixer,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(
            cpu,
            top_mcs48::Registers,
            CPU_PATH,
            Mcs48::CHUNK,
            Mcs48::VERSION
        );
        $visit!(
            video,
            top_i8244::Registers,
            VIDEO_PATH,
            I8244::CHUNK,
            I8244::VERSION
        );
        $visit!(slot, SlotScalars, SLOT_PATH, *b"O2SL", 1_u16);
        $visit!(controls, ControlScalars, CONTROLS_PATH, *b"O2CN", 1_u16);
        $visit!(audio, TiaMixer, AUDIO_PATH, *b"O2AU", 1_u16);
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

    /// Capture every scalar of the machine.
    #[must_use]
    pub const fn scalars(&self) -> Scalars {
        let console = &self.console;
        Scalars {
            board: BoardScalars {
                cycle: console.cycle,
                ram: console.ram,
            },
            cpu: self.cpu.snapshot(),
            video: *console.video.registers(),
            slot: SlotScalars {
                bank_latch: console.bank_latch,
            },
            controls: ControlScalars {
                keyboard: console.keyboard,
                joysticks: console.joysticks,
            },
            audio: console.mixer,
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
        self.cpu.load_scalars(&s.cpu);
        let console = &mut self.console;
        console.video.load_scalars(&s.video);
        console.ram = s.board.ram;
        console.keyboard = s.controls.keyboard;
        console.joysticks = s.controls.joysticks;
        console.bank_latch = s.slot.bank_latch;
        // The rest follows from these at the end of a machine cycle: the
        // board sees the processor's port latches, and the video chip has
        // reached the cut.
        console.port1 = s.cpu.p1;
        console.port2 = s.cpu.p2;
        console.cycle = s.board.cycle;
        console.next_half_dot = s.board.cycle;
        let signals = console.video.signals();
        console.vblank = signals.vblank;
        console.sound = signals.sound;
        console.mixer = s.audio;
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        Mcs48::validate(&s.cpu, &top_mcs48::Model::I8048)?;
        I8244::validate(&s.video, &video_model(params.model))?;
        let latched = matches!(params.board, Some(Board::Latched));
        if (!latched && s.slot.bank_latch != 0)
            || !s.controls.keyboard.is_valid()
            || !s.controls.joysticks.is_valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let grid = params.timebase();
        let model = video_model(params.model);
        // The beam starts at half dot 0 of line 0 and never stops.
        let line = u64::from(model.half_dots());
        let beam = (cut.edge / grid.half_dot()) % (line * u64::from(model.lines()));
        if !valid_cut(cut)
            || cut.edge % grid.machine_cycle() != 0
            || s.board.cycle != cut.edge
            || beam != u64::from(s.video.line) * line + u64::from(s.video.half_dot)
            || !sound_valid(&s.audio, grid, cut.edge, s.video.sound_level())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}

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
