// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths of
//! ADR-0059 §3, and their validation.

use sha2::{Digest, Sha256};
use top_core::gb::cart::{GbCart, GbCartScalars, MapperKind};
use top_joybus::{Clock, Controller, TransferPak};
use top_n64::ai::Ai;
use top_n64::board::{Board, Stop};
use top_n64::cartridge::{Chips, SaveKind};
use top_n64::clock::Standard;
use top_n64::mi::Mi;
use top_n64::pi::Pi;
use top_n64::pif::{Cic, Pif};
use top_n64::rdram::Channel;
use top_n64::scan::Scan;
use top_n64::si::Si;
use top_n64::vi::Vi;
use top_rdp::cost::COST_REVISION;
use top_rdp::dp::CommandBuffer;
use top_rdp::{Dp, PIPELINE_CHUNK, PIPELINE_VERSION, Pipeline};
use top_rsp::{Core, Memory, Sp, Timing};
use top_state::file::{
    self, FileMachine, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful};
use top_time::{N64Timebase, Time};
use top_vr4300::{CPU_CHUNK, CPU_VERSION, Cpu};

use crate::machine::{Machine, timebase};
use crate::output::{Beam, Converter};
use crate::plugs::{PORTS, PakState, TransferSlot};
use crate::schedule::{NEVER, Schedule, Unit};
use crate::{BEHAVIOUR_EPOCH, MACHINE_TAG, TIE_REVISION};

const BOARD_CHUNK: [u8; 4] = *b"N6BD";
const BOARD_VERSION: u16 = 3;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Nintendo 64; VR4300, RCP, RDRAM, PIF, cartridge slot, four controller ports; no expansion port device";

/// The kind of a memory in the fill of the kernel.
const VOLATILE: u8 = 1;
/// Blocks of this size and larger take the fill by page (ADR-0071 §2.2).
const PAGE_FILL: usize = 1 << 20;
const PAGE: usize = 4096;
/// Bytes after which the fill of a page repeats.
const PATTERN: usize = 64;

/// Gives main memory what it holds when the power comes (crate note 11).
pub(crate) fn fill(board: &mut Board) {
    let power = PowerOn::default();
    for block in board.ram.blocks_mut() {
        let id = block.id();
        let large = block.len() >= PAGE_FILL;
        let filled = block.update(0, block.len(), |bytes| {
            if large {
                for (offset, page) in (0..).step_by(PAGE).zip(bytes.chunks_mut(PAGE)) {
                    let pattern: [u8; PATTERN] = core::array::from_fn(|at| {
                        power.page_byte(id.path, VOLATILE, id.key.into(), offset + at as u64)
                    });
                    for part in page.chunks_mut(PATTERN) {
                        part.copy_from_slice(&pattern[..part.len()]);
                    }
                }
            } else {
                for (offset, byte) in (0..).zip(bytes) {
                    *byte = power.byte(id.path, VOLATILE, id.key.into(), offset);
                }
            }
        });
        debug_assert!(filled, "the range is the whole block");
    }
}

/// Launch inputs a state must agree with.
pub struct Parameters {
    standard: Standard,
    pub(crate) lockout: Cic,
    model: [u8; MODEL_BYTES],
    /// The cartridge, and the boot ROM. The length of the second is zero after
    /// a direct boot.
    media: [Medium; 2],
    tables: u64,
    fingerprint: [u8; 16],
}

const MODEL_BYTES: usize = 15;

/// The console as it stands in the saved form. New entries go to the end.
fn model(
    standard: Standard,
    expansion_pak: bool,
    boot_rom: &[u8],
    lockout: Cic,
    save: SaveKind,
    clock: bool,
) -> [u8; MODEL_BYTES] {
    let (kind, chip) = match save {
        SaveKind::None => (0, 0),
        SaveKind::Eeprom4k => (1, 0),
        SaveKind::Eeprom16k => (2, 0),
        SaveKind::Sram => (3, 0),
        SaveKind::SramBanked => (4, 0),
        SaveKind::Flash(chip) => (5, chip as u8),
    };
    let mut model = [0; MODEL_BYTES];
    model[0] = standard as u8;
    model[1] = expansion_pak.into();
    model[2] = u8::from(!boot_rom.is_empty());
    model[3] = kind;
    model[4] = chip;
    model[5..7].copy_from_slice(&N64Timebase::REVISION.to_be_bytes());
    model[7..9].copy_from_slice(&TIE_REVISION.to_be_bytes());
    model[9..13].copy_from_slice(&COST_REVISION.to_be_bytes());
    model[13] = lockout as u8;
    model[14] = u8::from(clock);
    model
}

fn medium(bytes: &[u8]) -> Medium {
    Medium {
        hash: Sha256::digest(bytes).into(),
        len: bytes.len() as u64,
    }
}

impl Parameters {
    pub(crate) fn new(
        standard: Standard,
        expansion_pak: bool,
        boot_rom: &[u8],
        (lockout, cartridge): (Cic, &[u8]),
        save: SaveKind,
        clock: bool,
    ) -> Self {
        let model = model(standard, expansion_pak, boot_rom, lockout, save, clock);
        let media = [medium(cartridge), medium(boot_rom)];
        let tables = Machine::resource_table().fingerprint();
        let fingerprint = Self::fingerprint(standard, model, tables, &media, BEHAVIOUR_EPOCH);
        Self {
            standard,
            lockout,
            model,
            media,
            tables,
            fingerprint,
        }
    }

    fn fingerprint(
        standard: Standard,
        model: [u8; MODEL_BYTES],
        tables: u64,
        media: &[Medium; 2],
        epoch: u16,
    ) -> [u8; 16] {
        let power = PowerOn::default();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(model);
        hash.update(tables.to_be_bytes());
        hash.update(timebase(standard).ticks_per_second().to_be_bytes());
        hash.update([power.profile as u8]);
        hash.update(power.seed.to_be_bytes());
        hash.update(epoch.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for medium in media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        fingerprint
    }

    pub(crate) const fn standard(&self) -> Standard {
        self.standard
    }

    pub(crate) const fn time(&self) -> N64Timebase {
        timebase(self.standard)
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) const fn detached(&self) -> Self {
        let [cartridge, boot_rom] = &self.media;
        Self {
            media: [
                Medium {
                    hash: cartridge.hash,
                    len: cartridge.len,
                },
                Medium {
                    hash: boot_rom.hash,
                    len: boot_rom.len,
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

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    schedule: Schedule,
    #[id(2)]
    interrupts: Mi,
    #[id(3)]
    memory: Channel,
    #[id(4)]
    peripheral: Pi,
    #[id(5)]
    serial: Si,
    #[id(6)]
    stop: Stop,
    #[id(7)]
    unsupported: Option<u32>,
    #[id(8)]
    restart: bool,
}

#[derive(Clone, Copy, Pod)]
struct SignalScalars {
    #[id(1)]
    core: Core,
    #[id(2)]
    timing: Timing,
    #[id(3)]
    interface: Sp,
    #[id(4)]
    data: Memory,
    #[id(5)]
    instructions: Memory,
}

#[derive(Clone, Copy, Pod)]
struct DisplayScalars {
    #[id(1)]
    interface: Dp,
    #[id(2)]
    commands: CommandBuffer,
    #[id(3)]
    sync_full: bool,
    #[id(4)]
    time: u64,
}

#[derive(Clone, Copy, Pod)]
struct VideoScalars {
    #[id(1)]
    interface: Vi,
    #[id(2)]
    scan: Scan,
    #[id(3)]
    beam: Beam,
}

#[derive(Clone, Copy, Pod)]
struct AudioScalars {
    #[id(1)]
    interface: Ai,
    #[id(2)]
    converter: Converter,
}

#[derive(Clone, Copy, Pod)]
struct ClockScalars {
    #[id(1)]
    chip: Clock,
    #[id(2)]
    cycles: u32,
    #[id(3)]
    time: u64,
}

/// A state that needs another Game Boy cartridge in a controller.
pub const OTHER_TRANSFER: &str = "Transfer Pak cartridge";

/// The immutable cartridge stays with the host. A state names it separately
/// from its save unit, since two units can hold saves of the same game.
#[derive(Clone, Copy, Default, Pod)]
struct TransferState {
    #[id(1)]
    powered: bool,
    #[id(2)]
    bank: u8,
    #[id(3)]
    access_mode: bool,
    #[id(4)]
    resetting: bool,
    #[id(5)]
    identity: Option<[u8; 32]>,
    #[id(6)]
    unit: Option<[u8; 32]>,
}

impl TransferState {
    fn capture(slot: &TransferSlot) -> Option<Self> {
        let pak = slot.pak?;
        Some(Self {
            powered: pak.powered,
            bank: pak.bank,
            access_mode: pak.access_mode,
            resetting: pak.resetting,
            identity: slot.identity,
            unit: slot.unit,
        })
    }

    fn registers(self) -> TransferPak {
        TransferPak {
            powered: self.powered,
            bank: self.bank,
            access_mode: self.access_mode,
            resetting: self.resetting,
        }
    }

    fn valid(self) -> bool {
        self.bank < 4
            && (self.powered || self.registers() == TransferPak::new())
            && (self.unit.is_none() || self.identity.is_some())
    }
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Cpu,
    #[id(3)]
    signal: SignalScalars,
    #[id(4)]
    pipeline: Pipeline,
    #[id(5)]
    display: DisplayScalars,
    #[id(6)]
    video: VideoScalars,
    #[id(7)]
    audio: AudioScalars,
    #[id(8)]
    pif: Pif,
    #[id(9)]
    save: Chips,
    #[id(10)]
    controller_one: Option<Controller>,
    #[id(11)]
    pak_one: PakState,
    #[id(12)]
    controller_two: Option<Controller>,
    #[id(13)]
    pak_two: PakState,
    #[id(14)]
    controller_three: Option<Controller>,
    #[id(15)]
    pak_three: PakState,
    #[id(16)]
    controller_four: Option<Controller>,
    #[id(17)]
    pak_four: PakState,
    #[id(18)]
    clock: ClockScalars,
    #[id(19)]
    transfers: [Option<TransferState>; PORTS],
    #[id(20)]
    carts: [GbCartScalars; PORTS],
}

impl Scalars {
    /// Unit tags for an explanation of a refused file (ADR-0070 T3).
    #[must_use]
    pub fn transfer_units(&self) -> [Option<[u8; 32]>; PORTS] {
        self.transfers.map(|state| state.and_then(|pak| pak.unit))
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
        $visit!(cpu, Cpu, [1, 0, 0, 0], CPU_CHUNK, CPU_VERSION);
        $visit!(signal, SignalScalars, [2, 0, 0, 0], *b"N6SP", 1_u16);
        $visit!(
            pipeline,
            Pipeline,
            [3, 0, 0, 0],
            PIPELINE_CHUNK,
            PIPELINE_VERSION
        );
        $visit!(display, DisplayScalars, [3, 1, 0, 0], *b"N6DI", 1_u16);
        $visit!(video, VideoScalars, [4, 0, 0, 0], *b"N6VI", 1_u16);
        $visit!(audio, AudioScalars, [5, 0, 0, 0], *b"N6AI", 1_u16);
        $visit!(pif, Pif, [6, 0, 0, 0], *b"N6PI", 1_u16);
        $visit!(save, Chips, [7, 1, 0, 0], *b"N6SV", 1_u16);
        $visit!(clock, ClockScalars, [7, 2, 0, 0], *b"N6CK", 1_u16);
        $visit!(
            controller_one,
            Option<Controller>,
            [8, 1, 0, 0],
            *b"N6CT",
            1_u16
        );
        $visit!(pak_one, PakState, [8, 1, 1, 0], *b"N6PK", 2_u16);
        $visit!(
            transfers[0],
            Option<TransferState>,
            [8, 1, 2, 0],
            *b"N6TP",
            1_u16
        );
        $visit!(carts[0], GbCartScalars, [8, 1, 2, 1], *b"N6GB", 1_u16);
        $visit!(
            controller_two,
            Option<Controller>,
            [8, 2, 0, 0],
            *b"N6CT",
            1_u16
        );
        $visit!(pak_two, PakState, [8, 2, 1, 0], *b"N6PK", 2_u16);
        $visit!(
            transfers[1],
            Option<TransferState>,
            [8, 2, 2, 0],
            *b"N6TP",
            1_u16
        );
        $visit!(carts[1], GbCartScalars, [8, 2, 2, 1], *b"N6GB", 1_u16);
        $visit!(
            controller_three,
            Option<Controller>,
            [8, 3, 0, 0],
            *b"N6CT",
            1_u16
        );
        $visit!(pak_three, PakState, [8, 3, 1, 0], *b"N6PK", 2_u16);
        $visit!(
            transfers[2],
            Option<TransferState>,
            [8, 3, 2, 0],
            *b"N6TP",
            1_u16
        );
        $visit!(carts[2], GbCartScalars, [8, 3, 2, 1], *b"N6GB", 1_u16);
        $visit!(
            controller_four,
            Option<Controller>,
            [8, 4, 0, 0],
            *b"N6CT",
            1_u16
        );
        $visit!(pak_four, PakState, [8, 4, 1, 0], *b"N6PK", 2_u16);
        $visit!(
            transfers[3],
            Option<TransferState>,
            [8, 4, 2, 0],
            *b"N6TP",
            1_u16
        );
        $visit!(carts[3], GbCartScalars, [8, 4, 2, 1], *b"N6GB", 1_u16);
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
    pub fn scalars(&self) -> Scalars {
        let board = &self.board;
        let [
            controller_one,
            controller_two,
            controller_three,
            controller_four,
        ] = self.plugs.controllers;
        let [pak_one, pak_two, pak_three, pak_four] = self.plugs.paks;
        Scalars {
            board: BoardScalars {
                schedule: self.schedule,
                interrupts: board.mi,
                memory: *board.ram.channel(),
                peripheral: board.pi,
                serial: board.si,
                stop: board.stop,
                unsupported: self.unsupported,
                restart: self.restart,
            },
            cpu: self.cpu,
            signal: SignalScalars {
                core: board.signal.core,
                timing: board.signal.timing,
                interface: board.signal.interface,
                data: board.signal.data,
                instructions: board.signal.instructions,
            },
            pipeline: board.display.pipeline,
            display: DisplayScalars {
                interface: board.display.interface,
                commands: board.display.commands,
                sync_full: self.sync_full,
                time: self.display_time,
            },
            video: VideoScalars {
                interface: board.vi,
                scan: self.scan,
                beam: self.beam,
            },
            audio: AudioScalars {
                interface: board.ai,
                converter: self.converter,
            },
            pif: board.pif,
            save: self.plugs.chips,
            controller_one,
            pak_one,
            controller_two,
            pak_two,
            controller_three,
            pak_three,
            controller_four,
            pak_four,
            transfers: self.plugs.transfers.each_ref().map(TransferState::capture),
            carts: core::array::from_fn(|port| {
                self.plugs.transfers[port]
                    .cart
                    .as_deref()
                    .map_or_else(|| GbCartScalars::cold(MapperKind::RomOnly), GbCart::scalars)
            }),
            clock: ClockScalars {
                chip: self.plugs.clock,
                cycles: self.plugs.clock_cycles,
                time: self.plugs.clock_time,
            },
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
        self.schedule = s.board.schedule;
        self.unsupported = s.board.unsupported;
        self.restart = s.board.restart;
        self.cpu = s.cpu;
        self.sync_full = s.display.sync_full;
        self.display_time = s.display.time;
        self.scan = s.video.scan;
        self.beam = s.video.beam;
        self.converter = s.audio.converter;
        let board = &mut self.board;
        board.mi = s.board.interrupts;
        board.ram.set_channel(s.board.memory);
        board.pi = s.board.peripheral;
        board.si = s.board.serial;
        board.stop = s.board.stop;
        board.signal.core = s.signal.core;
        board.signal.timing = s.signal.timing;
        board.signal.interface = s.signal.interface;
        board.signal.data = s.signal.data;
        board.signal.instructions = s.signal.instructions;
        board.display.pipeline = s.pipeline;
        board.display.interface = s.display.interface;
        board.display.commands = s.display.commands;
        board.vi = s.video.interface;
        board.ai = s.audio.interface;
        board.pif = s.pif;
        self.plugs.chips = s.save;
        self.plugs.clock = s.clock.chip;
        self.plugs.clock_cycles = s.clock.cycles;
        self.plugs.clock_time = s.clock.time;
        self.plugs.controllers = [
            s.controller_one,
            s.controller_two,
            s.controller_three,
            s.controller_four,
        ];
        self.plugs.paks = [s.pak_one, s.pak_two, s.pak_three, s.pak_four];
        for (port, slot) in self.plugs.transfers.iter_mut().enumerate() {
            slot.pak = s.transfers[port].map(TransferState::registers);
            if let Some(cart) = &mut slot.cart {
                if let Some(block) = cart.ram_block_mut() {
                    let _ = block.write(0, &slot.memory.bytes()[..block.len()]);
                }
                cart.load_scalars(&s.carts[port]);
            }
        }
    }

    fn validate_attachments(&self, s: &Scalars) -> Result<(), StateError> {
        for (port, slot) in self.plugs.transfers.iter().enumerate() {
            if slot.identity != s.transfers[port].and_then(|pak| pak.identity) {
                return Err(StateError::IncompatibleOption(OTHER_TRANSFER));
            }
            if let Some(cart) = &slot.cart {
                GbCart::validate(&s.carts[port], &cart.config())?;
            } else if s.carts[port] != GbCartScalars::cold(MapperKind::RomOnly) {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let controllers = [
            s.controller_one,
            s.controller_two,
            s.controller_three,
            s.controller_four,
        ];
        let paks = [s.pak_one, s.pak_two, s.pak_three, s.pak_four];
        for ((controller, pak), transfer) in controllers.into_iter().zip(paks).zip(s.transfers) {
            if !pak.is_valid()
                || transfer.is_some_and(|state| !state.valid() || pak.has_pak())
                || controller.is_some_and(|pad| pad.pak_present)
                    != (pak.has_pak() || transfer.is_some())
            {
                return Err(StateError::InvalidScalar);
            }
        }
        let cut = s.audio.converter.time();
        let schedule = &s.board.schedule;
        let drawn = match schedule.get(Unit::Display) {
            NEVER => cut,
            next => next,
        };
        if schedule.is_valid(cut)
            && s.board.peripheral.is_valid()
            && s.pipeline.rasterizer.is_valid()
            && s.display.commands.is_valid()
            && s.display.time <= drawn
            && s.clock.time <= cut
            && u64::from(s.clock.cycles) < top_n64::clock::RCP_HZ
            && s.video.beam.is_valid(cut)
            && s.audio.converter.is_valid(params.time())
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        if params.time().is_live(cut) && s.audio.converter.time() == cut.edge {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        for block in self.board.ram.blocks() {
            f(block);
        }
        f(&self.plugs.save);
        for (block, transfer) in self.plugs.pak_memory.iter().zip(&self.plugs.transfers) {
            f(block);
            f(&transfer.memory);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        for block in self.board.ram.blocks_mut() {
            f(block);
        }
        f(&mut self.plugs.save);
        for (block, transfer) in self
            .plugs
            .pak_memory
            .iter_mut()
            .zip(&mut self.plugs.transfers)
        {
            f(block);
            f(&mut transfer.memory);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident $([$port:literal])?, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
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
            ($field:ident $([$port:literal])?, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field $([$port])?));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Machine {
    fn prior_file_fingerprint(&self, epoch: u32) -> Option<[u8; 16]> {
        // Epoch 1 has the same layout. Keep the saved deadline and any
        // uncounted wait. Only new requests use the new line costs.
        let p = &self.params;
        (epoch == 1).then(|| Parameters::fingerprint(p.standard, p.model, p.tables, &p.media, 1))
    }

    fn admits_file(&self, s: &Scalars) -> Result<(), StateError> {
        if self.plugs.transfers.each_ref().map(|slot| slot.unit) != s.transfer_units() {
            return Err(StateError::IncompatibleOption(OTHER_TRANSFER));
        }
        Ok(())
    }

    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident $([$port:literal])?, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field $([$port])?,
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
