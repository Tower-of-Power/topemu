// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0053 §3, and their validation (crate note 12).

use alloc::{sync::Arc, vec::Vec};

use sha2::{Digest, Sha256};
use top_disc::{CdMedia, DiscSet, DiscType, Lid};
use top_gte::Gte;
use top_mdec::Mdec;
use top_psx::{
    ConsoleProfile, ControllerPort, DigitalPad, Dma, Expansion2, FrontLines, InterruptController,
    MemoryCard, MemoryControl, SerialPort, Timers, dma,
};
use top_psx_cdc::{Cdc, Controller, ControllerState, DriveState};
use top_psx_gpu::Gpu;
use top_psx_spu::Spu;
use top_r3000::Cpu;
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PsxTimebase, Time};

use crate::{
    BEHAVIOUR_EPOCH, MACHINE_TAG,
    beam::Beam,
    board::PART,
    console::{generation, identity, timebase},
    machine::Machine,
    output::Sound,
    transfer::GpuTransfer,
};

const BOARD_CHUNK: [u8; 4] = *b"PXBD";
const BOARD_VERSION: u16 = 3;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"PlayStation; 2 MiB RAM, 1 KiB scratchpad, 1 MiB video RAM, 512 KiB sound RAM, 512 KiB firmware, CD drive, two memory card slots";
/// Memory starts at zero.
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// Words of the longest uninterrupted part of a transfer.
const LONGEST_TRANSFER: u32 = 0x1_0000;
/// Clocks no stop reaches: the longest transfer on the slowest channel, and
/// room for a list header.
const LONGEST_STOP: u32 = dma::transfer_clocks(
    top_psx::Device::Cdrom,
    LONGEST_TRANSFER,
    dma::CD_WORD_CLOCKS_USUAL,
) + 0x100;
/// Clocks no part of a step reaches: room for the slowest instruction.
const LONGEST_PART: u64 = 0x1_0000;
const _: () = assert!((PART as u64) < LONGEST_PART);
/// The longest processor window of a chopped burst.
const LONGEST_WINDOW: u32 = 128;

/// Launch inputs a state must agree with.
pub struct Parameters {
    profile: ConsoleProfile,
    /// The firmware, then the discs in the order of the set.
    media: Arc<[Medium]>,
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(profile: ConsoleProfile, firmware: &[u8], discs: &DiscSet) -> Self {
        let mut media = Vec::from([Medium {
            hash: Sha256::digest(firmware).into(),
            len: firmware.len() as u64,
        }]);
        media.extend(discs.discs().iter().map(disc_medium));
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(model(&profile));
        hash.update([generation(&profile) as u8]);
        hash.update(tables.to_be_bytes());
        hash.update(timebase(&profile).ticks_per_second().to_be_bytes());
        hash.update([POWER.profile as u8]);
        hash.update(POWER.seed.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update((media.len() as u64).to_be_bytes());
        for medium in &media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            profile,
            media: media.into(),
            tables,
            fingerprint,
        }
    }

    pub(crate) const fn profile(&self) -> &ConsoleProfile {
        &self.profile
    }

    pub(crate) const fn time(&self) -> PsxTimebase {
        timebase(&self.profile)
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) fn detached(&self) -> Self {
        Self {
            media: Arc::clone(&self.media),
            ..*self
        }
    }

    /// Discs in the set of this launch.
    fn discs(&self) -> usize {
        self.media.len() - 1
    }

    /// SHA-256 digest of the firmware and disc manifest for bench identity.
    #[must_use]
    pub(crate) fn media_digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update((self.media.len() as u64).to_be_bytes());
        for medium in &*self.media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        hash.finalize().into()
    }

    /// SHA-256 digest of model, region and GPU revision for bench identity.
    #[must_use]
    pub(crate) fn options_digest(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(model(&self.profile));
        hash.update([generation(&self.profile) as u8]);
        hash.finalize().into()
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
                    bytes: &model(&self.profile),
                },
                IdentityField {
                    name: "GPU revision",
                    bytes: &[generation(&self.profile) as u8],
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

/// What the machine sees of a disc: its contents, its table of contents and
/// what is known of the lead-in.
fn disc_medium(disc: &CdMedia) -> Medium {
    let mut hash = Sha256::new();
    hash.update(b"PlayStation disc");
    hash.update(disc.media_digest());
    let lead_in = disc.lead_in();
    let kind = lead_in.disc_type.map(DiscType::to_byte);
    hash.update([u8::from(kind.is_some()), kind.unwrap_or(0)]);
    hash.update([u8::from(lead_in.wobble.is_some())]);
    hash.update(lead_in.wobble.unwrap_or_default());
    hash.update([disc.tracks().len() as u8]);
    for (index, track) in disc.tracks().iter().enumerate() {
        hash.update(track.start.to_be_bytes());
        hash.update(track.index_one.to_be_bytes());
        hash.update([u8::from(track.data), disc.control(index).unwrap_or(0)]);
    }
    let sessions = disc.layout().map_or(&[][..], |layout| layout.sessions());
    hash.update([sessions.len() as u8]);
    for session in sessions {
        hash.update([session.first_track, session.last_track]);
        hash.update(session.start.to_be_bytes());
        hash.update(session.lead_out.to_be_bytes());
    }
    Medium {
        hash: hash.finalize().into(),
        len: u64::from(disc.lead_out()),
    }
}

/// The board and the sales region as they stand in the saved form. New names
/// go to the end of both lists in `top_psx::clock`.
const fn model(profile: &ConsoleProfile) -> [u8; 2] {
    [profile.board as u8, profile.region as u8]
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    model: [u8; 2],
    /// System clocks since power on, at the end of a part of a step, at or
    /// after the cut.
    #[id(2)]
    clock: u64,
    /// DMA channels inside a chopped burst, and the clocks left of its
    /// processor window.
    #[id(3)]
    open: u8,
    #[id(4)]
    window: u32,
    #[id(5)]
    memory: MemoryControl,
    #[id(6)]
    interrupts: InterruptController,
    #[id(7)]
    timers: Timers,
    #[id(8)]
    dma: Dma,
    #[id(9)]
    expansion2: Expansion2,
    #[id(10)]
    beam: Beam,
    /// Clocks left of a transfer that stops the processor, and the window
    /// that opens after it.
    #[id(11)]
    stopped: u32,
    #[id(12)]
    next_window: u32,
    #[id(13)]
    gpu_transfer: Option<GpuTransfer>,
    #[id(14)]
    gpu_store: Option<u32>,
}

#[derive(Clone, Copy, Pod)]
struct DiscScalars {
    #[id(1)]
    host: top_psx_cdc::Snapshot,
    #[id(2)]
    controller: ControllerState,
}

#[derive(Clone, Copy, Pod)]
struct DriveScalars {
    #[id(1)]
    drive: DriveState,
    /// The position in the set of the disc under the lid.
    #[id(2)]
    disc: Option<u8>,
}

#[derive(Clone, Copy, Pod)]
struct FrontScalars {
    #[id(1)]
    port: ControllerPort,
    #[id(2)]
    lines: FrontLines,
    /// The reset button is down.
    #[id(3)]
    reset_held: bool,
}

/// A card in a slot. An empty slot has none.
#[derive(Clone, Copy, Default, Pod)]
struct CardScalars {
    #[id(1)]
    card: MemoryCard,
    /// Its tag, zeros for a card that the host did not name (ADR-0070 T2).
    #[id(2)]
    unit: [u8; 32],
}

/// Why a state is refused that was saved with other cards in the slots.
pub const OTHER_CARD: &str = "Memory card";

impl Scalars {
    /// The tag of the card in each slot.
    #[must_use]
    pub fn cards(&self) -> [Option<[u8; 32]>; 2] {
        [self.card_one, self.card_two].map(|card| card.map(|card| card.unit))
    }
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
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
    disc: DiscScalars,
    #[id(8)]
    front: FrontScalars,
    #[id(9)]
    pad_one: Option<DigitalPad>,
    #[id(10)]
    card_one: Option<CardScalars>,
    #[id(11)]
    pad_two: Option<DigitalPad>,
    #[id(12)]
    card_two: Option<CardScalars>,
    #[id(13)]
    serial: SerialPort,
    #[id(14)]
    sound: Sound,
    #[id(15)]
    drive: DriveScalars,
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
        $visit!(cpu, top_r3000::Snapshot, [1, 0, 0, 0], *b"PXCP", 1_u16);
        $visit!(geometry, top_gte::Snapshot, [1, 1, 0, 0], *b"PXGT", 1_u16);
        $visit!(mdec, top_mdec::Snapshot, [1, 2, 0, 0], *b"PXMD", 1_u16);
        $visit!(gpu, top_psx_gpu::State, [2, 0, 0, 0], *b"PXGP", 3_u16);
        $visit!(spu, top_psx_spu::State, [3, 0, 0, 0], *b"PXSP", 1_u16);
        $visit!(disc, DiscScalars, [4, 0, 0, 0], *b"PXCD", 3_u16);
        $visit!(drive, DriveScalars, [4, 1, 0, 0], *b"PXDR", 2_u16);
        $visit!(front, FrontScalars, [5, 0, 0, 0], *b"PXFP", 2_u16);
        $visit!(pad_one, Option<DigitalPad>, [5, 1, 1, 0], *b"PXPD", 1_u16);
        $visit!(card_one, Option<CardScalars>, [5, 1, 2, 0], *b"PXMC", 2_u16);
        $visit!(pad_two, Option<DigitalPad>, [5, 2, 1, 0], *b"PXPD", 1_u16);
        $visit!(card_two, Option<CardScalars>, [5, 2, 2, 0], *b"PXMC", 2_u16);
        $visit!(serial, SerialPort, [6, 0, 0, 0], *b"PXSR", 1_u16);
        $visit!(sound, Sound, [8, 0, 0, 0], *b"PXAU", 1_u16);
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
        let console = &board.endpoint;
        let [pad_one, pad_two] = console.front.pads();
        let cards = console.front.cards();
        let [card_one, card_two] = [0, 1].map(|slot| {
            cards[slot].map(|card| CardScalars {
                card,
                unit: console.card_units[slot],
            })
        });
        let (controller, drive) = console.drive.state();
        Scalars {
            board: BoardScalars {
                model: model(&self.params.profile),
                clock: board.clock,
                open: board.open,
                window: board.window,
                memory: board.memory,
                interrupts: board.interrupts,
                timers: board.timers,
                dma: board.dma,
                expansion2: console.expansion2,
                beam: board.beam,
                stopped: board.stopped,
                next_window: board.next_window,
                gpu_transfer: board.gpu_transfer,
                gpu_store: board.gpu_store,
            },
            cpu: *self.cpu.snapshot(),
            geometry: self.geometry.0.snapshot(),
            mdec: board.mdec.snapshot(),
            gpu: *board.gpu.state(),
            spu: *board.spu.state(),
            disc: DiscScalars {
                host: console.cdc.snapshot(),
                controller: *controller,
            },
            front: FrontScalars {
                port: board.controller,
                lines: console.front.lines(),
                reset_held: console.reset_held,
            },
            pad_one,
            card_one,
            pad_two,
            card_two,
            serial: console.serial,
            sound: board.sound,
            drive: DriveScalars {
                drive: *drive,
                disc: console.lid.disc(),
            },
        }
    }
}

/// The chips that check their own state, filled from it.
struct Chips {
    cpu: Cpu,
    geometry: Gte,
    mdec: Mdec,
    gpu: Gpu,
    spu: Spu,
    cdc: Cdc,
    drive: Controller,
}

impl Chips {
    fn restore(s: &Scalars, profile: &ConsoleProfile) -> Result<Self, StateError> {
        let mut chips = Self {
            cpu: Cpu::new(),
            geometry: Gte::new(),
            mdec: Mdec::new(),
            gpu: Gpu::new(generation(profile)),
            spu: Spu::new(),
            cdc: Cdc::new(),
            drive: Controller::new(identity(profile), false),
        };
        chips.cpu.restore(&s.cpu)?;
        chips.geometry.restore(s.geometry)?;
        chips.mdec.restore(s.mdec)?;
        chips.gpu.restore(&s.gpu)?;
        chips.spu.restore(&s.spu)?;
        chips.cdc.restore(s.disc.host)?;
        chips.drive.restore(&s.disc.controller, &s.drive.drive)?;
        Ok(chips)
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
        let Ok(chips) = Chips::restore(s, &self.params.profile) else {
            unreachable!("the kernel validates a state before it loads it");
        };
        self.cpu = chips.cpu;
        self.geometry.0 = chips.geometry;
        let board = &mut self.board;
        let console = &mut board.endpoint;
        board.mdec = chips.mdec;
        board.gpu = chips.gpu;
        board.spu = chips.spu;
        console.cdc = chips.cdc;
        console.drive = chips.drive;
        let open = console.drive.is_open();
        let Some(lid) = Lid::from_parts(&console.discs, open, s.drive.disc) else {
            unreachable!("the kernel validates a state before it loads it");
        };
        console.lid = lid;
        board.clock = s.board.clock;
        board.open = s.board.open;
        board.window = s.board.window;
        board.set_memory(s.board.memory);
        board.interrupts = s.board.interrupts;
        board.timers = s.board.timers;
        board.dma = s.board.dma;
        console.expansion2 = s.board.expansion2;
        board.beam = s.board.beam;
        board.stopped = s.board.stopped;
        board.next_window = s.board.next_window;
        board.gpu_transfer = s.board.gpu_transfer;
        board.gpu_store = s.board.gpu_store;
        board.controller = s.front.port;
        console.front.set_lines(s.front.lines);
        console.reset_held = s.front.reset_held;
        console.front.set_pad(0, s.pad_one);
        console.front.set_pad(1, s.pad_two);
        for (slot, card) in [s.card_one, s.card_two].into_iter().enumerate() {
            console.front.set_card(slot, card.map(|card| card.card));
            console.card_units[slot] = card.map_or([0; 32], |card| card.unit);
        }
        console.serial = s.serial;
        board.sound = s.sound;
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let chips = Chips::restore(s, &params.profile)?;
        let pending = (1..=PART).contains(&s.board.stopped);
        let gpu_valid = match (s.board.gpu_transfer, s.board.gpu_store) {
            (None, None) => true,
            (Some(transfer), None) => {
                pending
                    && s.board.next_window == 0
                    && transfer.valid(s.board.dma.channel(top_psx::Device::Gpu))
            }
            (None, Some(_)) => {
                pending
                    && chips.gpu.wait().is_some_and(|wait| wait >= s.board.stopped)
                    && usize::from(chips.gpu.queued()) == top_psx_gpu::QUEUE_WORDS
                    && chips.gpu.generation() == top_psx_gpu::Generation::Later
            }
            (Some(_), Some(_)) => false,
        };
        let time = params.time();
        let Some(now) = s.board.clock.checked_mul(time.system_clock()) else {
            return Err(StateError::InvalidScalar);
        };
        if gpu_valid && s.board.model == model(&params.profile)
            && s.board.open >> dma::CHANNELS == 0
            && s.drive.disc.is_none_or(|disc| usize::from(disc) < params.discs())
            && s.board.window <= LONGEST_WINDOW
            && s.board.stopped < LONGEST_STOP
            && s.board.next_window <= LONGEST_WINDOW
            // The window opens when the stop ends.
            && (s.board.stopped == 0 || s.board.window == 0)
            && s.board.beam.is_valid(now, time)
            && s.sound.is_valid(now, time)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let time = params.time();
        let now = s.board.clock.checked_mul(time.system_clock());
        let ahead = now.and_then(|now| now.checked_sub(cut.edge));
        if time.is_live(cut)
            && ahead.is_some_and(|ticks| ticks < LONGEST_PART * time.system_clock())
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.board.ram);
        f(&self.board.scratchpad);
        f(self.board.video_memory.block());
        f(self.board.sound_memory.block());
        f(self.board.endpoint.sectors.block());
        for card in &self.board.endpoint.card_memory {
            f(card.block());
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.board.ram);
        f(&mut self.board.scratchpad);
        f(self.board.video_memory.block_mut());
        f(self.board.sound_memory.block_mut());
        f(self.board.endpoint.sectors.block_mut());
        for card in &mut self.board.endpoint.card_memory {
            f(card.block_mut());
        }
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

    fn admits_file(&self, s: &Scalars) -> Result<(), StateError> {
        if s.cards() == self.scalars().cards() {
            Ok(())
        } else {
            Err(StateError::IncompatibleOption(OTHER_CARD))
        }
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
