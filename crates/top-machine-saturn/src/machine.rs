// SPDX-License-Identifier: MPL-2.0
//! The step loop: who runs next, who has the bus, and what happens between two
//! steps (ADR-0056 §4). Also the horizon of time (§2) and the saved form of the
//! whole machine.
//!
//! # Rules
//!
//! 1. **A step** is one stop point of `top-sh7604`, one bus access of a DMA
//!    controller, one unit of an SCU transfer, or the device events up to the
//!    position of the owner that is next. A stop point is a part of an
//!    instruction, so this is finer than the whole instruction of ADR-0056. An
//!    access of one processor is therefore seen by the other in its place.
//! 2. **Who is next.** The owner with the lowest position. For an owner that
//!    waits for the bus, that is where its access would start. On a tie the
//!    order is [`Rank`].
//! 3. **An access** starts when it is asked for and the bus is free. The devices
//!    run to that instant first. If an SCU transfer or a DMA controller that
//!    keeps the bus could start no later, or if an event asks for an
//!    [`Action`], the access is refused: nothing has happened, and the
//!    processor asks again when it is next. The write half of a `TAS` is only
//!    refused for an action.
//! 4. **Actions** of the SMPC take effect at the end of a step.
//! 5. **A slave that is switched on** starts at the clock that the master has
//!    reached, or at the end of the SMPC command if that is later, never at the
//!    count at which it was switched off. It is held from power-on.
//! 6. **The horizon.** [`Machine::step`] first looks at the latest instant that
//!    any part has reached. If less than [`ROOM`] is left, it returns
//!    [`Horizon`] and has changed nothing. No step is longer than that: a
//!    sleeping processor stops at each event of a device, and there are three
//!    in a line.
//! 7. **A state** is cut between two steps. [`Machine::load`] checks every part
//!    before it changes anything.

use alloc::boxed::Box;

use alloc::vec::Vec;

use top_bus::{CycleKind, Master, Size, Stop};
use top_saturn::bus::{Access, Width};
use top_saturn::map::{ADDRESS_MASK, BOOT_ROM_BYTES};
use top_saturn::profile::Profile;
use top_saturn::timing::Standard;
use top_sh7604::isa::{IsaHypotheses, Registers};
use top_sh7604::{Config, Sh7604};
use top_smpc::rtc::{Battery, Start};
use top_state::{MemBlock, Pod, Put, StateError, Stateful};
use top_time::{SaturnClock, SaturnStandard, SaturnTimebase, Time};

use crate::devices::{Action, Devices, behind_scu};
use crate::processor::{
    Answer, Board, ClockOrigin, LocalTime, Pins, Request, drive_nmi, next_transfer, pulse_capture,
    reached, run, run_transfer, sleep, waiting, wakes_at,
};
use crate::state::BoardScalars;

pub use crate::devices::TIE_REVISION;

const MASTER: usize = 0;
const SLAVE: usize = 1;

/// Time that must be left before the horizon for a step, in lines.
pub const ROOM: u64 = 2;

/// The time of the machine is used up (ADR-0056 §2).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Horizon;

/// The boot ROM is not a 512 KiB image.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootRomSize;

/// Owners of the bus in the order in which they win a tie.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Rank {
    /// The SCU.
    Scu,
    /// A DMA controller in a processor that keeps the bus between accesses.
    Kept(usize),
    /// The controller in a processor, then the processor. Master first.
    Own(usize, Part),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Part {
    Transfer,
    Program,
}

type Turn = (LocalTime, Rank);

/// Settings of the processor on this board. Those that no manual decides keep
/// the value that the tests of the processor crate use.
const CONFIG: Config = Config {
    master: 0,
    stopped_mac_reads: true,
    io_bus_wait: false,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    isa: IsaHypotheses {
        reverse_mac_bus: false,
        macw_overflow_flag: false,
        untaken_slot: false,
    },
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    // The SCU gives the master its vectors, and the board the slave.
    external_vectors: true,
    resample_vector: false,
    manual_reset: true,
    warm_restart_vectors: false,
    watchdog_pin: false,
    serial_link: true,
    external_break: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    irl_samples: core::num::NonZeroU8::MIN,
    divide_floor: false,
    divide_partial: [0; 2],
};

fn processor(index: usize) -> Sh7604 {
    const ZERO: Registers = Registers {
        r: [0; 16],
        pc: 0,
        sr: 0,
        pr: 0,
        gbr: 0,
        vbr: 0,
        mach: 0,
        macl: 0,
    };
    let (master, unit) = if index == MASTER { (0, 1) } else { (1, 2) };
    Sh7604::new(Config { master, ..CONFIG }, [1, unit, 0, 0], ZERO)
}

/// The number of a DMA controller on the bus; that of its processor is
/// `index`.
const fn transfer_number(index: usize) -> u8 {
    if index == MASTER { 2 } else { 3 }
}

/// The bus while one processor or its DMA controller runs.
struct Arbiter<'a> {
    devices: &'a mut Devices,
    /// Who runs.
    rank: Rank,
    /// Another DMA controller that keeps the bus, and where it is next.
    kept: Option<Turn>,
}

impl Board for Arbiter<'_> {
    fn access(&mut self, request: &Request) -> Option<Answer> {
        let start = start_of(self.devices, request.address, request.clock);
        let locked = request.kind == CycleKind::RmwWrite;
        // The order is the one that picks the next owner. With another one, two
        // that wait for each other would never go on.
        if !locked && self.kept.is_some_and(|turn| turn < (start, self.rank)) {
            return None;
        }
        if !self.devices.reach(start, locked) {
            return None;
        }
        if request.kind == CycleKind::Iack {
            // Its own time is not known and counts as none.
            let data = self.devices.acknowledge(request.master == 1);
            return Some(Answer {
                grant: start,
                end: start,
                data,
            });
        }
        let access = Access {
            address: request.address & ADDRESS_MASK,
            width: match request.size {
                Size::Byte => Width::Byte,
                Size::Word => Width::Word,
                Size::Long => Width::Long,
            },
            write: request.kind.is_write(),
        };
        #[cfg(test)]
        self.devices.hw.log.push((*request, start));
        let end = self.devices.charge(access, start);
        let data = self.devices.transact(access, request.data);
        Some(Answer {
            grant: start,
            end,
            data,
        })
    }

    fn reset(&mut self, _: u8, at: LocalTime) -> LocalTime {
        // Each access is over when its processor goes on.
        at
    }
}

/// When an access that was asked for at `clock` has its bus.
fn start_of(devices: &Devices, address: u32, clock: LocalTime) -> LocalTime {
    let board = &devices.hw.board;
    if behind_scu(address) {
        clock.max(board.bus_free).max(board.scu_free)
    } else {
        clock.max(board.bus_free)
    }
}

/// The scalars of the whole machine.
#[derive(Clone, Copy, Pod)]
pub(crate) struct MachineScalars {
    #[id(1)]
    pub board: BoardScalars,
    #[id(2)]
    pub processors: [top_sh7604::Scalars; 2],
    #[id(3)]
    pub scu: top_scu::ScuState,
    #[id(4)]
    pub smpc: top_smpc::SmpcState,
    #[id(5)]
    pub vdp1: top_vdp1::Vdp1State,
    #[id(6)]
    pub vdp2: top_vdp2::Vdp2State,
    #[id(7)]
    pub scsp: top_scsp::ScspState,
    #[id(8)]
    pub cd: top_cdblock::CdBlockState,
    #[id(9)]
    pub sound_cpu: top_m68000::Scalars,
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// A Saturn without a disc or a cartridge, with a digital pad in each port.
pub struct Machine {
    pub(crate) processors: [Sh7604; 2],
    pub(crate) devices: Devices,
}

impl Machine {
    /// Power on. `start` has the date and what the battery of the SMPC kept;
    /// the machine knows no other time (ADR-0069).
    ///
    /// # Errors
    /// Without a boot ROM of 512 KiB there is no launch.
    pub fn new(profile: Profile, boot_rom: &[u8], start: Start) -> Result<Self, BootRomSize> {
        if boot_rom.len() != BOOT_ROM_BYTES as usize {
            return Err(BootRomSize);
        }
        let time = SaturnTimebase::new(match profile.standard() {
            Standard::Ntsc => SaturnStandard::Ntsc,
            Standard::Pal => SaturnStandard::Pal,
        });
        let mut machine = Self {
            processors: [processor(MASTER), processor(SLAVE)],
            devices: Devices::new(time, profile, boot_rom.into(), start),
        };
        machine.show_reset(SLAVE);
        Ok(machine)
    }

    /// The tick up to which every part has run.
    #[must_use]
    pub fn now(&self) -> Time {
        let board = self.board();
        let behind = [MASTER, SLAVE]
            .into_iter()
            .filter(|&index| self.runs(index))
            .map(|index| self.position(index))
            .min();
        board.clock.origin().time_of(behind.unwrap_or(board.now))
    }

    /// Set the closed switches of the pad in `port`, 0 or 1. See
    /// `top_saturn::controller::switch`.
    pub fn set_pad(&mut self, port: usize, pressed: u16) {
        let mut pad = top_saturn::controller::ControlPad::default();
        pad.set_pressed(pressed);
        if let Some(switches) = self.devices.hw.board.pads.as_mut_slice().get_mut(port) {
            *switches = pad.pressed();
        }
    }

    /// Run whole steps until every part has reached `target`.
    ///
    /// # Errors
    /// [`Horizon`], with the machine as it was before the step that no longer
    /// fits.
    pub fn run_until(&mut self, target: Time) -> Result<(), Horizon> {
        while self.now().edge < target.edge {
            self.step()?;
        }
        Ok(())
    }

    /// One step (rule 1).
    ///
    /// # Errors
    /// [`Horizon`], with nothing changed.
    pub fn step(&mut self) -> Result<(), Horizon> {
        self.check_horizon()?;
        let (turns, count) = self.turns();
        let Some(&(position, first)) = turns[..count].first() else {
            // Both processors are out and no transfer runs.
            let due = self.devices.due();
            self.devices.events(due, false);
            self.finish();
            return Ok(());
        };
        // A transfer that is next does not hold up the events before its unit,
        // and it cannot come between the halves of a `TAS`.
        let locked = first == Rank::Scu || self.locked().is_some();
        if self.devices.due() <= position {
            self.devices.events(position, locked);
            self.finish();
            return Ok(());
        }
        for (index, &(_, rank)) in turns[..count].iter().enumerate() {
            let next = turns[..count].get(index + 1).map(|turn| turn.0);
            if self.take(rank, position, next) {
                break;
            }
        }
        self.finish();
        Ok(())
    }

    const fn board(&self) -> &BoardScalars {
        &self.devices.hw.board
    }

    fn origin(&self) -> ClockOrigin {
        *self.board().clock.origin()
    }

    /// A processor that is out of reset and can go on.
    const fn runs(&self, index: usize) -> bool {
        let board = self.board();
        !board.resets[index].is_held() && !board.halted[index]
    }

    /// Where a processor goes on: what it has reached, or its release from
    /// reset if that is still ahead (rule 5).
    fn position(&self, index: usize) -> LocalTime {
        let released = self.board().resets[index].released;
        let reached = reached(&self.processors[index]);
        released.map_or(reached, |at| reached.max(at))
    }

    pub(crate) fn pins(&self, index: usize) -> Pins {
        let board = self.board();
        Pins {
            reset: board.resets[index],
            nmi: if index == MASTER {
                board.nmi
            } else {
                Pins::IDLE.nmi
            },
            irl: board.irl[index],
        }
    }

    fn check_horizon(&self) -> Result<(), Horizon> {
        let board = self.board();
        let latest = [MASTER, SLAVE]
            .into_iter()
            .filter(|&index| self.runs(index))
            .map(|index| self.position(index))
            .chain([board.now, board.bus_free, board.scu_free])
            .fold(LocalTime::from_clocks(0), LocalTime::max);
        let time = self.devices.time;
        match time.checked_deadline(self.origin().time_of(latest), ROOM * time.line()) {
            Some(_) => Ok(()),
            None => Err(Horizon),
        }
    }

    /// The processor inside a `TAS`, which has the bus to itself.
    fn locked(&self) -> Option<usize> {
        [MASTER, SLAVE].into_iter().find(|&index| {
            self.runs(index) && self.processors[index].state().tas_between_transfers()
        })
    }

    /// The position of the DMA controller in a processor, if it has work.
    fn transfer_position(&self, index: usize) -> Option<LocalTime> {
        let cpu = &self.processors[index];
        if !self.runs(index) {
            return None;
        }
        match waiting(cpu)[1] {
            Some(wait) => Some(start_of(&self.devices, wait.address, wait.clock)),
            None => {
                next_transfer(cpu, self.position(index)).map(|at| at.max(self.board().bus_free))
            }
        }
    }

    /// Everybody who wants to go on, the next one first (rule 2).
    fn turns(&self) -> ([Turn; 5], usize) {
        let mut turns = [(LocalTime::from_clocks(u64::MAX), Rank::Scu); 5];
        let mut count = 0;
        let mut add = |turn: Turn| {
            turns[count] = turn;
            count += 1;
        };
        let program = |index: usize| {
            let position = match waiting(&self.processors[index])[0] {
                Some(wait) => start_of(&self.devices, wait.address, wait.clock),
                None => self.position(index),
            };
            (position, Rank::Own(index, Part::Program))
        };
        if let Some(index) = self.locked() {
            add(program(index));
            return (turns, count);
        }
        if let Some(start) = self.devices.dma_start() {
            add((start, Rank::Scu));
        }
        for index in [MASTER, SLAVE] {
            if !self.runs(index) {
                continue;
            }
            if let Some(start) = self.transfer_position(index) {
                let rank = if self.processors[index].dma_retains_bus() {
                    Rank::Kept(index)
                } else {
                    Rank::Own(index, Part::Transfer)
                };
                add((start, rank));
            }
            add(program(index));
        }
        turns[..count].sort_unstable();
        (turns, count)
    }

    /// Let one owner go on. `next` is the position of the one after it. Returns
    /// `false` if it cannot: it sleeps and the next one is at the same place.
    fn take(&mut self, rank: Rank, position: LocalTime, next: Option<LocalTime>) -> bool {
        match rank {
            Rank::Scu => {
                self.devices.run_dma();
                true
            }
            Rank::Kept(index) | Rank::Own(index, Part::Transfer) => {
                self.run_controller(index, rank, position)
            }
            Rank::Own(index, Part::Program) => self.run_program(index, rank, next),
        }
    }

    /// Where a DMA controller that keeps the bus is next, other than `running`.
    fn kept(&self, running: Option<usize>) -> Option<Turn> {
        [MASTER, SLAVE]
            .into_iter()
            .filter(|&index| Some(index) != running && self.processors[index].dma_retains_bus())
            .filter_map(|index| Some((self.transfer_position(index)?, Rank::Kept(index))))
            .min()
    }

    fn run_controller(&mut self, index: usize, rank: Rank, position: LocalTime) -> bool {
        let origin = self.origin();
        let not_before = self.position(index);
        let mut bus = Arbiter {
            rank,
            kept: self.kept(Some(index)),
            devices: &mut self.devices,
        };
        let cpu = &mut self.processors[index];
        let until = position.max(not_before).after(1);
        let number = transfer_number(index);
        let stop = run_transfer(cpu, &mut bus, &origin, number, until, not_before);
        stop != Stop::Dormant
    }

    fn run_program(&mut self, index: usize, rank: Rank, next: Option<LocalTime>) -> bool {
        let position = self.position(index);
        let origin = self.origin();
        if index == MASTER {
            self.release_nmi(position);
        }
        let pins = self.pins(index);
        let mut bus = Arbiter {
            rank,
            kept: self.kept(None),
            devices: &mut self.devices,
        };
        // A sleeping processor would run ahead to its next own event, so it may
        // only see the present clock.
        let cpu = &mut self.processors[index];
        let stop = run(cpu, &mut bus, &origin, &pins, position.after(1), 1);
        if stop != Stop::Dormant {
            return true;
        }
        let mut until = wakes_at(cpu, &pins).min(self.devices.due());
        until = until.min(next.unwrap_or(until));
        if index == MASTER {
            until = until.min(pins.nmi.release_at(&origin).unwrap_or(until));
        }
        let before = reached(cpu);
        if until <= before {
            return false;
        }
        sleep(cpu, until);
        if reached(cpu) == before {
            self.devices.hw.board.halted[index] = true;
        }
        true
    }

    /// Let the NMI line go high when the processor has passed the pulse.
    fn release_nmi(&mut self, passed: LocalTime) {
        let origin = self.origin();
        let release = self.board().nmi.release_at(&origin);
        if let Some(at) = release.filter(|&at| at <= passed) {
            self.move_nmi(true, at);
        }
    }

    fn move_nmi(&mut self, high: bool, at: LocalTime) {
        let mut pins = self.pins(MASTER);
        let origin = self.origin();
        drive_nmi(&mut self.processors[MASTER], &mut pins, &origin, high, at);
        self.devices.hw.board.nmi = pins.nmi;
    }

    /// What happens between two steps (rule 4).
    fn finish(&mut self) {
        for index in [MASTER, SLAVE] {
            if let Some(at) = self.devices.hw.pulses[index].take()
                && self.runs(index)
            {
                pulse_capture(&mut self.processors[index], at);
            }
        }
        let action = self.devices.hw.action.take();
        match action {
            Some(Action::Slave(on)) => self.switch_slave(on),
            Some(Action::ClockChange(setting)) => {
                self.switch_slave(false);
                self.devices.reset_chips();
                self.devices.hw.board.clock.request(setting);
            }
            Some(Action::SystemReset) => {
                self.switch_slave(false);
                self.devices.reset_chips();
                let clock = &mut self.devices.hw.board.clock;
                clock.request(SaturnClock::Dots320);
                let at = self.board().now.max(self.position(MASTER));
                let board = &mut self.devices.hw.board;
                board.resets[MASTER].hold(at);
                board.resets[MASTER].release(at);
                board.halted[MASTER] = false;
            }
            Some(Action::Nmi) | None => {}
        }
        if self.board().clock.is_waiting() {
            let now = self.board().now;
            let halted = self.board().halted;
            let at = [MASTER, SLAVE].map(|index| {
                let reached = self.position(index);
                if halted[index] {
                    reached.max(now)
                } else {
                    reached
                }
            });
            let slave_on = self.runs(SLAVE);
            self.devices.settle(at, slave_on);
        }
        if matches!(action, Some(Action::Nmi | Action::ClockChange(_))) {
            // The origin of a clock change made just now is not ahead of this.
            let at = self
                .board()
                .now
                .max(self.position(MASTER))
                .max(self.origin().clock());
            self.move_nmi(false, at);
        }
        if self.board().halted[MASTER] {
            self.release_nmi(self.board().now);
        }
    }

    fn switch_slave(&mut self, on: bool) {
        let held = self.board().resets[SLAVE].is_held();
        if held != on {
            return;
        }
        let now = self.board().now;
        if on {
            let at = now.max(self.position(MASTER)).max(self.origin().clock());
            let board = &mut self.devices.hw.board;
            board.resets[SLAVE].release(at);
        } else {
            let at = now.max(self.position(SLAVE));
            let board = &mut self.devices.hw.board;
            board.resets[SLAVE].hold(at);
            board.halted[SLAVE] = false;
            self.show_reset(SLAVE);
        }
    }

    /// Let a processor take the reset that has just begun.
    fn show_reset(&mut self, index: usize) {
        let origin = self.origin();
        let pins = self.pins(index);
        let mut bus = Arbiter {
            devices: &mut self.devices,
            rank: Rank::Own(index, Part::Program),
            kept: None,
        };
        let until = pins.reset.line.since.after(1);
        run(
            &mut self.processors[index],
            &mut bus,
            &origin,
            &pins,
            until,
            1,
        );
    }

    /// The memories in the order of the saved form.
    fn memories(&self, mut visit: impl FnMut(&MemBlock)) {
        let hw = &self.devices.hw;
        for memory in [&hw.ram_low, &hw.ram_high, &hw.backup] {
            visit(memory);
        }
        for cpu in &self.processors {
            cpu.blocks(&mut visit);
        }
        hw.vdp1.blocks(&mut visit);
        hw.vdp2.blocks(&mut visit);
        hw.scsp.blocks(&mut visit);
    }

    /// The same memories to write.
    fn memories_mut(&mut self, mut visit: impl FnMut(&mut MemBlock)) {
        let hw = &mut self.devices.hw;
        for memory in [&mut hw.ram_low, &mut hw.ram_high, &mut hw.backup] {
            visit(memory);
        }
        for cpu in &mut self.processors {
            cpu.blocks_mut(&mut visit);
        }
        hw.vdp1.blocks_mut(&mut visit);
        hw.vdp2.blocks_mut(&mut visit);
        hw.scsp.blocks_mut(&mut visit);
    }

    pub(crate) fn scalars(&self) -> Box<MachineScalars> {
        let hw = &self.devices.hw;
        let mut out = Box::new(MachineScalars {
            board: hw.board,
            processors: self.processors.each_ref().map(|cpu| *cpu.state()),
            scu: *self.devices.scu.state(),
            smpc: *hw.smpc.state(),
            vdp1: *hw.vdp1.state(),
            vdp2: *hw.vdp2.state(),
            scsp: *hw.scsp.state(),
            cd: *hw.cd.state(),
            sound_cpu: crate::sound::seed(),
        });
        hw.sound_cpu.save_scalars(&mut out.sound_cpu);
        // The processors save through their own visitor, which adds the class
        // of the continuation.
        for (cpu, image) in self.processors.iter().zip(&mut out.processors) {
            cpu.save_scalars(image);
        }
        out
    }

    /// The machine between two steps. This is not a file: the kernel adds the
    /// identity, and the boot ROM is not part of it.
    #[must_use]
    pub fn save(&self) -> Vec<u8> {
        let mut out = Bytes(Vec::new());
        self.scalars().put(&mut out);
        self.memories(|memory| out.put(memory.bytes()));
        out.0
    }

    /// Continue from a saved machine with the same profile and boot ROM.
    ///
    /// # Errors
    /// A state that this machine cannot have reached is refused, and the
    /// machine stays as it was.
    pub fn load(&mut self, saved: &[u8]) -> Result<(), StateError> {
        let mut rest = saved;
        let mut scalars = self.scalars();
        Pod::get(&mut *scalars, &mut rest)?;
        self.validate(&scalars)?;
        let mut length = 0;
        self.memories(|memory| length += memory.len());
        if rest.len() != length {
            return Err(StateError::Layout);
        }
        self.memories_mut(|memory| {
            let (bytes, later) = rest.split_at(memory.len());
            let done = memory.write(0, bytes);
            debug_assert!(done, "a block of its own length");
            rest = later;
        });
        for (cpu, image) in self.processors.iter_mut().zip(&scalars.processors) {
            cpu.load_scalars(image);
        }
        self.devices.scu.load_scalars(&scalars.scu);
        let hw = &mut self.devices.hw;
        hw.smpc.load_scalars(&scalars.smpc);
        hw.vdp1.load_scalars(&scalars.vdp1);
        hw.vdp2.load_scalars(&scalars.vdp2);
        hw.scsp.load_scalars(&scalars.scsp);
        hw.cd.load_scalars(&scalars.cd);
        hw.sound_cpu.load_scalars(&scalars.sound_cpu);
        hw.board = scalars.board;
        self.devices.restored();
        Ok(())
    }

    /// Whether this machine can have reached these scalars.
    pub(crate) fn validate(&self, saved: &MachineScalars) -> Result<(), StateError> {
        let hw = &self.devices.hw;
        for (cpu, image) in self.processors.iter().zip(&saved.processors) {
            Sh7604::validate(image, cpu.config())?;
            // The board never leaves a granted access open, and every instant
            // is a whole clock.
            let whole = |units: u64| units % u64::from(top_time::SH2_TICKS) == 0;
            let fits = whole(image.now)
                && image
                    .pending_transfers()
                    .iter()
                    .flatten()
                    .all(|wait| !wait.granted && whole(wait.req.request.edge));
            if !fits {
                return Err(StateError::InvalidScalar);
            }
        }
        top_scu::Scu::validate(&saved.scu, self.devices.scu.config())?;
        top_smpc::Smpc::validate(&saved.smpc, hw.smpc.config())?;
        top_vdp1::Vdp1::validate(&saved.vdp1, hw.vdp1.config())?;
        top_vdp2::Vdp2::validate(&saved.vdp2, hw.vdp2.config())?;
        top_scsp::Scsp::validate(&saved.scsp, hw.scsp.config())?;
        top_cdblock::CdBlock::validate(&saved.cd, hw.cd.config())?;
        let sound = &saved.sound_cpu;
        top_m68000::M68000::validate(sound, hw.sound_cpu.config())?;
        // Its bus answers at once or not at all.
        if sound.active_grant().is_some() {
            return Err(StateError::InvalidScalar);
        }
        if self.board_fits(saved) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn board_fits(&self, saved: &MachineScalars) -> bool {
        /// More clocks than any write keeps a device busy.
        const BUSY: u32 = 64;
        let time = self.devices.time;
        let board = &saved.board;
        if !board.clock.is_valid(time) || !board.nmi.is_valid(time, board.clock.origin()) {
            return false;
        }
        let live = |at: LocalTime| board.clock.origin().time_of(at).edge < time.horizon();
        let lines = board.resets.iter().all(|reset| {
            reset.is_valid() && live(reset.line.since) && reset.released.is_none_or(live)
        }) && board
            .irl
            .iter()
            .all(|line| line.level <= 15 && live(line.since));
        let processors = [MASTER, SLAVE].into_iter().all(|index| {
            let units = saved.processors[index].now;
            live(LocalTime::from_units(units))
        });
        // The master is never held, and a reset ends a halt.
        let running = !board.resets[MASTER].is_held()
            && (!board.resets[SLAVE].is_held() || !board.halted[SLAVE]);
        let ahead = |at: Option<LocalTime>| at.is_none_or(|at| at > board.now && live(at));
        let units = board.dma_at.is_some() == saved.scu.dma_active()
            && board.draw_at.is_some() == saved.vdp1.drawing
            && board.word_at.is_some() == saved.scu.dsp.transferring()
            && ahead(board.draw_at)
            && ahead(board.word_at)
            && board.dma_at.is_none_or(live)
            && board.blank_from.is_none_or(|at| at <= board.now);
        let mut sound = crate::sound::processor(time);
        sound.load_scalars(&saved.sound_cpu);
        let tick = board.clock.origin().time_of(board.now).edge;
        lines
            && processors
            && board.sound.fits(time, sound.now(), tick)
            && running
            && units
            && [board.now, board.bus_free, board.scu_free]
                .into_iter()
                .all(live)
            && board.b_bus_busy <= BUSY
            && board.ram_busy <= BUSY
            && board.pads.iter().all(|&pressed| {
                let mut pad = top_saturn::controller::ControlPad::default();
                pad.set_pressed(pressed);
                pad.pressed() == pressed
            })
    }

    /// The clock and the settings that the battery of the SMPC keeps.
    #[must_use]
    pub const fn clock_battery(&self) -> Battery {
        self.devices.hw.smpc.battery()
    }

    /// How many times the program set the clock (ADR-0069 K3).
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.devices.hw.smpc.date_writes()
    }

    /// The memory that the battery keeps, as its save file.
    #[must_use]
    pub fn backup(&self) -> &[u8] {
        self.devices.hw.backup.bytes()
    }

    /// Put a save file in the backup memory. Returns `false`, with nothing
    /// changed, if it has another size.
    #[must_use = "a file of another size is refused"]
    pub fn load_backup(&mut self, file: &[u8]) -> bool {
        file.len() == self.backup().len() && self.devices.hw.backup.write(0, file)
    }
}
