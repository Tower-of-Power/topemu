// SPDX-License-Identifier: MPL-2.0
//! Canonical traversal in instance-path order (ADR-0033 §6).

use sha2::{Digest, Sha256};
use top_huc6270::{Vdc, vce::Vce};
use top_huc6280::{Cpu, Phase, Snapshot};
use top_state::{
    Form, Get, MachineIdentity, MemBlock, MemId, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PceTimebase as Grid, Time};

use super::{
    board::{self, MASTER, Machine, Pce, PceHostInput, QUEUE, WRAM},
    debug::cpu_timing,
    input::{self, Input, PadState, PceButtons},
    mapper::{self, CardState},
    profile::PceProfile,
    sound::{self, MixState, Sound},
    video::{self, Clock, Raster, Saved, VceImage, VdcImage, Video},
};
use crate::System;

const ROOT: [u8; 4] = *b"PCEB";
const CPU_PATH: [u8; 4] = *b"CPU0";
const VERSION: u16 = 1;
const SINGLE_POLICY: &[u8] =
    b"PCE single VDC/VCE v1; master lattice; tie order 1; VCE tap 1; silent mixer 1";
const LIVE_VIDEO_VERSION: u16 = 2;
// HuC6280 action lock and XXH64 of current continuation digests in form order.
const CPU_BEHAVIOUR: u64 = 0x426c_f053_f184_8316;
const CPU_CONTRACT: u64 = 0xf7d3_bc49_7674_f6e7;

pub struct Parameters {
    pub(super) profile: PceProfile,
    single_video: bool,
    media: [Medium; 1],
    table: [u8; 8],
}

impl Parameters {
    pub(super) fn new(profile: PceProfile, bytes: &[u8], single_video: bool) -> Self {
        Self {
            profile,
            single_video,
            media: [Medium {
                hash: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            }],
            table: board::TABLE.fingerprint().to_be_bytes(),
        }
    }

    const fn policy(&self) -> &'static [u8] {
        if self.single_video {
            SINGLE_POLICY
        } else {
            board::POLICY
        }
    }

    fn fingerprint(&self) -> [u8; 16] {
        let medium = &self.media[0];
        let mut digest = Sha256::new();
        digest.update(self.policy());
        digest.update(self.table);
        digest.update(CPU_BEHAVIOUR.to_be_bytes());
        digest.update(CPU_CONTRACT.to_be_bytes());
        digest.update(self.profile.identity());
        digest.update(self.profile.boot_seed.to_be_bytes());
        digest.update(medium.hash);
        digest.update(medium.len.to_be_bytes());
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    pub(super) fn machine_identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.fingerprint(),
            behaviour_epoch: if self.single_video { 2 } else { 1 },
            tables: u64::from_be_bytes(self.table),
            continuations: &[CPU_CONTRACT],
            host_event_capacity: QUEUE,
        }
    }

    fn with_file<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn {
                seed: self.profile.boot_seed,
                ..PowerOn::default()
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: self.policy(),
                },
                IdentityField {
                    name: "parts and decode",
                    bytes: &self.profile.identity(),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.table,
                },
                IdentityField {
                    name: "HuC6280 behaviour",
                    bytes: &CPU_BEHAVIOUR.to_be_bytes(),
                },
                IdentityField {
                    name: "HuC6280 continuation policy",
                    bytes: &CPU_CONTRACT.to_be_bytes(),
                },
            ],
            manifest: &self.media,
        })
    }

    fn duplicate(&self) -> Self {
        Self {
            profile: self.profile,
            single_video: self.single_video,
            media: self.media.each_ref().map(|m| Medium {
                hash: m.hash,
                len: m.len,
            }),
            table: self.table,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct StampedInput {
    #[id(1)]
    pub tick: u64,
    #[id(2)]
    pub ordinal: u64,
    #[id(3)]
    reset: bool,
    #[id(4)]
    buttons: u8,
}

impl StampedInput {
    pub fn new(tick: u64, ordinal: u64, input: PceHostInput) -> Self {
        let (reset, buttons) = match input {
            PceHostInput::Pad(pressed) => (false, pressed.0),
            PceHostInput::Reset => (true, 0),
        };
        Self {
            tick,
            ordinal,
            reset,
            buttons,
        }
    }

    pub const fn input(self) -> PceHostInput {
        if self.reset {
            PceHostInput::Reset
        } else {
            PceHostInput::Pad(PceButtons(self.buttons))
        }
    }
}

#[derive(Clone, Copy, Debug, Pod)]
pub(super) struct BoardState {
    #[id(1)]
    pub next_master: u64,
    #[id(2)]
    pub cpu_edge: Option<u64>,
    #[id(3)]
    pub request: Option<u64>,
    #[id(4)]
    pub seq: u32,
    #[id(5)]
    pub irq: u8,
    #[id(6)]
    pub irq_since: u64,
    #[id(7)]
    pub pending_reset: bool,
    #[id(8)]
    pub queue_len: u16,
    #[id(9)]
    pub queue: [StampedInput; QUEUE as usize],
    #[id(10)]
    pub ordinal: u64,
    #[id(11)]
    pub accepted_irq: Option<u64>,
}

impl Default for BoardState {
    fn default() -> Self {
        Self {
            next_master: 0,
            cpu_edge: None,
            request: None,
            seq: 0,
            irq: 0,
            irq_since: 0,
            pending_reset: false,
            queue_len: 0,
            queue: [StampedInput::default(); QUEUE as usize],
            ordinal: 0,
            accepted_irq: None,
        }
    }
}

impl BoardState {
    pub const fn queued(&self) -> usize {
        self.queue_len as usize
    }

    pub fn next_host(&self) -> Option<u64> {
        (self.queue_len != 0).then_some(self.queue[0].tick)
    }

    pub fn take_host(&mut self, at: u64) -> Option<StampedInput> {
        if self.next_host() != Some(at) {
            return None;
        }
        let event = self.queue[0];
        let len = self.queued();
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = StampedInput::default();
        self.queue_len -= 1;
        Some(event)
    }

    fn valid_queue(&self, cut: u64) -> bool {
        let Some((live, padding)) = self.queue.split_at_checked(self.queued()) else {
            return false;
        };
        padding.iter().all(|e| *e == StampedInput::default())
            && live.iter().enumerate().all(|(index, event)| {
                event.tick >= cut
                    && Machine::live_cut(event.tick)
                    && Machine::live_cut(event.tick + 1)
                    && event.ordinal < self.ordinal
                    && (!event.reset || event.buttons == 0)
                    && live[..index]
                        .iter()
                        .all(|prior| prior.ordinal != event.ordinal)
            })
            && live
                .windows(2)
                .all(|pair| (pair[0].tick, pair[0].ordinal) < (pair[1].tick, pair[1].ordinal))
    }
}

#[derive(Clone, Copy, Pod)]
struct CoreScalars {
    #[id(1)]
    card: CardState,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    input: PadState,
    #[id(4)]
    mix: MixState,
    #[id(5)]
    board: BoardState,
    #[id(6)]
    video: Raster,
}

/// Whole-board scalar snapshot. Device instances keep their own codecs.
#[derive(Clone, Copy, Pod)]
pub struct PceScalars {
    #[id(1)]
    core: CoreScalars,
    #[id(2)]
    single: Option<Saved>,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(
            card,
            CardState,
            mapper::PATH,
            mapper::CHUNK,
            mapper::VERSION
        );
        $visit!(cpu, Snapshot, CPU_PATH, Cpu::CHUNK, Cpu::VERSION);
        $visit!(input, PadState, input::PATH, input::CHUNK, VERSION);
        $visit!(mix, MixState, sound::PATH, sound::CHUNK, VERSION);
        $visit!(board, BoardState, board::PATH, ROOT, VERSION);
    };
}

macro_rules! video_instances {
    ($visit:ident, $live:expr) => {
        if let Some(live) = $live {
            $visit!(
                live,
                vce,
                VceImage,
                video::VCE_PATH,
                Vce::CHUNK_ID,
                Vce::CHUNK_VERSION
            );
            $visit!(
                live,
                vdc,
                VdcImage,
                video::VDC_PATH,
                Vdc::CHUNK_ID,
                Vdc::CHUNK_VERSION
            );
            $visit!(
                live,
                clock,
                Clock,
                video::PATH,
                video::CHUNK,
                LIVE_VIDEO_VERSION
            );
        }
    };
}

impl Machine {
    pub(super) fn scalars(&self) -> PceScalars {
        let core = CoreScalars {
            card: self.devices.card.save(),
            cpu: self.cpu.snapshot(),
            input: self.devices.input.save(),
            mix: self.devices.sound.save(),
            board: self.board,
            video: self.devices.video.save(),
        };
        PceScalars {
            core,
            single: self.devices.video.chips().map(video::Single::save),
        }
    }
}

impl Stateful for Machine {
    type Scalars = PceScalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = ROOT;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut PceScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &PceScalars) {
        let core = &s.core;
        self.devices.card.load(core.card);
        self.cpu.load_scalars(&core.cpu);
        self.devices.input = Input::Pad(core.input);
        self.devices.sound = Sound::Silent(core.mix);
        if let (Some(chips), Some(saved)) = (self.devices.video.chips_mut(), &s.single) {
            chips.load(saved);
        } else {
            self.devices.video = Video::Blank(core.video);
        }
        self.board = core.board;
    }

    fn validate(s: &PceScalars, config: &Parameters) -> Result<(), StateError> {
        let core = &s.core;
        Cpu::validate(&core.cpu, &())?;
        if !core.card.fits(config.profile.mapper)
            || core.input.pins > 3
            || s.single.is_some() != config.single_video
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(live) = &s.single {
            if core.board.irq & !2 != 0 || core.video != Raster::default() {
                return Err(StateError::InvalidScalar);
            }
            live.validate(core.board.next_master, core.board.irq)?;
        } else if core.board.irq != 0 || core.board.irq_since != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &PceScalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let edge = Grid::edge(cut).map_err(|_| StateError::InvalidScalar)?;
        let board = &s.core.board;
        if !Machine::live_cut(edge)
            || Grid::align(edge, MASTER, 0) != Some(board.next_master)
            || board.cpu_edge != board.next_master.checked_sub(Grid::MASTER)
            || (s.single.is_none() && !s.core.video.valid(edge))
            || board.irq_since > edge
            || board.irq_since % Grid::MASTER != 0
            || !s.core.mix.valid(edge)
            || !board.valid_queue(edge)
            || !s.valid_cpu_cut(edge)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        const _: () = assert!(MemId::ordered(&[
            mapper::RAM,
            WRAM,
            video::PALETTE,
            video::VRAM,
            video::SATB
        ]));
        if let Some(ram) = self.devices.card.ram() {
            f(ram);
        }
        f(&self.devices.wram);
        if let Some(video) = self.devices.video.chips() {
            video.blocks(f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(ram) = self.devices.card.ram_mut() {
            f(ram);
        }
        f(&mut self.devices.wram);
        if let Some(video) = self.devices.video.chips_mut() {
            video.blocks_mut(f);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        _: &PceScalars,
        _: Time,
    ) -> Result<(), StateError> {
        if id == video::PALETTE && !wire.chunks_exact(2).all(|word| word[1] <= 1) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                describe::<$ty, _>(w, $path, $tag, $version);
            };
        }
        instances!(describe);
        describe!(video, Raster, video::PATH, video::CHUNK, VERSION);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(b"PCEP");
        if self.params.single_video {
            macro_rules! describe {
                ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                    describe::<$ty, _>(w, $path, $tag, $version);
                };
            }
            instances!(describe);
            describe!(
                vce,
                VceImage,
                video::VCE_PATH,
                Vce::CHUNK_ID,
                Vce::CHUNK_VERSION
            );
            describe!(
                vdc,
                VdcImage,
                video::VDC_PATH,
                Vdc::CHUNK_ID,
                Vdc::CHUNK_VERSION
            );
            describe!(clock, Clock, video::PATH, video::CHUNK, LIVE_VIDEO_VERSION);
        } else {
            Self::describe_instances(w);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        CoreScalars::WIRE_LEN
            + if self.params.single_video {
                Saved::WIRE_LEN - Raster::WIRE_LEN
            } else {
                0
            }
    }

    fn put_positional<W: Put>(&self, s: &PceScalars, w: &mut W) {
        if let Some(live) = &s.single {
            macro_rules! put {
                ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                    s.core.$field.put(w);
                };
                ($owner:ident, $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                    $owner.$field.put(w);
                };
            }
            instances!(put);
            video_instances!(put, Some(live));
        } else {
            s.core.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut PceScalars, r: &mut R) -> Result<(), StateError> {
        if self.params.single_video {
            s.core.video = Raster::default();
            macro_rules! get {
                ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                    s.core.$field.get(r)?;
                };
                ($owner:ident, $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                    $owner.$field.get(r)?;
                };
            }
            instances!(get);
            video_instances!(get, Some(s.single.get_or_insert_default()));
        } else {
            s.single = None;
            s.core.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PceScalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash($path, $tag, &s.core.$field),
                );
            };
            ($owner:ident, $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash($path, $tag, &$owner.$field),
                );
            };
        }
        instances!(hash);
        if s.single.is_some() {
            video_instances!(hash, &s.single);
        } else {
            hash!(video, Raster, video::PATH, video::CHUNK, VERSION);
        }
    }
}

fn describe<P: Pod, W: Put>(w: &mut W, path: [u8; 4], tag: [u8; 4], version: u16) {
    w.put(&path);
    w.put(&tag);
    version.put(w);
    P::describe(w);
}

impl PceScalars {
    fn valid_cpu_cut(&self, cut: u64) -> bool {
        let board = &self.core.board;
        if cut == 0 {
            return self.core.cpu == Snapshot::default()
                && board.request.is_none()
                && board.seq == 0
                && !board.pending_reset
                && board.accepted_irq.is_none()
                && self.core.card.latch == 0
                && self.core.input.pins == 0
                && self.core.input.pressed == 0;
        }
        let mut cpu = Cpu::default();
        cpu.load_scalars(&self.core.cpu);
        let Some(last) = board.cpu_edge else {
            return false;
        };
        if !matches!(
            cpu.phase(),
            Phase::Nominal | Phase::ReadWait | Phase::WriteWait | Phase::Contention
        ) || board.pending_reset && cut <= last + 1
        {
            return false;
        }
        let (remaining, post_wait, interrupt) = cpu_timing(&self.core.cpu);
        let request_ok = match (board.request, cpu.pending_access()) {
            (Some(start), Some(access)) if start <= last && start % Grid::MASTER == 0 => {
                let elapsed = (last - start) / Grid::MASTER;
                let clocks = elapsed + u64::from(remaining);
                let nominal = u64::from(cpu.speed().ticks());
                match cpu.phase() {
                    Phase::Nominal => clocks == nominal,
                    Phase::ReadWait => {
                        let wait = u64::from(access.video_wait(cpu.speed()));
                        wait != 0 && clocks == nominal + wait
                    }
                    Phase::Contention => {
                        let wait = u64::from(access.video_wait(cpu.speed()));
                        let initial = nominal
                            + if matches!(access.direction, top_huc6280::Direction::Read) {
                                wait
                            } else {
                                0
                            };
                        self.single.is_some()
                            && wait != 0
                            && (1..=3).contains(&remaining)
                            && clocks
                                .checked_sub(initial)
                                .is_some_and(|retry| retry != 0 && retry % 3 == 0)
                    }
                    _ => false,
                }
            }
            (None, None) => true,
            _ => false,
        };
        let deferred_wait = cpu
            .pending_access()
            .filter(|access| {
                cpu.phase() == Phase::Contention
                    && matches!(access.direction, top_huc6280::Direction::Write(_))
            })
            .map_or(0, |access| access.video_wait(cpu.speed()));
        request_ok
            && remaining <= u32::from(cpu.speed().ticks())
            && post_wait == deferred_wait
            && board.accepted_irq.is_some() == interrupt
            && board
                .accepted_irq
                .is_none_or(|at| at <= last && at % Grid::MASTER == 0)
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut PceScalars, visitor: &mut V) -> Result<(), Error> {
        macro_rules! visit {
            (card, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance($path, &mapper::file_schema(), &mut s.core.card)?;
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.core.$field,
                )?;
            };
        }
        instances!(visit);
        if s.single.is_some() {
            macro_rules! visit_video {
                ($owner:ident, $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                    visitor.instance(
                        $path,
                        &Schema::<$ty> {
                            tag: $tag,
                            version: $version,
                            previous: None,
                        },
                        &mut $owner.$field,
                    )?;
                };
            }
            video_instances!(visit_video, &mut s.single);
        } else {
            visit!(video, Raster, video::PATH, video::CHUNK, VERSION);
        }
        Ok(())
    }

    fn needs_block_wire(&self, id: MemId) -> bool {
        id == video::PALETTE
    }
}

/// Reusable File serializer and decode staging area for one profile.
pub struct PceFileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    pub bound: usize,
}

impl System<Pce> {
    #[must_use]
    pub const fn pce_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    #[must_use]
    pub const fn pce_fingerprint(&self) -> [u8; 16] {
        self.machine.identity_fingerprint()
    }

    #[must_use]
    pub const fn pce_schema_digest(&self) -> u64 {
        self.machine.schema_digest()
    }

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn pce_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Rejects an incompatible or malformed state before applying it.
    pub fn pce_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses unregistered schemas or unrepresentable state buffer sizes.
    pub fn pce_file_tools(&self) -> Result<PceFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .params
            .with_file(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(PceFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses a provisional cut, unregistered schemas or a short output buffer.
    pub fn pce_save_file(&self, out: &mut [u8], tools: &mut PceFileTools) -> Result<usize, Error> {
        self.machine
            .sys
            .params
            .with_file(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Rejects an incompatible or malformed state before applying it.
    pub fn pce_load_file(
        &mut self,
        input: &[u8],
        tools: &mut PceFileTools,
    ) -> Result<LoadReport, Error> {
        let params = self.machine.sys.params.duplicate();
        let report = params.with_file(|id| {
            file::decode(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}
