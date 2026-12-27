// SPDX-License-Identifier: MPL-2.0
//! Saved state: one scalar instance per unit on the paths of ADR-0054 §3.
//! The processor's goes between the board's and the on-chip devices'.

use top_bus::{CycleKind, RecordPhase, SampleAt, Size, Transaction};
use top_cdi::{
    board::ADDRESS_MASK,
    dvc,
    slave::{POINTER_MAX_X, POINTER_MAX_Y},
};
use top_cdic::Cdic;
use top_m48t08::M48t08;
use top_m68000::{Scalars as CpuScalars, Scc68070Scalars};
use top_mcd212::{Mcd212, Mcd212State};
use top_scc68070::{
    Peripherals,
    interrupts::{Origin, Pin},
    map,
};
use top_state::{
    MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Schema, Visitor},
    scalar_hash,
};
use top_time::{CdiTimebase, DomainId, Time};

use crate::{
    MACHINE_TAG,
    board::{
        self, BOARD_PATH, Board, Config, POLL_PERIOD, Pointer, SLAVE_PERIOD, SlaveUnit, Target,
        Wires,
    },
    cartridge::DVC_PATH,
    drive::Tray,
    machine::{Machine, POSITIONAL_REVISION, Parameters, Processor, REGISTERS, processor},
    sound::{AUDIO_PATH, SoundState},
};

const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const ON_CHIP_PATH: [u8; 4] = [1, 1, 0, 0];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const DISC_PATH: [u8; 4] = [3, 0, 0, 0];
const DRIVE_PATH: [u8; 4] = [3, 1, 0, 0];
const SLAVE_PATH: [u8; 4] = [4, 0, 0, 0];
const POINTER_PATHS: [[u8; 4]; 2] = [[4, 1, 0, 0], [4, 2, 0, 0]];
const BATTERY_PATH: [u8; 4] = [5, 0, 0, 0];

/// Every scalar of the board, one instance per unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct BoardScalars {
    #[id(1)]
    pub(crate) wires: Wires,
    #[id(2)]
    on_chip: Peripherals,
    #[id(3)]
    video: Mcd212State,
    #[id(4)]
    disc: top_cdic::State,
    #[id(5)]
    slave: SlaveUnit,
    #[id(6)]
    pointer_one: Pointer,
    #[id(7)]
    pointer_two: Pointer,
    #[id(8)]
    battery: top_m48t08::State,
    #[id(9)]
    pub(crate) audio: SoundState,
    #[id(10)]
    pub(crate) drive: Tray,
    #[id(11)]
    pub(crate) cartridge: dvc::State,
}

macro_rules! instances {
    ($visit:ident $(, $processor:expr)?) => {
        $visit!(wires, BOARD_PATH, *b"CIBD", 4);
        $($processor;)?
        $visit!(on_chip, ON_CHIP_PATH, *b"CICH", 1);
        $visit!(video, VIDEO_PATH, Mcd212::CHUNK, Mcd212::VERSION);
        $visit!(disc, DISC_PATH, Cdic::CHUNK, Cdic::VERSION);
        $visit!(drive, DRIVE_PATH, *b"CIDR", 1);
        $visit!(slave, SLAVE_PATH, *b"CISL", 1);
        $visit!(pointer_one, POINTER_PATHS[0], *b"CIPT", 1);
        $visit!(pointer_two, POINTER_PATHS[1], *b"CIPT", 1);
        $visit!(battery, BATTERY_PATH, M48t08::CHUNK, M48t08::VERSION);
        $visit!(cartridge, DVC_PATH, *b"CIDV", 3);
        $visit!(audio, AUDIO_PATH, *b"CIAU", 2);
    };
}

/// Periods that are over before an exclusive cut.
const fn passed(cut: u64, period: u64) -> u64 {
    cut.saturating_sub(1) / period
}

/// Whether a granted cycle agrees with itself: who answers belongs to the
/// address, and the length to the charge. It does not ask whether the MMU, the
/// overlay and the video timing of the grant would have given this cycle.
fn granted_valid(
    record: &Transaction,
    physical: u32,
    clock: u64,
    cut: u64,
    cartridge: &dvc::State,
) -> bool {
    let req = record.req();
    let timing = record.timing();
    let Some(target) = Target::from_id(record.target()) else {
        return false;
    };
    let answers = match target {
        Target::ResetPin => req.kind == CycleKind::Pin && physical == 0,
        Target::Acknowledge => req.kind == CycleKind::Iack && physical == req.addr,
        _ if matches!(req.kind, CycleKind::Pin | CycleKind::Iack) => false,
        Target::OnChip => map::is_on_chip(req.addr, req.fc & 4 != 0) && physical == req.addr,
        Target::Refused => physical == req.addr & ADDRESS_MASK,
        external => Target::of_external(physical, cartridge) == external,
    };
    // Only an address that nobody answers can hold the bus for ever.
    let length = match timing.end {
        Some(end) => end - timing.grant == u64::from(record.charged()) * clock,
        None => target == Target::Nobody && record.charged() == 1,
    };
    answers
        && length
        && timing.effect == timing.end
        && timing.sample == SampleAt::None
        && timing.grant < cut
        && timing.grant % clock == 0
        && req.size != Size::Long
}

fn wires_valid(grid: CdiTimebase, wires: &Wires, cut: u64, cartridge: &dvc::State) -> bool {
    let clock = grid.processor_clock();
    let at = &wires.at;
    // The CDIC and cartridge see reset immediately. The processor sees
    // it on its next edge. The cut is live, so alignment has room.
    let Some(elapsed) = cut.checked_sub(at.sector_origin) else {
        return false;
    };
    let reset = &wires.reset;
    let origin = (reset.edge_id != 0 || at.sector_origin == 0)
        && reset.since == at.sector_origin.next_multiple_of(clock)
        && (!cartridge.installed || cartridge.clock_origin == at.sector_origin);
    // The grids run by themselves; the other devices may lag behind.
    let positions = origin
        && at.timer == passed(cut, grid.timer_tick())
        && at.sector == passed(elapsed, CdiTimebase::DISC_SECTOR)
        && at.poll == passed(cut, POLL_PERIOD)
        && at.second == passed(cut, CdiTimebase::TICKS_PER_SECOND)
        && at.video <= passed(cut, grid.video_crystal())
        // The number has room to grow.
        && at.field <= u64::MAX / 2
        && at.serial <= passed(cut, clock)
        && at.slave <= passed(cut, SLAVE_PERIOD);
    let record = &wires.transaction;
    let due = |end: Option<u64>| end.is_none_or(|end| end >= cut && end % clock == 0);
    let cycle = record.is_valid()
        && match record.phase() {
            RecordPhase::Idle => true,
            // Reset cancels DMA immediately. The processor abandons its
            // posted request when it samples reset on the next clock.
            RecordPhase::Posted => {
                wires.dma_cycle.is_some() || (reset.level != 0 && reset.since >= cut)
            }
            RecordPhase::Granted => {
                granted_valid(record, wires.physical, clock, cut, cartridge)
                    && due(record.pending_effect())
                    && wires.dma_cycle.is_none()
                    && !wires.locked
            }
            // The processor takes a result on the tick it appears.
            RecordPhase::Effected => false,
        };
    let release = match wires.release {
        Some(release) => {
            reset.level == 1 && reset.released.is_none() && release >= cut && due(Some(release))
        }
        None => reset.level == 0,
    };
    positions
        && cycle
        && release
        && wires.ipl.level <= 7
        && wires.ipl.since <= cut
        && wires.dma_cycle.is_none_or(|cycle| due(cycle.end))
}

/// A pending CDIC request can precede channel start. Once granted,
/// the channel must still own the bus and point at the same kind of target.
fn dma_valid(s: &BoardScalars) -> bool {
    let wires = &s.wires;
    let channel = &s.on_chip.dma[0];
    let Some(address) = wires.dma_request else {
        return wires.dma_cycle.is_none() && !wires.dma_yields;
    };
    if address > top_cdic::ADDRESS_MASK || (!channel.active() && address & 1 != 0) {
        return false;
    }
    if wires.dma_yields && !(channel.active() && channel.cycle_steal()) {
        return false;
    }
    let Some(cycle) = wires.dma_cycle else {
        return true;
    };
    let target = Target::of_external(channel.memory_address(), &s.cartridge);
    channel.active()
        && !wires.locked
        && cycle.fault == (target == Target::Nobody)
        && (cycle.fault || cycle.end.is_some())
}

impl Board {
    #[must_use]
    pub fn scalars(&self) -> BoardScalars {
        let mut battery = top_m48t08::State::NEW;
        self.battery.save_scalars(&mut battery);
        let mut disc = top_cdic::State::RESET;
        self.cdic.save_scalars(&mut disc);
        let [pointer_one, pointer_two] = self.pointers;
        BoardScalars {
            wires: self.wires,
            on_chip: self.chip,
            video: *self.video.state(),
            disc,
            slave: self.slave,
            pointer_one,
            pointer_two,
            battery,
            audio: self.sound.state,
            drive: self.drive.tray,
            cartridge: self.cartridge_state(),
        }
    }

    /// Takes scalars that [`Self::validate_cut`] accepted.
    pub fn load_scalars(&mut self, s: &BoardScalars) {
        self.wires = s.wires;
        self.chip = s.on_chip;
        self.video.load_scalars(&s.video);
        self.cdic.load_scalars(&s.disc);
        self.slave = s.slave;
        self.pointers = [s.pointer_one, s.pointer_two];
        self.battery.load_scalars(&s.battery);
        self.sound.state = s.audio;
        self.drive.tray = s.drive;
        if let Some(dvc) = &mut self.cartridge {
            dvc.state = s.cartridge;
        }
    }

    /// Whether a board can hold these scalars at some cut.
    ///
    /// # Errors
    ///
    /// Refuses values that no unit of the board reaches.
    pub fn validate(s: &BoardScalars) -> Result<(), StateError> {
        Mcd212::validate(&s.video, &())?;
        Cdic::validate(&s.disc, &())?;
        M48t08::validate(&s.battery, &())?;
        let (x, y) = s.slave.messages.pointer();
        let idle = |pointer: &Pointer| pointer.connected || *pointer == Pointer::UNPLUGGED;
        // Either owner is possible with both requests high. A settled
        // owner must survive another sample of the same two lines.
        let mut owner = s.wires.in4;
        let active = owner.update(s.disc.interrupt(), s.cartridge.interrupt());
        let pin = s.on_chip.acknowledge_origin(4) == Some(Origin::Pin(Pin::In4));
        if x <= POINTER_MAX_X
            && y <= POINTER_MAX_Y
            && idle(&s.pointer_one)
            && idle(&s.pointer_two)
            && s.cartridge.is_valid()
            && dma_valid(s)
            && owner == s.wires.in4
            && active == pin
            && s.wires.ipl.level == s.on_chip.interrupt_request().map_or(0, |(level, _)| level)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Whether a board of this configuration can hold these scalars at an
    /// exclusive cut.
    ///
    /// # Errors
    ///
    /// Refuses values that no run of the board reaches.
    pub fn validate_cut(config: Config, s: &BoardScalars, cut: Time) -> Result<(), StateError> {
        Self::validate(s)?;
        let grid = CdiTimebase::new(config.standard);
        if cut.domain != DomainId::Cdi || !grid.is_live(cut) {
            return Err(StateError::InvalidScalar);
        }
        // An event before the cut would never come.
        let at = &s.wires.at;
        let mut video = Mcd212::new();
        video.load_scalars(&s.video);
        let valid = wires_valid(grid, &s.wires, cut.edge, &s.cartridge)
            && s.cartridge.valid_at(cut.edge)
            && s.audio.is_valid(cut.edge)
            && board::next_line(grid, &video, at.video) >= cut.edge
            && board::next_serial(grid, &s.on_chip, at.serial).is_none_or(|at| at >= cut.edge)
            && board::next_answer(&s.slave.messages, at.slave).is_none_or(|at| at >= cut.edge);
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// The memories, in the order of their identities.
    pub fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.dram.iter().for_each(&mut f);
        if let Some(dvc) = &self.cartridge {
            dvc.blocks(&mut f);
        }
        f(&self.sound.samples);
        self.cdic.blocks(&mut f);
        self.battery.blocks(&mut f);
    }

    pub fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.dram.iter_mut().for_each(&mut f);
        if let Some(dvc) = &mut self.cartridge {
            dvc.blocks_mut(&mut f);
        }
        f(&mut self.sound.samples);
        self.cdic.blocks_mut(&mut f);
        self.battery.blocks_mut(&mut f);
    }
}

/// Every scalar of a machine.
#[derive(Clone, Copy, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    pub board: BoardScalars,
    #[id(2)]
    pub processor: Scc68070Scalars,
}

impl Machine {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut processor = Processor::scalar_seed(REGISTERS, 0).into();
        self.cpu.save_scalars(&mut processor);
        Scalars {
            board: self.board.scalars(),
            processor,
        }
    }
}

/// Whether the processor and the board agree about the bus and the reset.
/// The scalars of each are valid by themselves.
fn processor_valid(s: &Scalars, config: Config, cut: u64) -> Result<bool, StateError> {
    let Wires {
        transaction,
        reset,
        locked,
        ..
    } = &s.board.wires;
    // It takes an edge of the reset line on the tick of the edge.
    let to_come = u64::from(reset.level != 0 && reset.since >= cut);
    let Some(taken) = reset.edge_id.checked_sub(to_come) else {
        return Ok(false);
    };
    let cpu = CpuScalars::from(s.processor);
    let next = Processor::validate_transaction(&cpu, processor(config), transaction, taken)?;
    // With a cycle on the bus, the record says when it goes on. Without one,
    // a step before the cut would never come, unless it sleeps.
    let late = transaction.phase() == RecordPhase::Idle && cpu.is_running() && next < cut;
    // The board locks the bus from the end of the read to the start of the
    // write, the processor from the start of the read.
    let holds =
        Processor::holds_bus_lock(&cpu, transaction) && transaction.phase() != RecordPhase::Granted;
    Ok(!late && holds == *locked)
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = *b"CIBD";
    const VERSION: u16 = 4;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Self::Scalars) {
        self.board.load_scalars(&s.board);
        self.cpu.load_scalars(&s.processor);
    }

    fn validate(s: &Self::Scalars, params: &Parameters) -> Result<(), StateError> {
        Board::validate(&s.board)?;
        if !s.board.drive.is_valid(params.discs) || s.board.cartridge.installed != params.cartridge
        {
            return Err(StateError::InvalidScalar);
        }
        Processor::validate(&s.processor, &processor(params.config))
    }

    fn validate_cut(s: &Self::Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        Board::validate_cut(params.config, &s.board, cut)?;
        if processor_valid(s, params.config, cut.edge)? {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        self.board.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.board.blocks_mut(f);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        fn describe<T: Pod, W: Put>(_: fn(&BoardScalars) -> &T, w: &mut W) {
            T::describe(w);
        }
        macro_rules! describe {
            ($field:ident, $path:expr, $tag:expr, $version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                u16::put(&$version, w);
                describe(|s| &s.$field, w);
            };
        }
        instances!(
            describe,
            top_state::describe_instance::<Processor, W>(CPU_PATH, w)
        );
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, scalar_hash($path, $tag, &s.board.$field));
            };
        }
        instances!(
            hash,
            f(
                CPU_PATH,
                Processor::CHUNK,
                scalar_hash(CPU_PATH, Processor::CHUNK, &s.processor)
            )
        );
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
            ($field:ident, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.board.$field,
                )?;
            };
        }
        instances!(visit, s.processor.visit_file(CPU_PATH, visitor)?);
        Ok(())
    }
}
