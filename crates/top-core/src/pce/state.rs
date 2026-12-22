// SPDX-License-Identifier: MPL-2.0
//! Canonical traversal in instance-path order (ADR-0033 §6).

use sha2::{Digest, Sha256};
use top_huc6280::{Cpu, Phase, Snapshot};
use top_hucpsg::{Psg, PsgScalars};
use top_state::{
    Form, MachineIdentity, MemBlock, MemId, Pod, Put, Scratch, StateError, Stateful,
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
    sound::{self, SoundState},
    video::{self, Raster, Video},
};
use crate::System;

const ROOT: [u8; 4] = *b"PCEB";
const CPU_PATH: [u8; 4] = *b"CPU0";
const VERSION: u16 = 1;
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
        digest.update(sound::POLICY);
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
                    name: "PSG and mixer",
                    bytes: sound::POLICY,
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
    mix: SoundState,
    #[id(5)]
    board: BoardState,
    #[id(6)]
    video: Raster,
    #[id(7)]
    psg: PsgScalars,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(card, CardState, mapper::PATH, mapper::CHUNK, VERSION);
        $visit!(cpu, Snapshot, CPU_PATH, Cpu::CHUNK, Cpu::VERSION);
        $visit!(input, PadState, input::PATH, input::CHUNK, VERSION);
        $visit!(mix, SoundState, sound::PATH, sound::CHUNK, sound::VERSION);
        $visit!(board, BoardState, board::PATH, ROOT, VERSION);
        $visit!(psg, PsgScalars, Psg::PATH, Psg::CHUNK, Psg::VERSION);
        $visit!(video, Raster, video::PATH, video::CHUNK, VERSION);
    };
}

impl Machine {
    pub(super) fn scalars(&self) -> PceScalars {
        PceScalars {
            card: self.devices.card.save(),
            cpu: self.cpu.snapshot(),
            input: self.devices.input.save(),
            mix: self.devices.sound.save(),
            board: self.board,
            video: self.devices.video.save(),
            psg: self.devices.sound.save_psg(),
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
        self.cpu.load_scalars(&s.cpu);
        self.devices.input = Input::Pad(s.input);
        self.devices.sound.load(s.mix, &s.psg);
        self.devices.video = Video::Blank(s.video);
        self.board = s.board;
    }

    fn validate(s: &PceScalars, config: &Parameters) -> Result<(), StateError> {
        Cpu::validate(&s.cpu, &())?;
        s.mix.validate(&s.psg, config.profile)?;
        if s.card.linear != config.profile.linear as u8
            || s.input.pins > 3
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
            || !s.mix.valid_cut(&s.psg, config.profile, edge)
            || !board.valid_queue(edge)
            || !s.valid_cpu_cut(edge)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        const _: () = assert!(
            MemId::ordered(&[WRAM, sound::WAVE]),
            "unordered memory block IDs"
        );
        f(&self.devices.wram);
        self.devices.sound.psg().blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.devices.wram);
        self.devices.sound.psg_mut().blocks_mut(f);
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        s: &PceScalars,
        cut: Time,
    ) -> Result<(), StateError> {
        if id == sound::WAVE {
            self.devices
                .sound
                .psg()
                .validate_block_wire(id, wire, &s.psg, cut)
        } else {
            Ok(())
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
        w.put(b"PCEP");
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PceScalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl PceScalars {
    fn valid_cpu_cut(&self, cut: u64) -> bool {
        let board = &self.board;
        if cut == 0 {
            return self.cpu == Snapshot::default()
                && board.request.is_none()
                && board.seq == 0
                && !board.pending_reset
                && board.accepted_irq.is_none()
                && self.input.pins == 0
                && self.input.pressed == 0;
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
    fn needs_block_wire(&self, id: MemId) -> bool {
        id == sound::WAVE
    }

    fn visit<V: Visitor>(s: &mut PceScalars, visitor: &mut V) -> Result<(), Error> {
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
