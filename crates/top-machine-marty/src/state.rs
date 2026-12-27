// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths of
//! ADR-0055 section 3, and their validation.
//!
//! # Rules
//!
//! 1. **Cut.** A state is that of the machine between two runs, at the target
//!    of the last one. Every device stands at the tick before it. The state of
//!    a machine after a [`Fault`](crate::machine::Fault) is not one to save.
//! 2. **Open step.** A cut can be inside an instruction. The state then has the
//!    processor at the start of the step and the record of the step.
//! 3. **Derived.** The next wake of the board and the next end of a line are not
//!    saved. They follow from the devices.
//! 4. **Media.** A state file with a floppy in the drive needs the same floppy
//!    there, and one with an empty drive needs an empty one, checked in
//!    [`FileMachine::admits_file`]. [`Stateful::validate_attachments`] accepts
//!    any disk that fits the saved drive. On a mismatch it distinguishes a
//!    missing or different disk from an inconsistent state of the same disk.
//!    The rules are in [`disk`](crate::disk).
//! 5. **Main memory.** The composition already names the total MiB. Both the
//!    slot fingerprint and the file identity use that same description. The
//!    main block keeps its key and the codec checks its exact fitted length
//!    before importing any block. No RAM setting is restored from scalars.
//! 6. **Board.** The home console retains its original identity and layout.
//!    Car Marty adds a model field and has its own board tag with the same
//!    latch layout. No drive chunks or overlay block exist on that board.
//!    The fixed-size positional scratch reserves both scalar positions and
//!    accepts only their inactive values on a car unit.

use sha2::{Digest, Sha256};
use top_core::{Resource, ResourceTable};
use top_i386::Cpu;
use top_marty::MACHINE_TAG;
use top_marty::bus::Bus;
use top_marty::card::CardSlot;
use top_marty::cd::Cd;
use top_marty::dma::Dma;
use top_marty::floppy::Floppy;
use top_marty::fm::{Fm, FmState};
use top_marty::interrupt::Interrupts;
use top_marty::keyboard::{Keyboard, KeyboardPort, Registers};
use top_marty::memory::Latches;
use top_marty::mixer::{Mixer, MixerState};
use top_marty::pad::UnitState;
use top_marty::pcm::PcmState;
use top_marty::rtc::Rtc;
use top_marty::sprite::Sprites;
use top_marty::system::SystemState;
use top_marty::timers::{ChannelTimers, IntervalTimer};
use top_marty::video::access::WriteMask;
use top_marty::video::crtc::{Crtc, Scan};
use top_marty::video::output::Output;
use top_marty::video::planes::Planes;
use top_mb87078::{Mb87078, State as VolumeState};
use top_opn2::{Opn2, Opn2State};
use top_state::file::{
    self, FileMachine, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, xxh64};
use top_time::{MartyTimebase, Time};

use crate::board::Launch;
use crate::disk::DiskScalars;
use crate::machine::Machine;
use crate::step::State as Steps;
use crate::video::{Given, LINES};
use crate::{BEHAVIOUR_EPOCH, CAR_BEHAVIOUR_EPOCH, Enhancements, Model, RamSize};

const BOARD_CHUNK: [u8; 4] = *b"MTBD";
const CAR_CHUNK: [u8; 4] = *b"MTCB";
/// 2: the floppy and the block of its writes.
const POSITIONAL_REVISION: u16 = 2;

/// Keep the original composition bytes for every standard console.
const fn wiring(model: Model, ram: RamSize) -> &'static [u8] {
    if matches!(model, Model::Car) {
        return concat!(
            "FM Towns Car Marty; i386SX 16 MHz, 2 MiB main memory, ",
            "512 KiB video memory, YM3438, RF5C68, two MB87078, CD, IC card slot"
        )
        .as_bytes();
    }
    macro_rules! board {
        ($mib:literal) => {
            concat!(
                "FM Towns Marty; i386SX 16 MHz, ",
                $mib,
                " MiB main memory, 512 KiB video memory, ",
                "YM3438, RF5C68, two MB87078, CD, floppy, IC card slot"
            )
            .as_bytes()
        };
    }
    match ram {
        RamSize::Standard => board!(2),
        RamSize::Expanded => board!(4),
    }
}

const fn epoch(model: Model) -> u16 {
    match model {
        Model::Console => BEHAVIOUR_EPOCH,
        Model::Car => CAR_BEHAVIOUR_EPOCH,
    }
}

/// Images in the manifest: the ROMs of the memory map and the serial ROM.
const IMAGES: usize = 9;

/// The processor is the only master. The order of the devices at one tick is
/// tie revision 1, ADR-0055 section 4.
static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"MRTY i386SX, tie revision 1")
    });

/// Launch inputs a state must agree with.
pub struct Parameters {
    images: [Medium; IMAGES],
    model: Model,
    ram: RamSize,
    pub(crate) power: PowerOn,
    pub(crate) enhancements: Enhancements,
    tables: u64,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(launch: &Launch) -> Self {
        let model = launch.roms.model();
        let mut images = launch.roms.images().chain([&launch.serial_rom[..]]);
        let images = core::array::from_fn(|_| {
            let image = images.next().unwrap_or_default();
            Medium {
                hash: Sha256::digest(image).into(),
                len: image.len() as u64,
            }
        });
        let power = launch.power;
        let enhancements = launch.enhancements;
        let tables = TABLE.fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(wiring(model, launch.ram));
        if model == Model::Car {
            hash.update(model.id().as_bytes());
        }
        if !enhancements.is_stock() {
            hash.update(b"enhancements");
            hash.update(enhancements.identity_bytes());
        }
        hash.update(tables.to_be_bytes());
        hash.update(MartyTimebase::REVISION.to_be_bytes());
        hash.update([power.profile as u8]);
        hash.update(power.seed.to_be_bytes());
        hash.update(epoch(model).to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for Medium { hash: digest, len } in &images {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            images,
            model,
            ram: launch.ram,
            power,
            enhancements,
            tables,
            fingerprint,
        }
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) fn detached(&self) -> Self {
        Self {
            images: self.images.each_ref().map(|image| Medium {
                hash: image.hash,
                len: image.len,
            }),
            ..*self
        }
    }

    /// Passes the launch identity to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let timebase = MartyTimebase::REVISION.to_be_bytes();
        let tables = self.tables.to_be_bytes();
        let enhancements = self.enhancements.identity_bytes();
        let mut fields = [
            IdentityField {
                name: "composition",
                bytes: wiring(self.model, self.ram),
            },
            IdentityField {
                name: "timebase revision",
                bytes: &timebase,
            },
            IdentityField {
                name: "Exact table",
                bytes: &tables,
            },
            IdentityField {
                name: "",
                bytes: &[],
            },
            IdentityField {
                name: "",
                bytes: &[],
            },
        ];
        let mut len = 3;
        if self.model == Model::Car {
            fields[len] = IdentityField {
                name: "board model",
                bytes: self.model.id().as_bytes(),
            };
            len += 1;
        }
        if !self.enhancements.is_stock() {
            fields[len] = IdentityField {
                name: "enhancements",
                bytes: &enhancements,
            };
            len += 1;
        }
        f(&Identity {
            major: 0,
            release: u32::from(epoch(self.model)),
            power: self.power,
            fields: &fields[..len],
            manifest: &self.images,
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    /// Target of the last run.
    #[id(1)]
    reached: u64,
    #[id(2)]
    latches: Latches,
    #[id(3)]
    system: SystemState,
    #[id(4)]
    bus: Bus,
}

#[derive(Clone, Copy, Pod)]
struct TimerScalars {
    #[id(1)]
    channels: ChannelTimers,
    #[id(2)]
    interval: IntervalTimer,
}

#[derive(Clone, Copy, Pod)]
struct VideoScalars {
    #[id(1)]
    crtc: Crtc,
    #[id(2)]
    output: Output,
    #[id(3)]
    planes: Planes,
    #[id(4)]
    mask: WriteMask,
    /// The first place of the running field that is not made.
    #[id(5)]
    line: u32,
    #[id(6)]
    clock: u32,
    #[id(7)]
    given: Given,
}

#[derive(Clone, Copy, Pod)]
struct SoundScalars {
    #[id(1)]
    mixer: MixerState,
    #[id(2)]
    fm: FmState,
}

#[derive(Clone, Copy, Pod)]
struct PadScalars {
    /// The lines that the console drives.
    #[id(1)]
    output: u8,
}

/// Why a state file is refused that was saved with another floppy in the drive.
pub const OTHER_FLOPPY: &str = "Floppy";

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Cpu,
    #[id(3)]
    steps: Steps,
    #[id(4)]
    interrupts: Interrupts,
    #[id(5)]
    timers: TimerScalars,
    #[id(6)]
    dma: Dma,
    #[id(7)]
    video: VideoScalars,
    #[id(8)]
    sprites: Sprites,
    #[id(9)]
    sound: SoundScalars,
    #[id(10)]
    opn2: Opn2State,
    #[id(11)]
    pcm: PcmState,
    #[id(12)]
    volume0: VolumeState,
    #[id(13)]
    volume1: VolumeState,
    #[id(14)]
    cd: Cd,
    #[id(15)]
    floppy: Floppy,
    #[id(16)]
    pads: PadScalars,
    #[id(17)]
    unit1: UnitState,
    #[id(18)]
    unit2: UnitState,
    #[id(19)]
    keyboard_port: Registers,
    #[id(20)]
    keyboard: Option<Keyboard>,
    #[id(21)]
    card: CardSlot,
    #[id(22)]
    rtc: Rtc,
    #[id(23)]
    disk: DiskScalars,
}

macro_rules! instances {
    ($visit:ident, $model:expr) => {
        let board_tag = match $model {
            Model::Console => BOARD_CHUNK,
            Model::Car => CAR_CHUNK,
        };
        $visit!(board, BoardScalars, [0, 0, 0, 0], board_tag, 1_u16);
        $visit!(cpu, Cpu, [1, 0, 0, 0], Cpu::CHUNK, Cpu::VERSION);
        $visit!(steps, Steps, [1, 1, 0, 0], *b"MTST", 1_u16);
        $visit!(interrupts, Interrupts, [2, 0, 0, 0], *b"MTIC", 1_u16);
        $visit!(timers, TimerScalars, [3, 0, 0, 0], *b"MTTM", 1_u16);
        $visit!(dma, Dma, [4, 0, 0, 0], *b"MTDM", 1_u16);
        $visit!(video, VideoScalars, [5, 0, 0, 0], *b"MTVD", 2_u16);
        $visit!(sprites, Sprites, [5, 1, 0, 0], *b"MTSP", 1_u16);
        $visit!(sound, SoundScalars, [6, 0, 0, 0], *b"MTSN", 1_u16);
        $visit!(opn2, Opn2State, [6, 1, 0, 0], Opn2::CHUNK, Opn2::VERSION);
        $visit!(pcm, PcmState, [6, 2, 0, 0], *b"MTPC", 1_u16);
        $visit!(
            volume0,
            VolumeState,
            [6, 3, 0, 0],
            Mb87078::CHUNK,
            Mb87078::VERSION
        );
        $visit!(
            volume1,
            VolumeState,
            [6, 3, 1, 0],
            Mb87078::CHUNK,
            Mb87078::VERSION
        );
        $visit!(cd, Cd, [7, 0, 0, 0], *b"MTCD", 1_u16);
        if $model.has_floppy() {
            $visit!(floppy, Floppy, [8, 0, 0, 0], *b"MTFD", 1_u16);
            $visit!(disk, DiskScalars, [8, 1, 0, 0], *b"MTDK", 1_u16);
        }
        $visit!(pads, PadScalars, [9, 0, 0, 0], *b"MTPO", 1_u16);
        $visit!(unit1, UnitState, [9, 1, 0, 0], *b"MTPU", 1_u16);
        $visit!(unit2, UnitState, [9, 2, 0, 0], *b"MTPU", 1_u16);
        $visit!(keyboard_port, Registers, [10, 0, 0, 0], *b"MTKC", 1_u16);
        $visit!(keyboard, Option<Keyboard>, [10, 1, 0, 0], *b"MTKB", 1_u16);
        $visit!(card, CardSlot, [12, 0, 0, 0], *b"MTCS", 1_u16);
        $visit!(rtc, Rtc, [13, 1, 0, 0], *b"MTRT", 1_u16);
    };
}

fn require(valid: bool) -> Result<(), StateError> {
    valid.then_some(()).ok_or(StateError::InvalidScalar)
}

impl Scalars {
    /// The medium required by a saved drive, or an empty drive.
    #[must_use]
    pub fn floppy_tag(&self) -> Option<[u8; 32]> {
        self.disk.medium()
    }
}

impl BoardScalars {
    /// The last tick that the devices have seen.
    const fn now(&self) -> u64 {
        self.reached.saturating_sub(1)
    }
}

impl VideoScalars {
    fn validate(&self, now: u64) -> Result<(), StateError> {
        self.crtc.validate()?;
        self.output.validate()?;
        self.planes.validate()?;
        self.mask.validate()?;
        require(self.line <= LINES && self.crtc.has_clock(self.clock))?;
        require(self.given.valid(now))
    }
}

impl Machine {
    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: epoch(self.params.model) as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Captures every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let board = &self.board;
        let video = &board.video;
        let mut volumes = [VolumeState::RESET; 2];
        for (state, chip) in volumes.iter_mut().zip(board.mixer.volumes()) {
            chip.save_scalars(state);
        }
        let (registers, keyboard) = board.keyboard.state();
        let [unit1, unit2] = board.pads.units;
        Scalars {
            board: BoardScalars {
                reached: self.reached,
                latches: board.memory.latches,
                system: board.system.state,
                bus: board.bus,
            },
            cpu: *self.steps.processor(),
            steps: self.steps.state(),
            interrupts: board.interrupts,
            timers: TimerScalars {
                channels: board.channels,
                interval: board.interval,
            },
            dma: board.dma,
            video: VideoScalars {
                crtc: video.crtc,
                output: video.output,
                planes: video.planes,
                mask: video.mask,
                line: video.drawn.line,
                clock: video.drawn.clock,
                given: video.given,
            },
            sprites: video.sprites,
            sound: SoundScalars {
                mixer: *board.mixer.state(),
                fm: *board.fm.state(),
            },
            opn2: *board.fm.chip().state(),
            pcm: *board.pcm.state(),
            volume0: volumes[0],
            volume1: volumes[1],
            cd: board.cd,
            floppy: board.floppy().copied().unwrap_or(Floppy::POWER_ON),
            disk: self.disk().map_or(DiskScalars::EMPTY, crate::Disk::scalars),
            pads: PadScalars {
                output: board.pads.output(),
            },
            unit1: unit1.into(),
            unit2: unit2.into(),
            keyboard_port: *registers,
            keyboard: keyboard.copied(),
            card: board.card,
            rtc: board.rtc,
        }
    }

    /// Take the units that check what they take.
    fn restore_checked(&mut self, s: &Scalars) -> Result<(), StateError> {
        let now = s.board.now();
        let board = &mut self.board;
        board
            .mixer
            .restore(&[s.volume0, s.volume1], &s.sound.mixer, now)?;
        board.fm.restore(&s.opn2, &s.sound.fm, now)?;
        board.pcm.restore(&s.pcm, now)?;
        board
            .keyboard
            .restore(&s.keyboard_port, s.keyboard.as_ref(), now)?;
        board.pads.units = [s.unit1.unit(now)?, s.unit2.unit(now)?];
        Ok(())
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = 1;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.steps.restore(s.cpu, s.steps);
        self.reached = s.board.reached;
        let board = &mut self.board;
        board.memory.latches = s.board.latches;
        board.system.state = s.board.system;
        board.bus = s.board.bus;
        board.interrupts = s.interrupts;
        board.channels = s.timers.channels;
        board.interval = s.timers.interval;
        board.dma = s.dma;
        board.video.crtc = s.video.crtc;
        board.video.output = s.video.output;
        board.video.planes = s.video.planes;
        board.video.mask = s.video.mask;
        board.video.sprites = s.sprites;
        board.video.drawn = Scan {
            line: s.video.line,
            clock: s.video.clock,
        };
        board.video.given = s.video.given;
        board.cd = s.cd;
        if let Some(drive) = &mut board.drive {
            drive.controller = s.floppy;
            drive.disk.restore(&s.disk, &drive.controller);
        }
        board.pads.restore(s.pads.output);
        board.card = s.card;
        board.rtc = s.rtc;
        let restored = self.restore_checked(s);
        debug_assert_eq!(restored, Ok(()), "the state was validated");
        self.board.resume(s.board.now());
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        let reached = s.board.reached;
        require(MartyTimebase.is_live(Time::marty(reached)))?;
        let now = s.board.now();
        s.board.latches.validate()?;
        s.board.system.validate()?;
        s.board.bus.validate(now, params.ram)?;
        require(s.cpu.valid())?;
        s.steps.validate::<Cpu>()?;
        require(
            s.steps
                .fits_clock(reached, params.enhancements.cpu_clock.period()),
        )?;
        require(s.interrupts.valid())?;
        s.timers.channels.validate(now)?;
        s.timers.interval.validate(now)?;
        require(s.dma.valid())?;
        s.video.validate(now)?;
        s.sprites
            .validate_with_limit(now, params.enhancements.sprite_limit_off)?;
        Mixer::validate(&[s.volume0, s.volume1], &s.sound.mixer, now)?;
        Fm::validate(&s.opn2, &s.sound.fm, now)?;
        s.pcm.validate(now)?;
        s.cd.validate(now)?;
        // The mixer has the levels of every source until now.
        require(s.cd.heard() == now)?;
        if params.model.has_floppy() {
            s.floppy.validate(now)?;
            s.disk.validate()?;
        } else {
            require(s.floppy == Floppy::POWER_ON && s.disk == DiskScalars::EMPTY)?;
            require(s.dma.peek(0x00ab) & 0x10 == 0)?;
            require(s.interrupts.controllers()[0].levels & 0x40 == 0)?;
        }
        s.unit1.unit(now)?;
        s.unit2.unit(now)?;
        KeyboardPort::from_state(&s.keyboard_port, s.keyboard.as_ref(), now)?;
        s.card.validate()?;
        s.rtc.validate(now)
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        require(cut == Time::marty(s.board.reached))
    }

    fn validate_attachments(&self, s: &Scalars) -> Result<(), StateError> {
        let Some(disk) = self.disk() else {
            return require(s.floppy == Floppy::POWER_ON && s.disk == DiskScalars::EMPTY);
        };
        if disk.fits(&s.floppy, &s.disk) {
            return Ok(());
        }
        // This check precedes file admission. A drive that needs a different
        // medium must still report which one, including an empty drive.
        disk.check_tag(&s.disk)?;
        Err(StateError::InvalidScalar)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.board.memory.volatile().into_iter().for_each(&mut f);
        f(self.steps.record());
        f(&self.board.video.vram);
        f(self.board.pcm.wave());
        if let Some(disk) = self.disk() {
            f(disk.place.block());
        }
        let kept = self.board.memory.battery_backed();
        kept.into_iter().for_each(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        let volatile = self.board.memory.volatile_mut();
        volatile.into_iter().for_each(&mut f);
        f(self.steps.record_mut());
        f(&mut self.board.video.vram);
        f(self.board.pcm.wave_mut());
        if let Some(drive) = &mut self.board.drive {
            f(drive.disk.place.block_mut());
        }
        let kept = self.board.memory.battery_backed_mut();
        kept.into_iter().for_each(f);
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
        instances!(describe, Model::Console);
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
        instances!(hash, Model::Console);
    }
}

impl Scalars {
    fn visit_board<V: Visitor>(
        &mut self,
        model: Model,
        visitor: &mut V,
    ) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut self.$field,
                )?;
            };
        }
        instances!(visit, model);
        Ok(())
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        s.visit_board(Model::Console, visitor)
    }

    fn visit_configured<V: Visitor>(
        &self,
        s: &mut Scalars,
        visitor: &mut V,
    ) -> Result<(), file::Error> {
        s.visit_board(self.model(), visitor)
    }

    fn admits_file(&self, s: &Scalars) -> Result<(), StateError> {
        self.disk().map_or_else(
            || require(s.disk == DiskScalars::EMPTY),
            |disk| disk.check_tag(&s.disk),
        )
    }
}

#[cfg(test)]
mod tests;
