// SPDX-License-Identifier: MPL-2.0

use sha2::{Digest, Sha256};
use top_6502::{Cpu, Lines, Sally, Snapshot, Timing as CpuTiming};
use top_antic::{Antic, AnticState, Timing};
use top_audio::a5200::{Mixer, PROFILE};
use top_cart::a5200::{CartState, Cartridge, Introspect};
use top_gtia::{Gtia, State as GtiaState};
use top_pokey::{Pokey, PokeyState};
use top_state::{
    Form, MachineIdentity, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error as FileError, FileMachine, Identity, IdentityField, LoadReport,
        MediaPolicy, Medium, Schema, Visitor,
    },
};
use top_time::Time;

use super::board::{DRAM, NTSC_SYNC};
use super::controller::{Device, PotDrive};
use super::gtia::NTSC_GTIA;
use super::run::{TABLE, previous};
use super::video::GtiaVideoState;
use super::{
    A5200, BEHAVIOUR_EPOCH, COLOUR_TICKS, Config, DOMAIN, Error, FirmwareRole, Input, MACHINE_TAG,
    Machine, POSITIONAL_REVISION, SLOT_TICKS, TICKS_PER_SECOND, TIE_REVISION,
};
use crate::System;

const CHUNK: [u8; 4] = *b"A5BD";
const VERSION: u16 = 2;
const QUEUE: u16 = 64;
const COMPOSITION: &[u8] =
    b"A520 SALLY/ANTIC/GTIA/POKEY, linear cartridge, CX52/CX53 jacks, native video and PCM";

pub struct Parameters {
    pub(super) config: Config,
    cart: Cartridge,
    media: [Medium; 2],
    /// Model, mapper, firmware role, jack signals, audio profile and, only
    /// when one is plugged in, the jack adapters.
    geometry: [u8; 6],
    tables: u64,
}

impl Parameters {
    pub(super) fn new(config: Config, cart: &Cartridge, role: FirmwareRole, bios: &[u8]) -> Self {
        let [jacks, adapters] = config.jack_identity();
        Self {
            config,
            cart: cart.clone(),
            media: [bios, cart.rom()].map(|bytes| Medium {
                hash: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            }),
            geometry: [
                config.model as u8,
                cart.scheme() as u8,
                role as u8,
                jacks,
                PROFILE, // audio profile
                adapters,
            ],
            tables: TABLE.fingerprint(),
        }
    }

    /// Adapter-free machines keep the five bytes they had before adapters.
    fn geometry(&self) -> &[u8] {
        let [.., adapters] = self.geometry;
        &self.geometry[..5 + usize::from(adapters != 0)]
    }

    pub(super) fn machine_identity(&self) -> MachineIdentity<'static> {
        // Profile ID 7 is SALLY on the shared 6502 v1 continuation codec.
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(COMPOSITION);
        hash.update(self.geometry());
        hash.update(self.tables.to_be_bytes());
        hash.update([self.config.power.profile as u8, 7]);
        hash.update(self.config.power.seed.to_be_bytes());
        hash.update(TICKS_PER_SECOND.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(TIE_REVISION.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for medium in &self.media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        MachineIdentity {
            fingerprint,
            behaviour_epoch: u32::from(BEHAVIOUR_EPOCH),
            tables: self.tables,
            continuations: &[],
            host_event_capacity: QUEUE,
        }
    }

    fn with_file<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: self.config.power,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: COMPOSITION,
                },
                IdentityField {
                    name: "geometry",
                    bytes: self.geometry(),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.media,
        })
    }

    fn duplicate(&self) -> Self {
        Self {
            cart: self.cart.clone(),
            media: self.media.each_ref().map(|m| Medium {
                hash: m.hash,
                len: m.len,
            }),
            ..*self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct Pad {
    #[id(1)]
    pub(super) axes: [u8; 2],
    #[id(2)]
    pub(super) keys: u16,
    #[id(3)]
    pub(super) lower_fire: bool,
    #[id(4)]
    pub(super) upper_fire: bool,
    /// The latest CX53 motion report.
    #[id(5)]
    pub(super) motion: [i16; 2],
}

impl Pad {
    const EMPTY: Self = Self {
        axes: [128; 2],
        keys: 0,
        lower_fire: false,
        upper_fire: false,
        motion: [0; 2],
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct StampedInput {
    #[id(1)]
    pub(super) tick: u64,
    #[id(2)]
    port: u8,
    #[id(3)]
    pad: Pad,
    /// A motion report, which replaces only `pad.motion`.
    #[id(4)]
    moved: bool,
}

impl StampedInput {
    const VACANT: Self = Self {
        tick: 0,
        port: 4,
        pad: Pad::EMPTY,
        moved: false,
    };

    pub(super) const fn new(tick: u64, input: Input) -> Self {
        match input {
            Input::WarmReset => Self {
                tick,
                ..Self::VACANT
            },
            Input::Controller(pad) => Self {
                tick,
                port: pad.port,
                pad: Pad {
                    axes: pad.axes,
                    keys: pad.keys,
                    lower_fire: pad.lower_fire,
                    upper_fire: pad.upper_fire,
                    motion: [0; 2],
                },
                moved: false,
            },
            Input::Trackball { port, delta } => Self {
                tick,
                port,
                pad: Pad {
                    motion: delta,
                    ..Pad::EMPTY
                },
                moved: true,
            },
        }
    }

    pub(super) fn apply(self, board: &mut BoardState) -> bool {
        if self.port == 4 {
            board.reset_pending = true;
            false
        } else {
            let pad = &mut board.pads[usize::from(self.port)];
            if self.moved {
                pad.motion = self.pad.motion;
            } else {
                *pad = Pad {
                    motion: pad.motion,
                    ..self.pad
                };
            }
            true
        }
    }

    fn valid(&self, config: Config) -> bool {
        if self.port == 4 {
            return !self.moved && self.pad == Pad::EMPTY;
        }
        match config.device(usize::from(self.port)) {
            Device::Disconnected => false,
            device if self.moved => {
                device == Device::Trackball
                    && self.pad
                        == Pad {
                            motion: self.pad.motion,
                            ..Pad::EMPTY
                        }
            }
            device => {
                device.produces(self.pad.axes)
                    && self.pad.keys < 0x8000
                    && self.pad.motion == [0; 2]
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum SlotPhase {
    Closed,
    Dma,
    Rdy,
    Granted,
    Reset,
}

top_state::pod_enum!(SlotPhase: u8 { Closed = 0, Dma = 1, Rdy = 2, Granted = 3, Reset = 4 });

#[derive(Clone, Copy, Debug, Pod)]
pub(super) struct BoardState {
    #[id(1)]
    pub(super) next_half: u64,
    #[id(2)]
    pub(super) cpu_bus: u8,
    #[id(3)]
    pub(super) shared_bus: u8,
    #[id(4)]
    pub(super) held_read: Option<u8>,
    #[id(5)]
    pub(super) phase: SlotPhase,
    #[id(6)]
    pub(super) reset_pending: bool,
    #[id(7)]
    pub(super) reset_held: bool,
    #[id(8)]
    pub(super) pads: [Pad; 4],
    #[id(9)]
    pub(super) consol: Option<u8>,
    #[id(10)]
    pub(super) queue_len: u16,
    #[id(11)]
    pub(super) queue: [StampedInput; QUEUE as usize],
    #[id(12)]
    pub(super) fields: u64,
    #[id(13)]
    pub(super) retime: u64,
    #[id(14)]
    pub(super) drive: PotDrive,
}

impl BoardState {
    pub(super) const COLD: Self = Self {
        next_half: 0,
        cpu_bus: 0,
        shared_bus: 0,
        held_read: None,
        phase: SlotPhase::Closed,
        reset_pending: false,
        reset_held: false,
        pads: [Pad::EMPTY; 4],
        consol: None,
        queue_len: 0,
        queue: [StampedInput::VACANT; QUEUE as usize],
        fields: 0,
        retime: 0,
        drive: PotDrive::OFF,
    };

    pub(super) fn push_input(&mut self, event: StampedInput) -> Result<(), Error> {
        let len = usize::from(self.queue_len);
        if len == self.queue.len() {
            return Err(Error::QueueFull);
        }
        let index = self.queue[..len].partition_point(|old| old.tick <= event.tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = event;
        self.queue_len += 1;
        Ok(())
    }

    pub(super) fn controller_at(&self, tick: u64, port: u8) -> Pad {
        let queue = &self.queue[..usize::from(self.queue_len)];
        let due = queue.partition_point(|event| event.tick <= tick);
        queue[..due]
            .iter()
            .rev()
            .find(|event| event.port == port && !event.moved)
            .map_or(self.pads[usize::from(port)], |event| event.pad)
    }

    pub(super) fn next_input(&self) -> u64 {
        if self.queue_len == 0 {
            u64::MAX
        } else {
            self.queue[0].tick
        }
    }

    pub(super) fn pop_input(&mut self) -> StampedInput {
        let len = usize::from(self.queue_len);
        let event = self.queue[0];
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = StampedInput::VACANT;
        self.queue_len -= 1;
        event
    }

    fn valid(&self, config: Config, cut: u64) -> bool {
        let Some((queue, padding)) = self.queue.split_at_checked(usize::from(self.queue_len))
        else {
            return false;
        };
        self.consol.is_none_or(|value| value < 16)
            && self
                .pads
                .iter()
                .enumerate()
                .all(|(port, pad)| match config.device(port) {
                    Device::Disconnected => *pad == Pad::EMPTY,
                    Device::Trackball => pad.keys < 0x8000,
                    device => {
                        device.produces(pad.axes) && pad.keys < 0x8000 && pad.motion == [0; 2]
                    }
                })
            && self.drive.valid(config, &self.pads, self.consol)
            && queue
                .iter()
                .all(|e| (cut..=u64::MAX - SLOT_TICKS).contains(&e.tick) && e.valid(config))
            && queue.windows(2).all(|pair| pair[0].tick <= pair[1].tick)
            && padding.iter().all(|e| *e == StampedInput::VACANT)
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    wiring: BoardState,
    #[id(2)]
    cart: CartState,
}

#[derive(Clone, Copy, Pod)]
struct AvScalars {
    #[id(1)]
    video: GtiaVideoState,
    #[id(2)]
    audio: Mixer,
}

/// Board, CPU receipt and chip continuations in instance order.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    antic: AnticState,
    #[id(4)]
    pokey: PokeyState,
    #[id(5)]
    gtia: GtiaState,
    #[id(6)]
    av: AvScalars,
}

type SallyCpu = Cpu<Sally>;

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, [0, 0, 0, 0], CHUNK, VERSION);
        $visit!(
            cpu,
            Snapshot,
            [1, 0, 0, 0],
            SallyCpu::CHUNK,
            SallyCpu::VERSION
        );
        $visit!(
            antic,
            AnticState,
            [2, 0, 0, 0],
            Antic::CHUNK,
            Antic::VERSION
        );
        $visit!(
            pokey,
            PokeyState,
            [3, 0, 0, 0],
            Pokey::CHUNK,
            Pokey::VERSION
        );
        $visit!(gtia, GtiaState, [4, 0, 0, 0], Gtia::CHUNK, Gtia::VERSION);
        $visit!(av, AvScalars, [5, 0, 0, 0], *b"A5AV", 1_u16);
    };
}

impl Machine {
    pub(super) fn scalars(&self) -> Scalars {
        let mut antic = AnticState::cold();
        let mut pokey = PokeyState::default();
        self.antic.save_scalars(&mut antic);
        self.pokey.save_scalars(&mut pokey);
        Scalars {
            board: BoardScalars {
                wiring: self.board,
                cart: self.cart.state(),
            },
            cpu: self.cpu.snapshot(),
            antic,
            pokey,
            gtia: self.gtia.snapshot(),
            av: AvScalars {
                video: self.video,
                audio: self.audio,
            },
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = CHUNK;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.board = s.board.wiring;
        self.cart
            .restore(s.board.cart)
            .expect("validated cartridge continuation");
        self.cpu.load_scalars(&s.cpu);
        self.antic.load_scalars(&s.antic);
        self.pokey.load_scalars(&s.pokey);
        self.gtia.load_scalars(&s.gtia);
        self.video = s.av.video;
        self.audio = s.av.audio;
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        params.cart.clone().restore(s.board.cart)?;
        SallyCpu::validate(&s.cpu, &())?;
        Antic::validate(&s.antic, &Timing::ntsc(NTSC_SYNC))?;
        Pokey::validate(&s.pokey, &())?;
        Gtia::validate(&s.gtia, &NTSC_GTIA)
    }

    fn validate_cut(s: &Scalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let board = &s.board.wiring;
        let open = board.phase != SlotPhase::Closed;
        let mut pokey = Pokey::new();
        pokey.load_scalars(&s.pokey);
        let mut gtia = Gtia::power_on(NTSC_GTIA);
        gtia.load_scalars(&s.gtia);
        let beam = s.antic.beam();
        let last_beam = if open { beam } else { previous(beam) };
        let last_x = 2 * last_beam.cycle + u8::from(!open);
        if cut.domain != DOMAIN
            || cut.edge > u64::MAX - SLOT_TICKS
            || board.next_half != cut.edge.div_ceil(COLOUR_TICKS) * COLOUR_TICKS
            || open != (board.next_half % SLOT_TICKS != 0)
            || !s.antic.valid_board_cut(open)
            || s.gtia.next_clock() != 2 * s.antic.beam().cycle + u8::from(open)
            || gtia.console_output() != board.consol.unwrap_or(15)
            || pokey.half_clock() != board.next_half / COLOUR_TICKS
            || !board.valid(config.config, cut.edge)
            || !s
                .av
                .video
                .valid_at(cut.edge, last_beam, last_x, gtia.held_clock())
            || !s.av.audio.valid_at(cut.edge)
            || !s.valid_cpu_cut()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    top_state::ordered_blocks!(dram => DRAM);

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

impl Scalars {
    fn valid_cpu_cut(&self) -> bool {
        let b = &self.board.wiring;
        let mut cpu = SallyCpu::new(top_6502::Registers::ZERO);
        cpu.load_scalars(&self.cpu);
        let in_flight = cpu.in_flight();
        if b.held_read.is_some()
            && (in_flight.is_some()
                || !cpu
                    .proposal()
                    .is_some_and(top_6502::Proposal::would_read_now))
        {
            return false;
        }
        if (in_flight.is_none() && cpu.proposal().is_none()) != b.reset_held {
            return false;
        }
        if let Some((request, grant, timing)) = in_flight {
            if b.next_half == 0 {
                return false;
            }
            let g = b.next_half
                - if b.phase == SlotPhase::Closed {
                    SLOT_TICKS
                } else {
                    COLOUR_TICKS
                };
            let e = g + COLOUR_TICKS;
            let end = g + SLOT_TICKS;
            if grant != g || timing != CpuTiming::timed(e, e, end) {
                return false;
            }
            return match b.phase {
                SlotPhase::Closed => cpu.complete(request.id, end).is_ok(),
                SlotPhase::Granted => {
                    cpu.effect(request.id, e, |_| 0).is_ok()
                        && cpu.sample(request.id, e, Lines::default()).is_ok()
                }
                _ => false,
            };
        }
        b.phase != SlotPhase::Granted && (b.phase != SlotPhase::Reset || b.reset_held)
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), FileError> {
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

/// Reusable File encoding and decode staging space.
pub struct A5200FileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    pub bound: usize,
}

impl System<A5200> {
    /// SHA-256 of the monitor mapped at cold entry.
    #[must_use]
    pub const fn a5200_bios_sha256(&self) -> [u8; 32] {
        self.machine.sys.params.media[0].hash
    }

    #[must_use]
    pub const fn a5200_fingerprint(&self) -> [u8; 16] {
        self.machine.identity_fingerprint()
    }

    #[must_use]
    pub const fn a5200_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// # Errors
    /// Refuses a provisional cut or a short buffer.
    pub fn a5200_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses malformed or incompatible snapshots before changing the board.
    pub fn a5200_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses an unregistered layout or an unrepresentable state size.
    pub fn a5200_file_tools(&self) -> Result<A5200FileTools, FileError> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .params
            .with_file(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(A5200FileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses a provisional cut or insufficient output space.
    pub fn a5200_save_file(
        &self,
        out: &mut [u8],
        tools: &mut A5200FileTools,
    ) -> Result<usize, FileError> {
        self.machine
            .sys
            .params
            .with_file(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Refuses malformed data or the wrong identity before changing the board.
    pub fn a5200_load_file(
        &mut self,
        input: &[u8],
        tools: &mut A5200FileTools,
    ) -> Result<LoadReport, FileError> {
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
