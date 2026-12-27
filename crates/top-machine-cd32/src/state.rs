// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths of
//! ADR-0057 §3, and their validation.

use sha2::{Digest, Sha256};
use top_aga::alice::Alice;
use top_aga::lisa::chip::Lisa;
use top_cd32::Standard;
use top_cd32::pad::Buttons;
use top_cd32::port::{Held, Port};
use top_cia8520::CiaState;
use top_m68020::cpu::Cpu;
use top_paula::PaulaState;
use top_state::file::{
    self, FileMachine, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, pod_struct};
use top_time::{Cd32Timebase, Time};

use crate::bus::{Way, way};
use crate::machine::{Akiko, Board, E_CLOCK, Machine, SaveChip, timebase, write_steps};
use crate::{BEHAVIOUR_EPOCH, MACHINE_TAG, TIE_REVISION};

const BOARD_CHUNK: [u8; 4] = *b"C3BD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Amiga CD32; 68EC020, Alice, Lisa, Paula, two 8520, Akiko, 2 MiB of Chip RAM, save EEPROM, two controller ports; empty drive, no expansion";

/// Path of the board and Chip RAM.
pub(crate) const BOARD: [u8; 4] = [0, 0, 0, 0];
/// Path of the save chip.
pub(crate) const SAVE: [u8; 4] = [6, 2, 0, 0];

/// The kind of a memory in the fill of the kernel.
const VOLATILE: u8 = 1;
const PAGE: usize = 4096;
/// Bytes after which the fill of a page repeats.
const PATTERN: usize = 64;

/// Gives Chip RAM what it holds when the power comes: the fill by page that
/// ADR-0071 §2.2 has for blocks of 1 MiB and more.
pub(crate) fn fill(ram: &mut MemBlock) {
    let power = PowerOn::default();
    let id = ram.id();
    let filled = ram.update(0, ram.len(), |bytes| {
        for (offset, page) in (0..).step_by(PAGE).zip(bytes.chunks_mut(PAGE)) {
            let pattern: [u8; PATTERN] = core::array::from_fn(|at| {
                power.page_byte(id.path, VOLATILE, id.key.into(), offset + at as u64)
            });
            for part in page.chunks_mut(PATTERN) {
                part.copy_from_slice(&pattern[..part.len()]);
            }
        }
    });
    debug_assert!(filled, "the range is the whole block");
}

/// Launch inputs a state must agree with.
pub struct Parameters {
    standard: Standard,
    model: [u8; MODEL_BYTES],
    /// The Kickstart ROM and the extended ROM.
    media: [Medium; 2],
    tables: u64,
    fingerprint: [u8; 16],
}

const MODEL_BYTES: usize = 5;

/// The console as it stands in the saved form. New entries go to the end.
fn model(standard: Standard) -> [u8; MODEL_BYTES] {
    let mut model = [0; MODEL_BYTES];
    model[0] = match standard {
        Standard::Pal => 0,
        Standard::Ntsc => 1,
    };
    model[1..3].copy_from_slice(&Cd32Timebase::REVISION.to_be_bytes());
    model[3..].copy_from_slice(&TIE_REVISION.to_be_bytes());
    model
}

fn medium(bytes: &[u8]) -> Medium {
    Medium {
        hash: Sha256::digest(bytes).into(),
        len: bytes.len() as u64,
    }
}

impl Parameters {
    pub(crate) fn new(standard: Standard, kickstart: &[u8], extended: &[u8]) -> Self {
        let model = model(standard);
        let media = [medium(kickstart), medium(extended)];
        let tables = Machine::resource_table().fingerprint();
        let power = PowerOn::default();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(model);
        hash.update(tables.to_be_bytes());
        hash.update(Cd32Timebase::TICKS_PER_SECOND.to_be_bytes());
        hash.update([power.profile as u8]);
        hash.update(power.seed.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for medium in &media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            standard,
            model,
            media,
            tables,
            fingerprint,
        }
    }

    pub(crate) const fn standard(&self) -> Standard {
        self.standard
    }

    pub(crate) const fn time(&self) -> Cd32Timebase {
        timebase(self.standard)
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) const fn detached(&self) -> Self {
        let [kickstart, extended] = &self.media;
        Self {
            media: [
                Medium {
                    hash: kickstart.hash,
                    len: kickstart.len,
                },
                Medium {
                    hash: extended.hash,
                    len: extended.len,
                },
            ],
            ..*self
        }
    }

    /// Passes the launch identity to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: PowerOn::default(),
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "model",
                    bytes: &self.model,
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

/// A controller port with what the player holds.
#[derive(Clone, Copy)]
struct Controller {
    port: Port,
    directions: u8,
    buttons: u8,
}

pod_struct!(Controller {
    1 => port: Port,
    2 => directions: u8,
    3 => buttons: u8,
});

impl Controller {
    const fn new(port: Port, held: Held) -> Self {
        Self {
            port,
            directions: held.directions,
            buttons: held.buttons.0,
        }
    }

    const fn held(self) -> Held {
        Held {
            directions: self.directions,
            buttons: Buttons(self.buttons),
        }
    }
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy)]
pub struct Scalars {
    board: Board,
    cpu: Cpu,
    alice: Alice,
    lisa: Lisa,
    paula: PaulaState,
    cia_a: CiaState,
    cia_b: CiaState,
    akiko: Akiko,
    save_chip: SaveChip,
    controller_one: Controller,
    controller_two: Controller,
}

pod_struct!(Scalars {
    1 => board: Board,
    2 => cpu: Cpu,
    3 => alice: Alice,
    4 => lisa: Lisa,
    5 => paula: PaulaState,
    6 => cia_a: CiaState,
    7 => cia_b: CiaState,
    8 => akiko: Akiko,
    9 => save_chip: SaveChip,
    10 => controller_one: Controller,
    11 => controller_two: Controller,
});

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, Board, BOARD, BOARD_CHUNK, BOARD_VERSION);
        $visit!(cpu, Cpu, [1, 0, 0, 0], *b"M020", 1_u16);
        $visit!(alice, Alice, [2, 0, 0, 0], *b"ALIC", 2_u16);
        $visit!(lisa, Lisa, [3, 0, 0, 0], *b"LISA", 2_u16);
        $visit!(paula, PaulaState, [4, 0, 0, 0], *b"PAUL", 1_u16);
        $visit!(cia_a, CiaState, [5, 1, 0, 0], *b"C852", 1_u16);
        $visit!(cia_b, CiaState, [5, 2, 0, 0], *b"C852", 1_u16);
        $visit!(akiko, Akiko, [6, 0, 0, 0], *b"C3AK", 1_u16);
        $visit!(save_chip, SaveChip, SAVE, *b"C3EE", 1_u16);
        $visit!(controller_one, Controller, [7, 1, 0, 0], *b"C3CT", 1_u16);
        $visit!(controller_two, Controller, [7, 2, 0, 0], *b"C3CT", 1_u16);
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
            board: self.board,
            cpu: self.cpu,
            alice: self.alice,
            lisa: self.lisa,
            paula: self.paula,
            cia_a: self.cias[0],
            cia_b: self.cias[1],
            akiko: self.akiko,
            save_chip: self.save_chip,
            controller_one: Controller::new(self.ports[0], self.held[0]),
            controller_two: Controller::new(self.ports[1], self.held[1]),
        }
    }
}

/// Whether the open transfer has a legal size, and waits for exactly what it
/// needs.
fn transfer_is_valid(s: &Scalars) -> bool {
    let adapter = s.board.adapter.left;
    let waits = (s.alice.access.open, adapter > 0);
    let Some(transfer) = s.cpu.bus.transfer else {
        return waits == (false, false);
    };
    // The transfer ends in the step with phase 3.
    let on_time = adapter == 0 || (s.board.e_phase + adapter - 1) % E_CLOCK == 3;
    matches!(transfer.size, 1 | 2 | 4)
        && (1..=transfer.size).contains(&transfer.bytes_left)
        && on_time
        && waits
            == match way(transfer, s.board.overlay) {
                Way::Slot => (true, false),
                Way::Adapter => (false, true),
                Way::Direct => (false, false),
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
        self.board = s.board;
        self.cpu = s.cpu;
        self.alice = s.alice;
        self.lisa = s.lisa;
        self.paula = s.paula;
        self.cias = [s.cia_a, s.cia_b];
        self.akiko = s.akiko;
        self.save_chip = s.save_chip;
        self.ports = [s.controller_one.port, s.controller_two.port];
        self.held = [s.controller_one.held(), s.controller_two.held()];
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let clock = params.time().colour_clock();
        let steps = s.board.next / clock;
        if s.board.next % clock == 0
            && steps % u64::from(E_CLOCK) == u64::from(s.board.e_phase)
            && s.board.fire | 0xC0 == 0xC0
            && s.alice.ntsc == (params.standard() == Standard::Ntsc)
            && s.lisa.is_valid()
            && s.save_chip.chip.writing() == (s.save_chip.left > 0)
            && s.save_chip.left <= write_steps(params.time())
            && transfer_is_valid(s)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        // The next step is the first one at or after the cut.
        let ahead = s.board.next.checked_sub(cut.edge);
        if params.time().is_live(cut)
            && ahead.is_some_and(|ticks| ticks < params.time().colour_clock())
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.ram);
        f(&self.save);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.ram);
        f(&mut self.save);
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
