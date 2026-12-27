// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0058 §3, and their validation.

use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_disc::CdMedia;
use top_pippin::{
    bridge::HostBridge, clock::ClockGenerator, dma::Channel, interrupt::InterruptController,
    map::BANKS, model::Model, video::VideoController,
};
use top_ppc::{Cpu, CpuState};
use top_scsi_cdrom::State;
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PippinTimebase, Time};
use top_via6522::Via;

use crate::{
    BEHAVIOUR_EPOCH, MACHINE_TAG, PROCESSOR_REVISION,
    applejack::{Port, Ports},
    beam::Beam,
    board::CHANNELS,
    desktop::CudaScalars,
    disc::{DiscScalars, drive_is_valid},
    flash::MICROSECOND,
    machine::Machine,
    serial::SerialScalars,
    sound::{CodecScalars, PathScalars},
};

const BOARD_CHUNK: [u8; 4] = *b"PNBD";
const BOARD_VERSION: u16 = 2;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Pippin; PowerPC 603, host bridge, I/O controller, video controller, \
    clock generator, VIA, Cuda, 1 MiB frame buffer, 4 MiB ROM, VGA output, two controller ports, \
    MESH, CD-ROM drive 3, AWACS, Am29F010, \
    serial controller with nothing plugged in";
/// What the memories hold at power on.
const POWER: PowerOn = PowerOn {
    seed: file::DEFAULT_SEED,
    profile: FillProfile::Seeded,
};

/// Fills a memory of 1 MiB or more as ADR-0071 §2.2 says: 64 bytes that
/// differ for each page and repeat inside it.
pub(crate) fn power_on(block: &mut MemBlock) {
    let id = block.id();
    for page in (0..block.len()).step_by(PAGE) {
        let line: [u8; 64] = core::array::from_fn(|byte| {
            let offset = (page + byte) as u64;
            POWER.page_byte(id.path, BLOCK, u16::from(id.key), offset)
        });
        let filled = block.update(page, PAGE, |bytes| {
            for part in bytes.chunks_exact_mut(line.len()) {
                part.copy_from_slice(&line);
            }
        });
        debug_assert!(filled, "a memory has whole pages");
    }
}

/// The fill of a memory block, as against a scalar field (ADR-0003 §9).
const BLOCK: u8 = 1;
/// Bytes in a page of the fill.
const PAGE: usize = 4_096;

/// Clocks no part of a step reaches: room for the longest divide with the
/// entry of an exception.
const LONGEST_PART: u64 = 64;
/// Clocks no open instruction reaches: a string of 127 bytes and its fetch
/// are the most.
const LONGEST_OPEN: u32 = 129;

/// The last clock a machine can stand at: the first past the end of
/// emulated time, and room for the part that crosses it.
const LAST_CLOCK: u64 = PippinTimebase::HORIZON.div_ceil(PippinTimebase::CORE_CLOCK) + LONGEST_PART;
const _: () = assert!(LAST_CLOCK < u64::MAX / PippinTimebase::CORE_CLOCK);

/// Bytes of a frame with its subcode.
const FRAME_BYTES: u64 = 2_448;

/// Launch inputs a state must agree with.
pub struct Parameters {
    model: u8,
    banks: [u32; BANKS],
    /// The ROM image, then the discs in order.
    media: Vec<Medium>,
    tables: u64,
    fingerprint: [u8; 16],
}

/// The model as it stands in the saved form.
const fn model_byte(model: Model) -> u8 {
    match model {
        Model::Atmark => 0,
        Model::AtWorld => 1,
        Model::Kmp2000 => 2,
    }
}

impl Parameters {
    pub(crate) fn new(model: Model, banks: [u32; BANKS], rom: &[u8], discs: &[CdMedia]) -> Self {
        let model = model_byte(model);
        let mut media = Vec::with_capacity(1 + discs.len());
        media.push(Medium {
            hash: Sha256::digest(rom).into(),
            len: rom.len() as u64,
        });
        media.extend(discs.iter().map(disc_medium));
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update([model]);
        hash.update(bank_bytes(&banks));
        hash.update(PROCESSOR_REVISION.to_be_bytes());
        hash.update(tables.to_be_bytes());
        hash.update(PippinTimebase::REVISION.to_be_bytes());
        hash.update([POWER.profile as u8]);
        hash.update(POWER.seed.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for medium in &media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            model,
            banks,
            media,
            tables,
            fingerprint,
        }
    }

    /// The console model of this launch.
    #[must_use]
    pub const fn model(&self) -> Model {
        match self.model {
            0 => Model::Atmark,
            1 => Model::AtWorld,
            2 => Model::Kmp2000,
            _ => unreachable!("model_byte only produces 0..=2"),
        }
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) fn detached(&self) -> Self {
        let copy = |medium: &Medium| Medium {
            hash: medium.hash,
            len: medium.len,
        };
        Self {
            media: self.media.iter().map(copy).collect(),
            ..*self
        }
    }

    fn discs(&self) -> usize {
        self.media.len() - 1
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
                    bytes: &[self.model],
                },
                IdentityField {
                    name: "memory banks",
                    bytes: &bank_bytes(&self.banks),
                },
                IdentityField {
                    name: "processor revision",
                    bytes: &PROCESSOR_REVISION.to_be_bytes(),
                },
                IdentityField {
                    name: "timebase revision",
                    bytes: &PippinTimebase::REVISION.to_be_bytes(),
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

/// A disc by what a program can read of it, whatever file it came from.
fn disc_medium(disc: &CdMedia) -> Medium {
    let mut hash = Sha256::new();
    hash.update(b"Pippin disc");
    hash.update(disc.media_digest());
    hash.update(disc.lead_out().to_be_bytes());
    for track in disc.tracks() {
        hash.update(track.start.to_be_bytes());
        hash.update(track.index_one.to_be_bytes());
        hash.update([u8::from(track.data)]);
    }
    Medium {
        hash: hash.finalize().into(),
        len: u64::from(disc.lead_out()) * FRAME_BYTES,
    }
}

fn bank_bytes(banks: &[u32; BANKS]) -> [u8; 4 * BANKS] {
    let mut bytes = [0; 4 * BANKS];
    for (bytes, bank) in bytes.chunks_exact_mut(4).zip(banks) {
        bytes.copy_from_slice(&bank.to_be_bytes());
    }
    bytes
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    model: u8,
    #[id(2)]
    banks: [u32; BANKS],
    /// Core clocks since power on, at the end of a part of a step, at or
    /// after the cut.
    #[id(3)]
    clock: u64,
    /// Clocks already spent on the open instruction.
    #[id(4)]
    spent: u32,
    #[id(5)]
    halted: bool,
    #[id(6)]
    unanswered: u64,
    #[id(7)]
    bridge: HostBridge,
}

#[derive(Clone, Copy, Pod)]
struct VideoScalars {
    #[id(1)]
    controller: VideoController,
    #[id(2)]
    beam: Beam,
}

#[derive(Clone, Copy, Pod)]
struct IoScalars {
    #[id(1)]
    interrupts: InterruptController,
    #[id(2)]
    channels: [Channel; CHANNELS],
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: CpuState,
    #[id(3)]
    video: VideoScalars,
    #[id(4)]
    generator: ClockGenerator,
    #[id(5)]
    io: IoScalars,
    #[id(6)]
    via: Via,
    #[id(7)]
    cuda: CudaScalars,
    #[id(8)]
    port_1: Port,
    #[id(9)]
    port_2: Port,
    #[id(10)]
    scsi: DiscScalars,
    #[id(11)]
    drive: State,
    #[id(12)]
    codec: CodecScalars,
    #[id(13)]
    sound: PathScalars,
    #[id(14)]
    flash: top_am29f010::State,
    #[id(15)]
    serial: SerialScalars,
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
        $visit!(cpu, CpuState, [1, 0, 0, 0], Cpu::CHUNK, Cpu::VERSION);
        $visit!(video, VideoScalars, [2, 0, 0, 0], *b"PNVD", 1_u16);
        $visit!(generator, ClockGenerator, [2, 1, 0, 0], *b"PNCK", 1_u16);
        $visit!(io, IoScalars, [3, 0, 0, 0], *b"PNIO", 1_u16);
        $visit!(scsi, DiscScalars, [4, 2, 0, 0], *b"PNMS", 2_u16);
        $visit!(drive, State, [4, 2, 1, 3], *b"PNCD", 3_u16);
        $visit!(via, Via, [5, 0, 0, 0], *b"PNVI", 1_u16);
        $visit!(cuda, CudaScalars, [5, 1, 0, 0], *b"PNCU", 1_u16);
        $visit!(port_1, Port, [6, 1, 0, 0], *b"PNPT", 2_u16);
        $visit!(port_2, Port, [6, 2, 0, 0], *b"PNPT", 2_u16);
        $visit!(codec, CodecScalars, [7, 0, 0, 0], *b"PNAC", 1_u16);
        $visit!(serial, SerialScalars, [8, 0, 0, 0], *b"PNSC", 1_u16);
        $visit!(flash, top_am29f010::State, [9, 0, 0, 0], *b"PNFL", 1_u16);
        $visit!(sound, PathScalars, [11, 0, 0, 0], *b"PNAP", 1_u16);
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
        let (codec, sound) = self.board.sound.scalars();
        Scalars {
            board: BoardScalars {
                model: self.params.model,
                banks: self.params.banks,
                clock: self.clock,
                spent: self.spent,
                halted: self.halted,
                unanswered: self.board.memory.unanswered,
                bridge: self.board.memory.bridge,
            },
            cpu: self.cpu.state(),
            video: VideoScalars {
                controller: self.board.video,
                beam: self.board.beam,
            },
            generator: self.board.generator,
            io: IoScalars {
                interrupts: self.board.interrupts,
                channels: self.board.channels,
            },
            via: self.board.desktop.via,
            cuda: self.board.desktop.cuda_scalars(),
            port_1: self.board.desktop.ports.0[0],
            port_2: self.board.desktop.ports.0[1],
            scsi: self.board.disc.scalars(),
            drive: self.board.disc.drive.state(),
            codec,
            sound,
            flash: self.board.flash.chip().state(),
            serial: self.board.serial.scalars(),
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
        self.clock = s.board.clock;
        self.spent = s.board.spent;
        self.halted = s.board.halted;
        self.board.memory.unanswered = s.board.unanswered;
        self.board.memory.bridge = s.board.bridge;
        self.board.video = s.video.controller;
        self.board.beam = s.video.beam;
        self.board.generator = s.generator;
        self.board.interrupts = s.io.interrupts;
        // Recovery replays the retained prefix from here.
        self.board.history.clear();
        self.board.channels = s.io.channels;
        let ports = Ports([s.port_1, s.port_2]);
        self.board.desktop.load(&s.via, &s.cuda, &ports);
        self.board.disc.load(&s.scsi, &s.drive);
        self.board.sound.load(&s.codec, &s.sound);
        self.board.flash.load(s.flash);
        self.board.serial.load(&s.serial);
        // The report of the last refusal stays: the kernel loads the state
        // before it to bring the machine back to the cut.
        self.broken = false;
        self.board.fault = None;
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        Cpu::validate(&s.cpu, &PROCESSOR_REVISION)?;
        let open = s.cpu.transfer.active;
        if s.board.model == params.model
            && s.board.banks == params.banks
            && s.board.clock <= LAST_CLOCK
            && s.board.spent < LONGEST_OPEN
            && (s.board.spent != 0) == open
            && !(s.board.halted && open)
            && s.board.bridge.is_valid()
            && s.generator.is_valid()
            && s.video.controller.is_valid()
            && s.video.controller.is_on() == s.video.beam.is_running()
            && s.video.beam.is_valid(
                s.board.clock * PippinTimebase::CORE_CLOCK,
                s.generator.clock(),
            )
            && s.io.channels.iter().all(Channel::is_valid)
            && s.cuda
                .is_valid(s.board.clock * PippinTimebase::CORE_CLOCK, s.board.halted)
            && s.port_1.is_valid(0)
            && s.port_2.is_valid(1)
            && s.scsi.is_valid(s.board.clock * PippinTimebase::CORE_CLOCK)
            && s.scsi.tray.is_valid(params.discs())
            && drive_is_valid(&s.drive)
            && s.codec.is_valid()
            && s.sound.is_valid()
            && s.serial
                .is_valid(s.board.clock * PippinTimebase::CORE_CLOCK)
            && s.flash
                .is_valid(MICROSECOND, s.board.clock * PippinTimebase::CORE_CLOCK)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let now = s.board.clock.checked_mul(PippinTimebase::CORE_CLOCK);
        let ahead = now.and_then(|now| now.checked_sub(cut.edge));
        if PippinTimebase.is_live(cut)
            && cut.edge % PippinTimebase::CORE_CLOCK == 0
            && ahead.is_some_and(|ticks| ticks < LONGEST_PART * PippinTimebase::CORE_CLOCK)
            && !s.video.beam.line_ends_by(cut.edge)
            && s.cuda.has_reached(cut.edge)
            && s.scsi.has_reached(cut.edge)
            && s.codec.has_reached(cut.edge)
            && s.sound.has_reached(cut.edge)
            && s.serial.has_reached(cut.edge)
            && s.flash.next().is_none_or(|next| next > cut.edge)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(self.board.memory.ram());
        f(self.board.memory.frame_buffer());
        f(self.board.disc.drive.buffer());
        f(self.board.flash.chip().array());
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(self.board.memory.ram_mut());
        f(self.board.memory.frame_buffer_mut());
        f(self.board.disc.drive.buffer_mut());
        f(self.board.flash.array_mut());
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
            ($field:ident, Port, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<Port> {
                        tag: $tag,
                        version: $version,
                        previous: Some(Port::migrate),
                    },
                    &mut s.$field,
                )?;
            };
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
