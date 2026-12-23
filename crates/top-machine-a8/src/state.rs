// SPDX-License-Identifier: MPL-2.0
//! Canonical Atari XEGS identity, chip instances and bus continuation.

use sha2::{Digest, Sha256};
use top_6502::{Cpu, Lines, Registers, Sally, Snapshot, Timing};
use top_a8::{
    board::BoardState,
    console::ConsolePanel,
    keyboard::{KeyboardConnector, KeyboardPanel},
    pia_wiring,
};
use top_antic::{Antic, AnticState};
use top_audio::a5200::{Mixer, PROFILE as AUDIO_PROFILE};
use top_gtia::{Gtia, State as GtiaState};
use top_pia::{Pia, PiaState};
use top_pokey::{Pokey, PokeyState};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Identity, IdentityField, Medium, Schema, Visitor},
    pod_enum, pod_struct,
};
use top_time::{DomainId, Time};

use crate::{
    BEHAVIOUR_EPOCH, Boot, Config, MACHINE_TAG, Machine, RomImages, TIE_REVISION, VideoStandard,
    cartridge::{CartIdentity, MapperState},
    controllers::{CAPACITY as CONTROLLER_CAPACITY, Controllers},
    input::{CAPACITY, Inputs},
    machine::{
        BOARD_PATH, COLOUR_TICKS, CPU_PATH, MAX_CUT, PIA_PATH, SLOT_TICKS, antic_timing, grid,
        gtia_config, previous,
    },
    video::Video,
};

const BOARD_CHUNK: [u8; 4] = *b"A8BD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 5;
const WIRING: &[u8] = b"XEGS 64 KiB SALLY/ANTIC/GTIA/POKEY/PIA; detachable keyboard, console, two controller jacks (empty, joystick, paddle pair or light gun), primary cart slot";

/// Immutable launch inputs used by continuation validation.
pub struct Parameters {
    config: Config,
    medium: [Medium; 4],
    cartridge: CartIdentity,
    geometry: [u8; 3],
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(super) fn new(config: Config, rom: &RomImages, cartridge: CartIdentity) -> Self {
        let standard = match config.profile.video() {
            VideoStandard::Ntsc => 0,
            VideoStandard::Pal => 1,
        };
        let boot = match config.boot {
            Boot::BasicOff => 0,
            Boot::Basic => 1,
            Boot::Game => 2,
        };
        let geometry = [standard, boot, AUDIO_PROFILE];
        let [os, basic, game] = [&rom.os, &rom.basic, &rom.game].map(|image| {
            image.as_ref().map_or(
                Medium {
                    hash: [0; 32],
                    len: 0,
                },
                |bytes| Medium {
                    hash: Sha256::digest(bytes.as_ref()).into(),
                    len: bytes.len() as u64,
                },
            )
        });
        let medium = [os, basic, game, cartridge.medium()];
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(geometry);
        hash.update(tables.to_be_bytes());
        hash.update(config.profile.video().ticks_per_second().to_be_bytes());
        hash.update([config.power.profile as u8]);
        hash.update(config.power.seed.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(TIE_REVISION.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update(cartridge.type_id().to_be_bytes());
        for image in &medium {
            hash.update(image.hash);
            hash.update(image.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            config,
            medium,
            cartridge,
            geometry,
            tables,
            fingerprint,
        }
    }

    /// The normalized model, boot and durable power-on seed.
    #[must_use]
    pub const fn config(&self) -> Config {
        self.config
    }

    pub(super) const fn cartridge(&self) -> CartIdentity {
        self.cartridge
    }

    // Take the immutable launch identity off the live board before the
    // File decoder borrows the system mutably to replace its state.
    pub(super) fn copy_for_file(&self) -> Self {
        Self {
            medium: self.medium.each_ref().map(|medium| Medium {
                hash: medium.hash,
                len: medium.len,
            }),
            ..*self
        }
    }

    /// Pass the cold identity to the chunked File encoder or decoder.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: self.config.power,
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
                    name: "cartridge type",
                    bytes: &self.cartridge.type_id().to_be_bytes(),
                },
            ],
            manifest: &self.medium,
        })
    }
}

/// Phase of the current SALLY/ANTIC slot, recoverable at a half-cycle cut.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotPhase {
    Closed,
    Dma,
    Rdy,
    Granted,
    Reset,
}

pod_enum!(SlotPhase: u8 { Closed = 0, Dma = 1, Rdy = 2, Granted = 3, Reset = 4 });

#[derive(Clone, Copy)]
pub(super) struct BusCycle {
    pub(super) next_half: u64,
    /// ANTIC's physical sample, independent of the motherboard's retained byte.
    pub(super) shared: u8,
    pub(super) held_read: Option<u8>,
    pub(super) phase: SlotPhase,
    pub(super) reset_held: bool,
}

pod_struct!(BusCycle {
    1 => next_half: u64,
    2 => shared: u8,
    3 => held_read: Option<u8>,
    4 => phase: SlotPhase,
    5 => reset_held: bool,
});

impl BusCycle {
    pub(super) const fn cold(shared: u8) -> Self {
        Self {
            next_half: 0,
            shared,
            held_read: None,
            phase: SlotPhase::Closed,
            reset_held: false,
        }
    }

    fn valid_cpu(self, snapshot: &Snapshot) -> bool {
        let mut cpu = Cpu::<Sally>::new(Registers::ZERO);
        cpu.load_scalars(snapshot);
        let offer = cpu.proposal();
        let in_flight = cpu.in_flight();
        if self.held_read.is_some()
            && (in_flight.is_some() || !offer.is_some_and(top_6502::Proposal::would_read_now))
        {
            return false;
        }
        if (in_flight.is_none() && offer.is_none()) != self.reset_held {
            return false;
        }
        let Some((request, grant, timing)) = in_flight else {
            return match self.phase {
                SlotPhase::Closed | SlotPhase::Dma => true,
                SlotPhase::Rdy => offer.is_some_and(top_6502::Proposal::would_read_now),
                SlotPhase::Granted => false,
                SlotPhase::Reset => self.reset_held,
            };
        };
        let g = if self.phase == SlotPhase::Closed {
            self.next_half.checked_sub(SLOT_TICKS)
        } else {
            self.next_half.checked_sub(COLOUR_TICKS)
        };
        let Some(g) = g else {
            return false;
        };
        let e = g + COLOUR_TICKS;
        let end = g + SLOT_TICKS;
        if grant != g || timing != Timing::timed(e, e, end) {
            return false;
        }
        match self.phase {
            SlotPhase::Closed => cpu.complete(request.id, end).is_ok(),
            SlotPhase::Granted => {
                cpu.effect(request.id, e, |_| 0).is_ok()
                    && cpu.sample(request.id, e, Lines::default()).is_ok()
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    pins: BoardState,
    #[id(2)]
    bus: BusCycle,
    #[id(3)]
    console: ConsolePanel,
}

#[derive(Clone, Copy, Pod)]
pub(super) struct OutputState {
    #[id(1)]
    pub(super) fields: u64,
    #[id(2)]
    pub(super) retime: u64,
    #[id(3)]
    pub(super) video: Video,
    #[id(4)]
    pub(super) audio: Mixer,
}

impl OutputState {
    pub(super) const COLD: Self = Self {
        fields: 0,
        retime: 0,
        video: Video::COLD,
        audio: Mixer::POWER_ON,
    };
}

/// Saved board continuation and one scalar instance per chip.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    antic: AnticState,
    #[id(4)]
    pub(super) pokey: PokeyState,
    #[id(5)]
    pub(super) gtia: GtiaState,
    #[id(6)]
    pia: PiaState,
    #[id(7)]
    inputs: Inputs,
    #[id(8)]
    output: OutputState,
    #[id(9)]
    keyboard: KeyboardPanel,
    #[id(10)]
    mapper: MapperState,
    #[id(11)]
    controllers: Controllers,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(
            cpu,
            Snapshot,
            CPU_PATH,
            Cpu::<Sally>::CHUNK,
            Cpu::<Sally>::VERSION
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
        $visit!(pia, PiaState, PIA_PATH, Pia::CHUNK, Pia::VERSION);
        $visit!(inputs, Inputs, [6, 0, 0, 0], *b"A8IO", 2_u16);
        $visit!(output, OutputState, [7, 0, 0, 0], *b"A8AV", 1_u16);
        $visit!(keyboard, KeyboardPanel, [8, 0, 0, 0], *b"A8KB", 1_u16);
        $visit!(mapper, MapperState, [9, 0, 0, 0], *b"A8MP", 1_u16);
        $visit!(controllers, Controllers, [10, 0, 0, 0], *b"A8CT", 2_u16);
    };
}

impl Machine {
    /// Identity of the resolved launch for the kernel state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: CAPACITY + CONTROLLER_CAPACITY,
        }
    }

    /// Capture the board and chip scalars for a checkpoint or decode destination.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut antic = AnticState::cold();
        let mut pokey = PokeyState::default();
        let mut pia = PiaState::cold();
        self.antic.save_scalars(&mut antic);
        self.pokey.save_scalars(&mut pokey);
        self.board.pia().save_scalars(&mut pia);
        let KeyboardConnector::Detachable(keyboard) = self.keyboard;
        Scalars {
            board: BoardScalars {
                pins: self.board.state(),
                bus: self.bus,
                console: self.console,
            },
            cpu: self.cpu.snapshot(),
            antic,
            pokey,
            gtia: self.gtia.snapshot(),
            pia,
            inputs: self.inputs,
            output: self.output,
            keyboard,
            mapper: MapperState::capture(self.board.primary()),
            controllers: self.controllers,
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
        s.mapper.restore(self.board.primary_mut());
        self.board.pia_mut().load_scalars(&s.pia);
        self.board
            .restore_state(s.board.pins)
            .expect("validated board pins");
        self.bus = s.board.bus;
        self.console = s.board.console;
        self.cpu.load_scalars(&s.cpu);
        self.antic.load_scalars(&s.antic);
        self.pokey.load_scalars(&s.pokey);
        self.gtia.load_scalars(&s.gtia);
        self.inputs = s.inputs;
        self.output = s.output;
        self.keyboard = KeyboardConnector::Detachable(s.keyboard);
        self.controllers = s.controllers;
        self.ports = s.controllers.devices();
        self.publish_pins = false;
        self.schedule_guns(self.bus.next_half);
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let profile = params.config.profile;
        s.board.pins.validate()?;
        if s.board.pins.claims() != s.mapper.claims(params.cartridge)? || !s.keyboard.valid() {
            return Err(StateError::InvalidScalar);
        }
        s.controllers.validate()?;
        Cpu::<Sally>::validate(&s.cpu, &())?;
        Antic::validate(&s.antic, &antic_timing(profile.video()))?;
        Pokey::validate(&s.pokey, &())?;
        Gtia::validate(&s.gtia, &gtia_config(profile.video()))?;
        Pia::validate(&s.pia, &pia_wiring::config(PIA_PATH, params.config.power))
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let bus = s.board.bus;
        let open = bus.phase != SlotPhase::Closed;
        let standard = params.config.profile.video();
        let mut gtia = Gtia::power_on(gtia_config(standard));
        gtia.load_scalars(&s.gtia);
        let mut pokey = Pokey::new();
        pokey.load_scalars(&s.pokey);
        let beam = s.antic.beam();
        let last = if open { beam } else { previous(beam, standard) };
        if cut.domain != DomainId::Md
            || cut.edge > MAX_CUT
            || bus.next_half != cut.edge.div_ceil(COLOUR_TICKS) * COLOUR_TICKS
            || open != (bus.next_half % SLOT_TICKS != 0)
            || !s.antic.valid_board_cut(open)
            || s.gtia.next_clock() != 2 * s.antic.beam().cycle + u8::from(open)
            || pokey.half_clock() != bus.next_half / COLOUR_TICKS
            || !bus.valid_cpu(&s.cpu)
            || !s.inputs.valid_at(cut.edge)
            || !s.controllers.valid_at(cut.edge)
            || !s.controllers.drives(standard, &s.pokey, &s.gtia)
            || s.output.audio.speaker() != (gtia.console_output() & 8 != 0)
            || !s.output.audio.valid_at_rate(grid(standard), cut.edge)
            || !s.output.video.valid_at(
                cut.edge,
                last.line,
                2 * last.cycle + u8::from(!open),
                gtia.held_clock(),
            )
        {
            return Err(StateError::InvalidScalar);
        }
        // Read the live pins of the validation copy with GTIA's latches bypassed.
        let _ = gtia.write(0, 0x1d, 0);
        let _ = gtia.write(0, 0x1f, 0);
        if gtia.read(0x12) != u8::from(KeyboardConnector::Detachable(s.keyboard).connected())
            || gtia.read(0x1f) != s.board.console.consol_levels() | 8
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(self.board.ram());
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(self.board.ram_mut());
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
