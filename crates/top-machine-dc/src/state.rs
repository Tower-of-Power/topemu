// SPDX-License-Identifier: MPL-2.0
//! Saved states: the identity of a launch, the saved form of every unit on
//! the paths of ADR-0060 §3, and the checks before a state is loaded.

use alloc::sync::Arc;
use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_aica::clock::Clock;
use top_arm::armv3::Arm60State;
use top_core::{Resource, ResourceTable};
use top_dc::ConsoleProfile;
use top_dc::board::{Board, DriveUnit};
use top_dc::flash::Flash;
use top_dc::sound::{Sound, SoundState};
use top_disc::{CdMedia, DiscSet, DiscType};
use top_gdrom::{DriveState, GdRom, Identity as DriveIdentity};
use top_holly::bus_dma::BusDma;
use top_holly::control::Control;
use top_holly::core_regs::CoreRegs;
use top_holly::maple::MapleHost;
use top_holly::render::RenderControl;
use top_holly::sb::Interrupts;
use top_holly::spg::Spg;
use top_holly::ta_bin::TileAccelerator;
use top_holly::ta_dma::TaDma;
use top_holly::yuv::YuvConverter;
use top_maple::{Controller, Vmu, VmuState};
use top_sh7750::Sh7750;
use top_state::file::{
    self, FileMachine, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
};
use top_state::{MachineIdentity, MemBlock, Pod, Put, StateError, Stateful, xxh64};
use top_time::{DcTimebase, Time};

use crate::console::{PORTS, SOCKETS};
use crate::disc::Disc;
use crate::machine::Machine;
use crate::output::{Beam, Sound as Output};
use crate::schedule::{self, CORE, Schedule};
use crate::{BEHAVIOUR_EPOCH, MACHINE_TAG, TIE_REVISION};

const BOARD_CHUNK: [u8; 4] = *b"DCBD";
const BOARD_VERSION: u16 = 2;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Dreamcast; 16 MiB main RAM, 8 MiB texture RAM, 2 MiB sound RAM, 128 KiB flash ROM, 2 MiB boot ROM, GD-ROM drive, controllers in four ports with two expansion sockets each";
/// More core clocks than any step takes.
const LONGEST_STEP: u64 = 0x1_0000;

pub(crate) static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"DCST SH7750, tie revision 1")
    });

/// Launch inputs that a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    profile: ConsoleProfile,
    power: PowerOn,
    /// The boot ROM, then the discs in the order of the set.
    media: Arc<[Medium]>,
    fingerprint: [u8; 16],
}

impl Parameters {
    pub(crate) fn new(
        profile: ConsoleProfile,
        boot: &[u8],
        discs: &DiscSet,
        power: PowerOn,
    ) -> Self {
        let mut media = Vec::from([Medium {
            hash: Sha256::digest(boot).into(),
            len: boot.len() as u64,
        }]);
        media.extend(discs.discs().iter().map(disc_medium));
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(profile.code());
        hash.update(TABLE.fingerprint().to_be_bytes());
        hash.update(DcTimebase::REVISION.to_be_bytes());
        hash.update(TIE_REVISION.to_be_bytes());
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
            profile,
            power,
            media: media.into(),
            fingerprint,
        }
    }

    pub(crate) const fn power(&self) -> PowerOn {
        self.power
    }

    /// Discs in the set of this launch.
    fn discs(&self) -> usize {
        self.media.len() - 1
    }

    /// Passes the identity of the launch to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: self.power,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "model",
                    bytes: &self.profile.code(),
                },
                IdentityField {
                    name: "timebase and tie revision",
                    bytes: &[DcTimebase::REVISION, TIE_REVISION]
                        .map(u16::to_be_bytes)
                        .concat(),
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &TABLE.fingerprint().to_be_bytes(),
                },
            ],
            manifest: &self.media,
        })
    }
}

/// What the machine sees of a disc: its sectors, what its lead-in says and
/// where its tracks and areas are.
fn disc_medium(disc: &CdMedia) -> Medium {
    let mut hash = Sha256::new();
    hash.update(b"Dreamcast disc");
    hash.update(disc.media_digest());
    let kind = disc.lead_in().disc_type.map(DiscType::to_byte);
    hash.update([u8::from(kind.is_some()), kind.unwrap_or(0)]);
    hash.update((disc.tracks().len() as u64).to_be_bytes());
    for (index, track) in disc.tracks().iter().enumerate() {
        hash.update(track.start.to_be_bytes());
        hash.update(track.index_one.to_be_bytes());
        let control = disc.control(index);
        hash.update([
            u8::from(track.data),
            u8::from(control.is_some()),
            control.unwrap_or(0),
        ]);
    }
    if let Some(layout) = disc.layout() {
        hash.update(layout.identity_bytes());
    }
    Medium {
        hash: hash.finalize().into(),
        len: u64::from(disc.lead_out()),
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    model: [u8; 4],
    /// When the next part of the processor starts, at or after the cut.
    #[id(2)]
    next: u64,
    /// When the present step started.
    #[id(3)]
    step: u64,
    #[id(4)]
    schedule: Schedule,
    /// The published cut of the machine.
    #[id(5)]
    cut: u64,
}

#[derive(Clone, Copy, Pod)]
struct HollyScalars {
    #[id(1)]
    core: CoreRegs,
    #[id(2)]
    interrupts: Interrupts,
    #[id(3)]
    control: Control,
    #[id(4)]
    raster: Spg,
    #[id(5)]
    accelerator: TileAccelerator,
    #[id(6)]
    yuv: YuvConverter,
    #[id(7)]
    accelerator_dma: TaDma,
    #[id(8)]
    bus_dma: BusDma,
    #[id(9)]
    maple: MapleHost,
    /// The piece of a unit that the drive channel holds.
    #[id(10)]
    drive_unit: DriveUnit,
}

#[derive(Clone, Copy, Pod)]
struct SoundScalars {
    #[id(1)]
    chip: SoundState,
    #[id(2)]
    clock: Clock,
}

/// A docked Visual Memory Unit and its ADR-0070 T2 unit tag.
#[derive(Clone, Copy, Default, Pod)]
struct VmuScalars {
    #[id(1)]
    vmu: VmuState,
    /// Its unit tag, zeros for a VMU that the host did not name (ADR-0070 T2).
    #[id(2)]
    unit: [u8; 32],
}

/// Why a state file is refused that was saved with other VMUs in the sockets.
pub const OTHER_VMU: &str = "Visual Memory Unit";

impl Scalars {
    /// The ADR-0070 T2 unit tag of each expansion socket across all four ports.
    #[must_use]
    pub fn vmus(&self) -> [[Option<[u8; 32]>; SOCKETS]; PORTS] {
        vmu_states(self).map(|port| port.map(|slot| slot.map(|slot| slot.unit)))
    }
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    processor: Sh7750,
    #[id(3)]
    holly: HollyScalars,
    #[id(4)]
    render: RenderControl,
    #[id(5)]
    sound: SoundScalars,
    #[id(6)]
    arm: Arm60State,
    #[id(7)]
    drive: DriveState,
    #[id(8)]
    port_1: Option<Controller>,
    #[id(9)]
    port_2: Option<Controller>,
    #[id(10)]
    port_3: Option<Controller>,
    #[id(11)]
    port_4: Option<Controller>,
    #[id(12)]
    flash: Flash,
    #[id(13)]
    beam: Beam,
    #[id(14)]
    output: Output,
    #[id(15)]
    disc: Disc,
    #[id(16)]
    vmu_1_1: Option<VmuScalars>,
    #[id(17)]
    vmu_1_2: Option<VmuScalars>,
    #[id(18)]
    vmu_2_1: Option<VmuScalars>,
    #[id(19)]
    vmu_2_2: Option<VmuScalars>,
    #[id(20)]
    vmu_3_1: Option<VmuScalars>,
    #[id(21)]
    vmu_3_2: Option<VmuScalars>,
    #[id(22)]
    vmu_4_1: Option<VmuScalars>,
    #[id(23)]
    vmu_4_2: Option<VmuScalars>,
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
        $visit!(processor, Sh7750, [1, 0, 0, 0], *b"DCSH", 1_u16);
        $visit!(holly, HollyScalars, [2, 0, 0, 0], *b"DCHO", 1_u16);
        $visit!(render, RenderControl, [2, 1, 0, 0], *b"DCRE", 1_u16);
        $visit!(beam, Beam, [2, 2, 0, 0], *b"DCBM", 1_u16);
        $visit!(sound, SoundScalars, [3, 0, 0, 0], *b"DCAI", 2_u16);
        // The chunk of the processor crate, in `schemas/shared.lock`.
        $visit!(arm, Arm60State, [3, 1, 0, 0], *b"AR60", 1_u16);
        $visit!(drive, DriveState, [4, 0, 0, 0], *b"DCGD", 1_u16);
        $visit!(disc, Disc, [4, 1, 0, 0], *b"DCDK", 1_u16);
        $visit!(port_1, Option<Controller>, [5, 1, 0, 0], *b"DCCT", 1_u16);
        $visit!(vmu_1_1, Option<VmuScalars>, [5, 1, 1, 0], *b"DCVM", 1_u16);
        $visit!(vmu_1_2, Option<VmuScalars>, [5, 1, 2, 0], *b"DCVM", 1_u16);
        $visit!(port_2, Option<Controller>, [5, 2, 0, 0], *b"DCCT", 1_u16);
        $visit!(vmu_2_1, Option<VmuScalars>, [5, 2, 1, 0], *b"DCVM", 1_u16);
        $visit!(vmu_2_2, Option<VmuScalars>, [5, 2, 2, 0], *b"DCVM", 1_u16);
        $visit!(port_3, Option<Controller>, [5, 3, 0, 0], *b"DCCT", 1_u16);
        $visit!(vmu_3_1, Option<VmuScalars>, [5, 3, 1, 0], *b"DCVM", 1_u16);
        $visit!(vmu_3_2, Option<VmuScalars>, [5, 3, 2, 0], *b"DCVM", 1_u16);
        $visit!(port_4, Option<Controller>, [5, 4, 0, 0], *b"DCCT", 1_u16);
        $visit!(vmu_4_1, Option<VmuScalars>, [5, 4, 1, 0], *b"DCVM", 1_u16);
        $visit!(vmu_4_2, Option<VmuScalars>, [5, 4, 2, 0], *b"DCVM", 1_u16);
        $visit!(flash, Flash, [6, 0, 0, 0], *b"DCFL", 1_u16);
        $visit!(output, Output, [9, 0, 0, 0], *b"DCAU", 1_u16);
    };
}

impl Machine {
    /// What a saved state must agree with.
    #[must_use]
    pub const fn params(&self) -> &Parameters {
        &self.params
    }

    /// The static table of this machine.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }

    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: u32::from(BEHAVIOUR_EPOCH),
            tables: TABLE.fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Captures every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let console = &self.console;
        let board = &console.board;
        let (chip, arm) = board.sound.state();
        let [port_1, port_2, port_3, port_4] = console.ports;
        let vmu = |port: usize, socket: usize| {
            console.vmus[port][socket].as_ref().map(|unit| VmuScalars {
                vmu: *unit.state(),
                unit: console.vmu_units[port][socket],
            })
        };
        Scalars {
            board: BoardScalars {
                model: self.params.profile.code(),
                next: self.next,
                step: self.step,
                schedule: console.schedule,
                cut: self.cut,
            },
            processor: self.chip,
            holly: HollyScalars {
                core: board.core,
                interrupts: board.irq,
                control: board.control,
                raster: board.spg,
                accelerator: board.ta,
                yuv: board.yuv,
                accelerator_dma: board.ta_dma,
                bus_dma: board.bus_dma,
                maple: board.maple,
                drive_unit: board.drive_unit,
            },
            render: board.render,
            sound: SoundScalars {
                chip,
                clock: board.clock,
            },
            arm,
            drive: *board.drive.state(),
            port_1,
            port_2,
            port_3,
            port_4,
            flash: board.flash,
            beam: console.beam,
            output: console.sound,
            disc: console.disc,
            vmu_1_1: vmu(0, 0),
            vmu_1_2: vmu(0, 1),
            vmu_2_1: vmu(1, 0),
            vmu_2_2: vmu(1, 1),
            vmu_3_1: vmu(2, 0),
            vmu_3_2: vmu(2, 1),
            vmu_4_1: vmu(3, 0),
            vmu_4_2: vmu(3, 1),
        }
    }
}

fn vmu_states(s: &Scalars) -> [[Option<VmuScalars>; SOCKETS]; PORTS] {
    [
        [s.vmu_1_1, s.vmu_1_2],
        [s.vmu_2_1, s.vmu_2_2],
        [s.vmu_3_1, s.vmu_3_2],
        [s.vmu_4_1, s.vmu_4_2],
    ]
}

/// The board of a state, when its chips can be in it.
fn board_of(s: &Scalars) -> Result<Board, StateError> {
    let mut drive = GdRom::new(DriveIdentity::RETAIL, None);
    drive.restore(&s.drive)?;
    let mut sound = Sound::RESET;
    sound.restore(&s.sound.chip, &s.arm)?;
    let holly = &s.holly;
    let now = schedule::nanoseconds(s.board.next);
    if !(holly.accelerator.is_valid()
        && holly.bus_dma.is_valid()
        && s.flash.is_valid(now)
        && s.processor.is_valid())
    {
        return Err(StateError::InvalidScalar);
    }
    let mut board = Board::power_on(drive);
    // The next access or event sets it again.
    board.now = now;
    board.core = holly.core;
    board.irq = holly.interrupts;
    board.control = holly.control;
    board.spg = holly.raster;
    board.render = s.render;
    board.ta = holly.accelerator;
    board.yuv = holly.yuv;
    board.ta_dma = holly.accelerator_dma;
    board.bus_dma = holly.bus_dma;
    board.maple = holly.maple;
    board.sound = sound;
    board.clock = s.sound.clock;
    board.flash = s.flash;
    board.drive_unit = holly.drive_unit;
    Ok(board)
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
        let Ok(mut board) = board_of(s) else {
            unreachable!("the kernel validates a state before it loads it");
        };
        self.chip = s.processor;
        self.next = s.board.next;
        self.step = s.board.step;
        self.cut = s.board.cut;
        let saved_vmus = vmu_states(s);
        let console = &mut self.console;
        // A fault can replay the pass more than once. Keep the requested
        // capacities, discard every record from the abandoned attempt.
        board.traffic = core::mem::take(&mut console.board.traffic);
        board.traffic.clear();
        console.board = board;
        console.schedule = s.board.schedule;
        console.wait = console.board.drive.wait();
        console.motion = console.board.drive.motion();
        console.ports = [s.port_1, s.port_2, s.port_3, s.port_4];
        for ((dst_port, dst_units), src_port) in console
            .vmus
            .iter_mut()
            .zip(&mut console.vmu_units)
            .zip(saved_vmus)
        {
            for ((dst, dst_unit), src) in dst_port.iter_mut().zip(dst_units).zip(src_port) {
                if let Some(slot) = src {
                    let Ok(unit) = Vmu::from_state(&slot.vmu) else {
                        unreachable!("the kernel validates a state before it loads it");
                    };
                    *dst = Some(unit);
                    *dst_unit = slot.unit;
                } else {
                    *dst = None;
                    *dst_unit = [0; 32];
                }
            }
        }
        console.now = s.board.next;
        console.touched = false;
        console.beam = s.beam;
        console.sound = s.output;
        console.disc = s.disc;
        console.pending.clear();
        console.aux_audio.clear();
        console.aux_collect = false;
        self.due = console.due(&self.chip);
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        board_of(s)?;
        let BoardScalars {
            model,
            next,
            step,
            cut,
            ..
        } = s.board;
        let vmus_valid = vmu_states(s)
            .into_iter()
            .flatten()
            .flatten()
            .all(|slot| slot.vmu.is_valid_at(cut));
        let ahead = next.checked_sub(cut);
        if model == params.profile.code()
            && cut % CORE == 0
            && next % CORE == 0
            && step % CORE == 0
            && step <= cut
            && ahead.is_some_and(|ticks| ticks < LONGEST_STEP * CORE)
            && s.disc.is_valid(params.discs())
            && vmus_valid
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        if DcTimebase.is_live(cut)
            && s.board.cut == cut.edge
            && s.board.schedule.is_valid(cut.edge)
            && s.beam.is_valid(s.board.schedule.raster)
            && s.output.is_valid(cut.edge)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        let memory = &self.console.memory;
        f(&memory.main);
        f(&memory.texture);
        f(&memory.sound);
        for port in &memory.vmu_flash {
            for block in port {
                f(block);
            }
        }
        f(&memory.flash);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        let memory = &mut self.console.memory;
        f(&mut memory.main);
        f(&mut memory.texture);
        f(&mut memory.sound);
        for port in &mut memory.vmu_flash {
            for block in port {
                f(block);
            }
        }
        f(&mut memory.flash);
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
        if s.vmus() == self.scalars().vmus() {
            Ok(())
        } else {
            Err(StateError::IncompatibleOption(OTHER_VMU))
        }
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
