// SPDX-License-Identifier: MPL-2.0
//! Canonical traversal in instance-path order (ADR-0033 §6).

use sha2::{Digest, Sha256};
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
    PceController,
    board::{self, MASTER, Machine, Pce, PceHostInput, QUEUE, WRAM},
    debug::cpu_timing,
    input::{self, PadState, PceButtons, port::PortState},
    mapper::{self, CardState},
    profile::PceProfile,
    sound::{self, MixState, Sound},
    video::{self, Raster, Video},
};
use crate::System;

const ROOT: [u8; 4] = *b"PCEB";
const CPU_PATH: [u8; 4] = *b"CPU0";
const VERSION: u16 = 1;
/// `PCIO` for every topology but the CORE1 pad.
const PORT_VERSION: u16 = 2;
const EPOCH: u32 = 1;
// HuC6280 action lock and XXH64 of current continuation digests in form order.
const CPU_BEHAVIOUR: u64 = 0x426c_f053_f184_8316;
const CPU_CONTRACT: u64 = 0xf7d3_bc49_7674_f6e7;

pub struct Parameters {
    pub(super) profile: PceProfile,
    media: [Medium; 1],
    table: [u8; 8],
}

impl Parameters {
    pub(super) fn new(profile: PceProfile, bytes: &[u8]) -> Self {
        Self {
            profile,
            media: [Medium {
                hash: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            }],
            table: board::TABLE.fingerprint().to_be_bytes(),
        }
    }

    fn fingerprint(&self) -> [u8; 16] {
        let medium = &self.media[0];
        let mut digest = Sha256::new();
        digest.update(board::POLICY);
        digest.update(self.table);
        digest.update(CPU_BEHAVIOUR.to_be_bytes());
        digest.update(CPU_CONTRACT.to_be_bytes());
        digest.update(self.profile.identity());
        if !self.profile.controller.is_digital() {
            digest.update(self.profile.controller.slots().map(|device| device as u8));
        }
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
            behaviour_epoch: EPOCH,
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
                    bytes: board::POLICY,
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
    /// A CORE1 pad level, or a reset when `pad` is absent.
    pub fn new(tick: u64, ordinal: u64, pad: Option<PceButtons>) -> Self {
        Self {
            tick,
            ordinal,
            reset: pad.is_none(),
            buttons: pad.map_or(0, |pressed| pressed.0.to_le_bytes()[0]),
        }
    }

    pub const fn input(self) -> PceHostInput {
        if self.reset {
            PceHostInput::Reset
        } else {
            PceHostInput::Pad(PceButtons(u16::from_le_bytes([self.buttons, 0])))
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

    /// The ordinal of the event due at `at`, if any.
    pub fn due(&self, at: u64) -> Option<u64> {
        (self.next_host() == Some(at)).then_some(self.queue[0].ordinal)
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

/// Whole-board scalar snapshot. Device instances keep their own codecs.
#[derive(Clone, Copy, Pod)]
pub struct PceScalars {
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
    #[id(7)]
    port: PortState,
}

// Instance-path order. The socket's chunk is `PCIO` v1 for the CORE1 pad and
// v2 for a port topology. Exactly one of the two is present.
macro_rules! instances {
    ($visit:ident, $digital:expr) => {
        $visit!(
            card,
            CardState,
            mapper::PATH,
            mapper::CHUNK,
            mapper::VERSION
        );
        $visit!(cpu, Snapshot, CPU_PATH, Cpu::CHUNK, Cpu::VERSION);
        if $digital {
            $visit!(input, PadState, input::PATH, input::CHUNK, VERSION);
        } else {
            $visit!(port, PortState, input::PATH, input::CHUNK, PORT_VERSION);
        }
        $visit!(mix, MixState, sound::PATH, sound::CHUNK, VERSION);
        $visit!(board, BoardState, board::PATH, ROOT, VERSION);
        $visit!(video, Raster, video::PATH, video::CHUNK, VERSION);
    };
}

fn describe<W: Put>(w: &mut W, digital: bool) {
    macro_rules! describe {
        ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            w.put(&$path);
            w.put(&$tag);
            $version.put(w);
            <$ty>::describe(w);
        };
    }
    instances!(describe, digital);
}

impl Machine {
    pub(super) fn scalars(&self) -> PceScalars {
        let (input, port) = self.devices.input.save();
        PceScalars {
            card: self.devices.card.save(),
            cpu: self.cpu.snapshot(),
            input,
            mix: self.devices.sound.save(),
            board: self.board,
            video: self.devices.video.save(),
            port,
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
        self.devices.card.load(s.card);
        self.cpu.load_scalars(&s.cpu);
        self.devices.input.load(s.input, &s.port);
        self.devices.sound = Sound::Silent(s.mix);
        self.devices.video = Video::Blank(s.video);
        self.board = s.board;
    }

    fn validate(s: &PceScalars, config: &Parameters) -> Result<(), StateError> {
        Cpu::validate(&s.cpu, &())?;
        let controller = config.profile.controller;
        let socket = if controller.is_digital() {
            s.input.pins <= 3 && s.port == PortState::default()
        } else {
            // Ticks and ordinals are bounded against the cut in `validate_cut`.
            s.input == PadState::default() && s.port.topology == controller.code()
        };
        if !s.card.fits(config.profile.mapper)
            || !socket
            || s.board.irq != 0
            || s.board.irq_since != 0
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &PceScalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let edge = Grid::edge(cut).map_err(|_| StateError::InvalidScalar)?;
        let board = &s.board;
        if !Machine::live_cut(edge)
            || Grid::align(edge, MASTER, 0) != Some(board.next_master)
            || board.cpu_edge != board.next_master.checked_sub(Grid::MASTER)
            || !s.video.valid(edge)
            || !s.mix.valid(edge)
            || !board.valid_queue(edge)
            || !s.valid_port(config.profile.controller, edge)
            || !s.valid_cpu_cut(edge)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    // `(path, key)` order: the optional card RAM precedes work RAM.
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        const _: () = assert!(MemId::ordered(&[mapper::RAM, WRAM]));
        if let Some(ram) = self.devices.card.ram() {
            f(ram);
        }
        f(&self.devices.wram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(ram) = self.devices.card.ram_mut() {
            f(ram);
        }
        f(&mut self.devices.wram);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe(w, true);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(b"PCEP");
        describe(w, self.params.profile.controller.is_digital());
    }

    fn positional_scalar_len(&self) -> usize {
        PceScalars::WIRE_LEN
            - if self.params.profile.controller.is_digital() {
                PortState::WIRE_LEN
            } else {
                PadState::WIRE_LEN
            }
    }

    fn put_positional<W: Put>(&self, s: &PceScalars, w: &mut W) {
        s.card.put(w);
        s.cpu.put(w);
        if self.params.profile.controller.is_digital() {
            s.input.put(w);
        } else {
            s.port.put(w);
        }
        s.mix.put(w);
        s.board.put(w);
        s.video.put(w);
    }

    fn get_positional<R: Get>(&self, s: &mut PceScalars, r: &mut R) -> Result<(), StateError> {
        s.card.get(r)?;
        s.cpu.get(r)?;
        if self.params.profile.controller.is_digital() {
            s.input.get(r)?;
            s.port = PortState::default();
        } else {
            s.input = PadState::default();
            s.port.get(r)?;
        }
        s.mix.get(r)?;
        s.board.get(r)?;
        s.video.get(r)
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PceScalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash, s.port.topology == 0);
    }
}

impl PceScalars {
    /// The port against its topology and the board's shared queue bounds.
    fn valid_port(&self, controller: PceController, cut: u64) -> bool {
        if controller.is_digital() {
            return true;
        }
        let board = &self.board;
        let queued = &board.queue[..board.queued()];
        self.port.valid(controller, cut, board.ordinal)
            && (cut != 0 || self.port.pristine(controller))
            && board.queued() + self.port.queued() <= usize::from(QUEUE)
            && self.port.events().iter().all(|event| {
                Machine::live_cut(event.tick)
                    && Machine::live_cut(event.tick + 1)
                    && queued.iter().all(|other| other.ordinal != event.ordinal)
            })
    }

    fn valid_cpu_cut(&self, cut: u64) -> bool {
        let board = &self.board;
        if cut == 0 {
            return self.cpu == Snapshot::default()
                && board.request.is_none()
                && board.seq == 0
                && !board.pending_reset
                && board.accepted_irq.is_none()
                && self.card.latch == 0
                && self.input == PadState::default();
        }
        let mut cpu = Cpu::default();
        cpu.load_scalars(&self.cpu);
        let Some(last) = board.cpu_edge else {
            return false;
        };
        if !matches!(
            cpu.phase(),
            Phase::Nominal | Phase::ReadWait | Phase::WriteWait
        ) || board.pending_reset && cut <= last + 1
        {
            return false;
        }
        let (remaining, post_wait, interrupt) = cpu_timing(&self.cpu);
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
                    _ => false,
                }
            }
            (None, None) => true,
            _ => false,
        };
        request_ok
            && remaining <= u32::from(cpu.speed().ticks())
            && post_wait == 0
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
                visitor.instance($path, &mapper::file_schema(), &mut s.card)?;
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
        instances!(visit, s.port.topology == 0);
        Ok(())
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
