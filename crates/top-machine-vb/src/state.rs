// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0046 section 3, and their validation (behaviour 7 of the crate
//! header).

use sha2::{Digest, Sha256};
use top_cart::vb::Pak;
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PcfxTimebase, Time};
use top_v810::{BusState, NvcCpu, NvcRegisters, Snapshot};
use top_vb::{
    link::Link,
    map::WaitControl,
    pad::{Pad, button},
    timer::Timer,
};
use top_vip::{FRAME_CLOCKS, VipState};
use top_vsu::{CLOCKS_PER_SAMPLE, CPU_CLOCKS_PER_CLOCK, VsuState};

use crate::{
    BEHAVIOUR_EPOCH, MACHINE_TAG,
    machine::Machine,
    output::{SOUND_REVISION, Sound},
    run::{CLOCK, valid_cut},
};

const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const CPU_OWN_PATH: [u8; 4] = [1, 1, 0, 0];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const SOUND_PATH: [u8; 4] = [3, 0, 0, 0];
const TIMER_PATH: [u8; 4] = [5, 0, 0, 0];
const PAD_PATH: [u8; 4] = [6, 0, 0, 0];
const LINK_PATH: [u8; 4] = [7, 0, 0, 0];
const OUTPUT_PATH: [u8; 4] = [8, 0, 0, 0];

const BOARD_CHUNK: [u8; 4] = *b"VBBD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] =
    b"Virtual Boy NVC/VIP/VSU; 64 KiB work RAM, timer, pad, link, game pak; no wait states";

/// Every memory starts at zero, whatever the host's fill choice (U-4123).
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// No bus beat is open at a cut. The processor asks for a beat after it has
/// paid the clocks, and the machine answers in the same step.
const NO_BEAT: Option<BusState> = None;

/// Launch inputs a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    /// Digest and length of the pak ROM.
    rom: ([u8; 32], u64),
    /// Bytes of battery RAM, big-endian.
    ram_bytes: [u8; 8],
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(pak: &Pak) -> Self {
        let rom = (Sha256::digest(pak.rom()).into(), pak.rom().len() as u64);
        let ram_bytes = (pak.ram().map_or(0, MemBlock::len) as u64).to_be_bytes();
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(ram_bytes);
        hash.update(tables.to_be_bytes());
        hash.update(PcfxTimebase::RATE.to_be_bytes());
        hash.update(CLOCK.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update(SOUND_REVISION.to_be_bytes());
        hash.update(top_v810::BEHAVIOUR_REV.to_be_bytes());
        hash.update(rom.0);
        hash.update(rom.1.to_be_bytes());
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            rom,
            ram_bytes,
            tables,
            fingerprint,
        }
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
                    name: "battery RAM",
                    bytes: &self.ram_bytes,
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
            manifest: &[Medium {
                hash: self.rom.0,
                len: self.rom.1,
            }],
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct BoardScalars {
    /// Processor clocks since power-on: the cut.
    #[id(1)]
    clock: u64,
    #[id(2)]
    wait: WaitControl,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct PadScalars {
    #[id(1)]
    port: Pad,
    /// The buttons held, without the signature bit.
    #[id(2)]
    held: u16,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Snapshot,
    /// What the console's processor adds to the shared layout (U-4122).
    #[id(3)]
    cpu_own: NvcRegisters,
    #[id(4)]
    video: VipState,
    #[id(5)]
    sound: VsuState,
    #[id(6)]
    timer: Timer,
    #[id(7)]
    pad: PadScalars,
    #[id(8)]
    link: Link,
    /// The sound path. The lit columns are a memory on the same path.
    #[id(9)]
    output: Sound,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(cpu, Snapshot, CPU_PATH, *b"V810", 1_u16);
        $visit!(cpu_own, NvcRegisters, CPU_OWN_PATH, *b"VBSR", 1_u16);
        $visit!(video, VipState, VIDEO_PATH, *b"VBVI", 1_u16);
        $visit!(sound, VsuState, SOUND_PATH, *b"VBSU", 1_u16);
        $visit!(timer, Timer, TIMER_PATH, *b"VBTM", 1_u16);
        $visit!(pad, PadScalars, PAD_PATH, *b"VBPD", 1_u16);
        $visit!(link, Link, LINK_PATH, *b"VBLK", 1_u16);
        $visit!(output, Sound, OUTPUT_PATH, *b"VBAV", 1_u16);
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
    pub fn scalars(&self) -> Scalars {
        let board = &self.parts.board;
        Scalars {
            board: BoardScalars {
                clock: self.clock,
                wait: board.wait,
            },
            cpu: self.cpu.snapshot(),
            cpu_own: self.cpu.own_registers(),
            video: *self.parts.vip.state(),
            sound: *self.parts.vsu.state(),
            timer: board.timer,
            pad: PadScalars {
                port: board.pad,
                held: self.held,
            },
            link: board.link,
            output: self.sound,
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
        self.cpu
            .restore(s.cpu, NO_BEAT)
            .expect("validated processor snapshot");
        self.cpu.restore_own_registers(s.cpu_own);
        self.clock = s.board.clock;
        self.held = s.pad.held;
        self.sound = s.output;
        self.parts.vip.restore(s.video);
        self.parts.vsu.restore(s.sound);
        let board = &mut self.parts.board;
        board.wait = s.board.wait;
        board.timer = s.timer;
        board.pad = s.pad.port;
        board.link = s.link;
    }

    fn validate(s: &Scalars, _: &Parameters) -> Result<(), StateError> {
        NvcCpu::new().restore(s.cpu, NO_BEAT)?;
        if !s.video.valid() || s.pad.held & button::SIGNATURE != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let clock = s.board.clock;
        // Neither chip ever stops, so the time fixes where both are.
        let sample = clock / u64::from(CPU_CLOCKS_PER_CLOCK) % u64::from(CLOCKS_PER_SAMPLE);
        if !valid_cut(cut)
            || clock.checked_mul(CLOCK) != Some(cut.edge)
            || clock % u64::from(FRAME_CLOCKS) != u64::from(s.video.phase)
            || sample != u64::from(s.sound.sample_phase)
            || !s.output.valid(clock)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(self.parts.board.ram());
        f(self.parts.vip.memory());
        if let Some(ram) = self.parts.pak.ram() {
            f(ram);
        }
        f(self.picture.memory());
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(self.parts.board.ram_mut());
        f(self.parts.vip.memory_mut());
        if let Some(ram) = self.parts.pak.ram_mut() {
            f(ram);
        }
        f(self.picture.memory_mut());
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
