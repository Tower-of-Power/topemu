// SPDX-License-Identifier: MPL-2.0
//! The machine: the units and the loop that runs them in order.
//!
//! On an ordinary unobserved, unstepped CPU part, try the VR4300's
//! bus-free instruction before constructing a [`ProcessorBus`]. A hit
//! still commits one part at its own tick. A restart, stop, decoded block
//! or refusal keeps [`Machine::processor`]. Stepping selects the reference
//! path even with warm caches.
//!
//! Proved processor turns (ADR-0059 §9 T, amended by ADR-0076) group
//! consecutive iterations of [`Machine::run_processors`]. The guard requires
//! an opt-in, an unobserved, unstepped caller and no pending restart. A turn
//! ends before the target, the next device (including RDP and DMA), or the
//! other processor, with the RSP still winning ties. The bound also stops
//! grouping at each multiple of 2,048 processor clocks. Each part still runs
//! at its own tick. A register access by the CPU, a write or break by the RSP
//! or a stop returns to the scheduler immediately. Interrupts are still
//! checked by `Cpu::part` at each instruction. Only the CPU commit count and
//! last tick are reported together, as for the idle loop.

use alloc::boxed::Box;
use core::fmt;

use top_bus::DevicePath;
use top_bus::work::Workers;
use top_joybus::Controller;
use top_n64::ai::Ai;
use top_n64::board::{Board, ProcessorBus, Stop};
use top_n64::boot::{self, BOOT_ROM_BYTES, Refusal, START_BYTES};
use top_n64::cartridge::SaveKind;
use top_n64::cic::BOOT_CODE_BYTES;
use top_n64::clock::Standard;
use top_n64::map::RDRAM_BYTES;
use top_n64::mi::Source;
use top_n64::pif::{Cic, Failure};
use top_n64::scan::Scan;
use top_n64::si::Activity;
use top_rdp::Opcode;
use top_rdp::dp::status;
use top_state::StateError;
use top_time::civil::CivilTime;
use top_time::{N64Standard, N64Timebase};
use top_vr4300::{Cpu, DecodedBlocks, EXCEPTION_CLOCKS, IDLE_CLOCKS, Part, Step};

use crate::output::{Beam, Converter, Picture};
use crate::plugs::{Pak, PathError, Plugs};
use crate::schedule::{NEVER, Schedule, Unit};
use crate::state::{self, Parameters};

/// Processor revision of the model (`top_vr4300::cp0::PRID_VALUES`, `choice`
/// between the two).
const PRID: u32 = 0x0b22;
/// External interrupt lines of the processor: the RCP and the reset warning.
const LINE_RCP: u32 = 0;
const LINE_RESET: u32 = 2;

/// How the console starts (ADR-0059 §6).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Boot {
    /// From the state that the boot ROM leaves.
    Direct,
    /// From the boot ROM of the PIF. The caller has identified the image.
    Rom(Box<[u8; BOOT_ROM_BYTES]>),
}

/// What a console needs to start.
#[derive(Clone, Debug)]
pub struct Launch {
    pub standard: Standard,
    /// 8 MiB of main memory instead of 4.
    pub expansion_pak: bool,
    pub boot: Boot,
    /// The image of the cartridge in the byte order of the console: the first
    /// four bytes of a cartridge are `80 37 12 40` or a relative of it.
    pub cartridge: Box<[u8]>,
    /// The lockout chip of the cartridge, for a boot code that no known chip
    /// accepts (U-5163). `None` finds the chip by the boot code.
    pub chip: Option<Cic>,
    pub save: SaveKind,
    /// Whether the cartridge carries a joybus real-time clock (commands `0x06` to `0x08`).
    pub clock: bool,
    /// Initial calendar date of the cartridge clock (ADR-0069). Not part of identity.
    pub clock_start: CivilTime,
    /// Seconds a kept clock was away before tick 0, or `None` to start at
    /// `clock_start` (ADR-0069). Not part of identity.
    pub clock_away: Option<u64>,
}

/// Why a console does not start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// The image has no room for a header and a boot code. Holds its length.
    CartridgeSize(usize),
    /// See [`Refusal`].
    Boot(Refusal),
    /// The kernel does not take the layout of the state.
    State(StateError),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CartridgeSize(length) => write!(
                f,
                "the cartridge has {length} bytes; its start alone has {START_BYTES}"
            ),
            Self::Boot(Refusal::NeedsBootRom) => {
                f.write_str("this cartridge needs the boot ROM of the console")
            }
            Self::Boot(Refusal::UnknownBootCode) => {
                f.write_str("no known lockout chip accepts the boot code of this cartridge")
            }
            Self::State(error) => write!(f, "state layout: {error:?}"),
        }
    }
}

impl core::error::Error for LaunchError {}

/// Why the processor stands still (crate note 5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stopped {
    /// A request that no device answers.
    Request(Stop),
    Pif(Failure),
    /// The processor model does not have this instruction.
    Instruction(u32),
}

/// The assembled console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: Cpu,
    /// Derived only from fetched words, outside the saved CPU.
    pub(crate) decoded_blocks: Option<DecodedBlocks>,
    pub(crate) board: Board,
    pub(crate) boot_rom: Box<[u8]>,
    pub(crate) plugs: Plugs,
    pub(crate) schedule: Schedule,
    /// A host switch, never a continuation. No turn survives a cut.
    pub(crate) processor_turns: bool,
    /// The next command of the display processor is a full synchronisation
    /// whose time runs.
    pub(crate) sync_full: bool,
    /// The tick up to which the noise of the display processor has moved on.
    pub(crate) display_time: u64,
    /// The PIF asks for a new start of the processor.
    pub(crate) restart: bool,
    /// See [`Stopped::Instruction`].
    pub(crate) unsupported: Option<u32>,
    pub(crate) beam: Beam,
    pub(crate) scan: Scan,
    pub(crate) converter: Converter,
    /// Not state: a run empties it.
    pub(crate) picture: Picture,
}

/// The caller of [`Machine::run`]: observes committed parts and supplies the
/// executor for render jobs (ADR-0068 §3.1).
pub(crate) trait Caller {
    /// The caller needs only the total processor parts and last commit.
    const GROUP_PARTS: bool;

    fn each(&mut self, machine: &mut Machine, unit: Unit, tick: u64, parts: u64);
    fn workers(&self) -> &dyn Workers;
}

/// What the scheduler needs when the processor yields.
struct ProcessorTurn {
    last: u64,
    parts: u64,
    reached: bool,
}

impl Machine {
    /// Switches a console on with 32 KiB (single-bank) Controller Pak slots.
    ///
    /// # Errors
    /// Returns why the console does not start with this cartridge.
    pub fn new(launch: Launch) -> Result<Self, LaunchError> {
        Self::new_with_pak_banks(launch, [1; 4])
    }

    /// Switches a console on with the given number of 32 KiB banks (clamped to
    /// `1..=MAX_CONTROLLER_PAK_BANKS`) allocated for each port's Controller Pak.
    ///
    /// # Errors
    /// Returns why the console does not start with this cartridge.
    pub fn new_with_pak_banks(launch: Launch, pak_banks: [u8; 4]) -> Result<Self, LaunchError> {
        let Launch {
            standard,
            expansion_pak,
            boot,
            cartridge,
            chip,
            save,
            clock,
            clock_start,
            clock_away,
        } = launch;
        let start = cartridge
            .first_chunk::<START_BYTES>()
            .ok_or(LaunchError::CartridgeSize(cartridge.len()))?;
        let mut cpu = Cpu::new(PRID);
        let mut board = Board::new(expansion_pak);
        state::fill(&mut board);
        let (started, boot_rom) = match boot {
            Boot::Direct => (
                match chip {
                    None => boot::direct(&mut cpu, &mut board, standard, start),
                    Some(chip) => enter(&mut cpu, &mut board, standard, chip, start),
                },
                Box::default(),
            ),
            Boot::Rom(image) => (
                match chip {
                    None => boot::full(&mut board, start),
                    Some(chip) => {
                        board.pif.power_on(Some(chip));
                        Ok(chip)
                    }
                },
                image as Box<[u8]>,
            ),
        };
        let chip = started.map_err(LaunchError::Boot)?;
        let params = Parameters::new(
            standard,
            expansion_pak,
            &boot_rom,
            (chip, &cartridge),
            save,
            clock,
        );
        board.time.cycle = params.time().rcp_clock();
        board.display.batch.prepare();
        let mut machine = Self {
            params,
            cpu,
            decoded_blocks: None,
            board,
            boot_rom,
            plugs: Plugs::new(cartridge, save, pak_banks, clock, clock_start, clock_away),
            schedule: Schedule::new(),
            processor_turns: false,
            sync_full: false,
            display_time: 0,
            restart: false,
            unsupported: None,
            beam: Beam::default(),
            scan: Scan::default(),
            converter: Converter::default(),
            picture: Picture::default(),
        };
        machine.arm(0);
        Ok(machine)
    }

    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// Why the processor stands still, or `None` while it runs.
    #[must_use]
    pub const fn stop(&self) -> Option<Stopped> {
        if let Some(word) = self.unsupported {
            return Some(Stopped::Instruction(word));
        }
        if let Some(failure) = self.board.pif.failure() {
            return Some(Stopped::Pif(failure));
        }
        if self.board.stop.request().is_some() {
            return Some(Stopped::Request(self.board.stop));
        }
        None
    }

    #[must_use]
    pub const fn standard(&self) -> Standard {
        self.params.standard()
    }

    /// The controller in a port, if there is one.
    #[must_use]
    pub fn controller(&self, path: DevicePath) -> Option<&Controller> {
        self.plugs.controllers[Plugs::port(path).ok()?].as_ref()
    }

    /// Whether the reset button does something (crate note 6).
    #[must_use]
    pub const fn has_reset_button(&self) -> bool {
        true
    }

    /// The cartridge real-time clock, if this cartridge has one.
    #[must_use]
    pub const fn cartridge_clock(&self) -> Option<&top_joybus::Clock> {
        if self.plugs.clock_present {
            Some(&self.plugs.clock)
        } else {
            None
        }
    }

    /// What a new console with the same parts starts from. The contents of the
    /// save memory and what is in the controller ports are not in it.
    pub(crate) fn launch(&self) -> Launch {
        let boot = <[u8; BOOT_ROM_BYTES]>::try_from(&*self.boot_rom)
            .map_or(Boot::Direct, |image| Boot::Rom(Box::new(image)));
        Launch {
            standard: self.params.standard(),
            expansion_pak: self.board.ram.bytes().len() > RDRAM_BYTES,
            boot,
            cartridge: self.plugs.rom.clone(),
            chip: Some(self.params.lockout),
            save: self.plugs.kind,
            clock: self.plugs.clock_present,
            clock_start: self.plugs.clock.date().unwrap_or(CivilTime::Y2000),
            clock_away: Some(0),
        }
    }

    /// Puts in what the player leaves in place while the console is off.
    pub(crate) fn keep_plugs(&mut self, before: &Self) -> Result<(), StateError> {
        let taken = self.set_save_bytes(before.save_bytes());
        debug_assert!(taken, "the same chip");
        self.plugs.keep(&before.plugs)
    }

    /// Plugs a controller into a port, or takes out what is there with its
    /// pak.
    pub(crate) fn set_controller(
        &mut self,
        path: DevicePath,
        plugged: bool,
    ) -> Result<(), PathError> {
        let port = Plugs::port(path)?;
        if self.plugs.controllers[port].is_some() {
            self.plugs.set_pak(port, None)?;
        }
        self.plugs.controllers[port] = plugged.then(Controller::default);
        Ok(())
    }

    /// Sets the controls of a controller: the [`crate::button`] bits, and the
    /// stick with right and up positive.
    pub(crate) fn set_controls(
        &mut self,
        path: DevicePath,
        buttons: u16,
        stick: [i8; 2],
    ) -> Result<(), PathError> {
        let port = Plugs::port(path)?;
        let controller = self.plugs.controllers[port].as_mut().ok_or(PathError)?;
        controller.buttons = buttons;
        [controller.stick_x, controller.stick_y] = stick.map(|axis| axis.to_ne_bytes()[0]);
        Ok(())
    }

    /// Plugs a pak into the connector of a controller, or takes it out. The
    /// path ends with [`crate::CONNECTOR`].
    pub(crate) fn set_pak(
        &mut self,
        path: DevicePath,
        pak: Option<Pak<'_>>,
    ) -> Result<(), PathError> {
        self.plugs.set_pak(Plugs::connector(path)?, pak)
    }

    /// Mounts a Transfer Pak (with or without a Game Boy cartridge) in the
    /// connector of a controller.
    pub(crate) fn set_transfer_pak(
        &mut self,
        path: DevicePath,
        cartridge: Option<top_core::gb::cart::GbCart>,
        unit: Option<[u8; 32]>,
    ) -> Result<(), PathError> {
        self.plugs
            .set_transfer_pak(Plugs::connector(path)?, cartridge, unit)
    }

    /// Whether a Transfer Pak is mounted in the connector at `path`.
    #[must_use]
    pub fn has_transfer_pak(&self, path: DevicePath) -> bool {
        Plugs::connector(path).is_ok_and(|port| self.plugs.has_transfer_pak(port))
    }

    /// The Game Boy cartridge mounted inside the Transfer Pak at `path`, if any.
    #[must_use]
    pub fn transfer_pak_cartridge(&self, path: DevicePath) -> Option<&top_core::gb::cart::GbCart> {
        self.plugs
            .transfer_pak_cartridge(Plugs::connector(path).ok()?)
    }

    /// Unmounts the Transfer Pak at `path` (if any) and returns its Game Boy
    /// cartridge so the host can retain any RAM written through the pak.
    pub(crate) fn take_transfer_pak(
        &mut self,
        path: DevicePath,
    ) -> Result<Option<top_core::gb::cart::GbCart>, PathError> {
        self.plugs.take_transfer_pak(Plugs::connector(path)?)
    }

    /// Number of 32 KiB banks allocated for each port's Controller Pak.
    #[must_use]
    pub fn pak_banks(&self) -> [u8; 4] {
        self.plugs.pak_banks()
    }

    /// The contents of a Controller Pak, if there is one at the path.
    #[must_use]
    pub fn pak(&self, path: DevicePath) -> Option<&[u8]> {
        self.plugs.pak_bytes(Plugs::connector(path).ok()?)
    }

    /// Whether the motor of the Rumble Pak at the path runs. `None` if there
    /// is no such pak.
    #[must_use]
    pub fn motor(&self, path: DevicePath) -> Option<bool> {
        self.plugs.paks[Plugs::connector(path).ok()?].motor()
    }

    /// The contents of the cartridge's save memory. Empty without one.
    #[must_use]
    pub fn save_bytes(&self) -> &[u8] {
        self.plugs.save.bytes()
    }

    /// Replaces the contents of the cartridge's save memory. Returns `false`
    /// and changes nothing if the length is another one.
    #[must_use]
    pub(crate) fn set_save_bytes(&mut self, bytes: &[u8]) -> bool {
        bytes.len() == self.plugs.save.len() && self.plugs.save.write(0, bytes)
    }

    /// Presses the reset button or lets it go (crate note 6). `now` is the
    /// present cut.
    pub(crate) fn set_reset_button(&mut self, now: u64, pressed: bool) {
        let before = self.board.pif.next_event();
        if pressed {
            self.board.pif.press();
        } else {
            self.restart |= self.board.pif.release();
        }
        if self.board.pif.next_event() != before {
            // The time of another phase.
            self.schedule.set(Unit::Pif, NEVER);
        }
        self.arm(now);
    }

    pub(crate) const fn time(&self) -> N64Timebase {
        self.params.time()
    }

    /// The tick that is some RCP cycles after another one.
    fn after(&self, tick: u64, cycles: u32) -> u64 {
        tick.saturating_add(u64::from(cycles) * self.time().rcp_clock())
    }

    /// The first edge of the RCP clock after a tick.
    const fn next_cycle(&self, tick: u64) -> u64 {
        let cycle = self.time().rcp_clock();
        (tick / cycle).saturating_add(1).saturating_mul(cycle)
    }

    /// Runs the parts before `target` (crate note 1). `caller.each` is called
    /// after them, with the unit, the tick of the last part and the number of
    /// parts.
    pub(crate) fn run(&mut self, target: u64, caller: &mut impl Caller) {
        loop {
            self.run_processors(target, caller);
            let (now, unit) = self.schedule.first();
            if now >= target {
                break;
            }
            self.board.time.now = now;
            if unit == Unit::Display {
                self.display(now, caller.workers());
                self.arm_rcp(now);
            } else {
                self.schedule.set(unit, NEVER);
                self.device(unit, now, caller.workers());
                self.arm(now);
            }
            caller.each(self, unit, now, 1);
        }
        // Q3.6: every run ends with settled memory so cuts, saves and hashes
        // never see an active queue.
        self.board.settle_display(caller.workers());
        self.sync_clock(target);
        let time = self.time();
        self.converter.advance(target, time, &mut self.picture);
    }

    /// Runs the two processors until another unit is first or `target` comes.
    /// What they do to each other and to the other units goes through a
    /// register, so nothing else is looked at between two such accesses.
    fn run_processors<C: Caller>(&mut self, target: u64, caller: &mut C) {
        let clock = self.time().cpu_clock();
        let group = C::GROUP_PARTS && self.processor_turns;
        let mut boundary = 0;
        loop {
            let limit = self.schedule.first_device().min(target);
            self.set_lines();
            loop {
                let signal = self.schedule.get(Unit::Signal);
                let now = self.schedule.get(Unit::Processor);
                if signal.min(now) >= limit {
                    return;
                }
                let turns = if now < limit && !self.restart {
                    self.cpu.idle_turns()
                } else {
                    0
                };
                if turns != 0 {
                    // The processor does nothing but wait. The signal
                    // processor runs on, and then the processor follows.
                    let turn = u64::from(IDLE_CLOCKS) * clock;
                    let mut end = limit.min(now.saturating_add(u64::from(turns) * turn));
                    let mut reached = None;
                    while self.schedule.get(Unit::Signal) < end {
                        let at = self.schedule.get(Unit::Signal);
                        if self.signal(at) {
                            reached = Some(at);
                            end = at;
                        }
                    }
                    let count = u32::try_from(end.saturating_sub(now) / turn).unwrap_or(turns);
                    if count != 0 {
                        self.cpu.skip_idle(count);
                        let count = u64::from(count);
                        let next = now + count * turn;
                        self.schedule.set(Unit::Processor, next);
                        caller.each(self, Unit::Processor, next - clock, 2 * count);
                    }
                    // Less than a turn is left, in the cache.
                    while self.schedule.get(Unit::Processor) < end {
                        let now = self.schedule.get(Unit::Processor);
                        self.processor(now, caller.workers());
                        caller.each(self, Unit::Processor, now, 1);
                    }
                    if let Some(at) = reached {
                        self.arm_rcp(at);
                        break;
                    }
                    continue;
                }
                if group && !self.restart && !self.cpu.cp0.interrupt_pending() {
                    let first = signal.min(now);
                    if first >= boundary {
                        let period = 2048 * clock;
                        boundary = (first / period + 1).saturating_mul(period);
                    }
                    if self.turn(now, signal, boundary.min(limit), caller) {
                        break;
                    }
                } else if signal <= now {
                    if self.signal(signal) {
                        self.arm_rcp(signal);
                        break;
                    }
                } else {
                    let reached = if C::GROUP_PARTS
                        && !self.restart
                        && self.decoded_blocks.is_none()
                        && self.stop().is_none()
                        && let Some(clocks) = self.cpu.try_cached_instruction()
                    {
                        self.board.time.now = now;
                        let next = now.saturating_add(u64::from(clocks) * clock);
                        self.schedule.set(Unit::Processor, next);
                        false
                    } else {
                        self.processor(now, caller.workers())
                    };
                    if reached {
                        self.arm(now);
                    }
                    caller.each(self, Unit::Processor, now, 1);
                    if reached {
                        break;
                    }
                }
            }
        }
    }

    /// A turn keeps the same unit until the next part would lose the
    /// scheduler comparison. Return true to recompute deadlines and lines.
    fn turn(&mut self, now: u64, signal: u64, limit: u64, caller: &mut impl Caller) -> bool {
        if signal <= now {
            // Both members of a zero-distance pair can precede a CPU part
            // at the same tick. No signal part can tie a device or a cut.
            let end = limit.min(now.saturating_add(1));
            let mut at = signal;
            while at < end {
                if self.signal(at) {
                    self.arm_rcp(at);
                    return true;
                }
                at = self.schedule.get(Unit::Signal);
            }
            return false;
        }

        let turn = self.processor_parts(now, limit.min(signal), caller.workers());
        if turn.reached {
            self.arm(turn.last);
        }
        caller.each(self, Unit::Processor, turn.last, turn.parts);
        turn.reached
    }

    /// Shows the processor the interrupt lines as they are now.
    fn set_lines(&mut self) {
        self.cpu.cp0.set_line(LINE_RCP, self.board.mi.line());
        let warning = self.board.pif.reset_warning();
        self.cpu.cp0.set_line(LINE_RESET, warning);
    }

    /// Runs one part of the signal processor. Returns whether other units may
    /// have work or an interrupt now.
    fn signal(&mut self, now: u64) -> bool {
        self.board.time.now = now;
        let (clocks, reached) = self.board.step_signal();
        let next = self.after(now, clocks);
        self.schedule.set(Unit::Signal, next);
        reached
    }

    /// Advances the cartridge clock to `now` in whole RCP cycles.
    fn sync_clock(&mut self, now: u64) {
        if !self.plugs.clock_present || now <= self.plugs.clock_time {
            return;
        }
        let rcp_clock = self.params.time().rcp_clock();
        let elapsed = (now - self.plugs.clock_time) / rcp_clock;
        if elapsed == 0 {
            return;
        }
        self.plugs.clock_time += elapsed * rcp_clock;
        if self.plugs.clock.stopped() {
            return;
        }
        let rate = top_n64::clock::RCP_HZ;
        let total = u64::from(self.plugs.clock_cycles) + elapsed;
        let seconds = total / rate;
        self.plugs.clock_cycles = u32::try_from(total % rate).unwrap_or(0);
        if seconds != 0 {
            self.plugs.clock.advance(seconds);
        }
    }

    /// Runs one part of the processor. Returns whether it reached a device.
    fn processor(&mut self, now: u64, workers: &dyn Workers) -> bool {
        let mut restarted = false;
        if self.restart && self.cpu.between_instructions() {
            self.board.time.now = now;
            self.board.settle_display(workers);
            self.restart = false;
            self.cpu.non_maskable_interrupt();
            if let Some((header, code)) = self
                .boot_rom
                .is_empty()
                .then_some(&*self.plugs.rom)
                .and_then(|rom| {
                    let start = rom.first_chunk::<START_BYTES>()?;
                    start
                        .first_chunk::<4>()
                        .zip(start.last_chunk::<BOOT_CODE_BYTES>())
                })
            {
                boot::warm_enter(
                    &mut self.cpu,
                    &mut self.board,
                    self.params.standard(),
                    self.params.lockout,
                    *header,
                    code,
                );
                // The entry has changed the units behind the lines.
                self.set_lines();
                restarted = true;
            }
        }
        // A zero bound admits only the first part, even for a zero wait.
        self.processor_parts(now, 0, workers).reached || restarted
    }

    /// Run the part at `now` and any consecutive parts before `end`.
    /// Reuse the port only across RAM requests and cache hits. Its clock
    /// count is set by each request, and the first device access ends the
    /// turn, so a cartridge write can only belong to the last part.
    fn processor_parts(&mut self, mut now: u64, end: u64, workers: &dyn Workers) -> ProcessorTurn {
        let clock = self.time().cpu_clock();
        let mut bus = ProcessorBus::new(&mut self.board, &mut self.plugs, &self.boot_rom)
            .with_workers(workers);
        let mut parts = 0;
        let next = loop {
            bus.board.time.now = now;
            bus.program_counter = self.cpu.registers.pc;
            let part = self
                .cpu
                .part_with_blocks(&mut bus, self.decoded_blocks.as_mut());
            parts += 1;
            let clocks = match part {
                Part::Wait(clocks) | Part::End(Step::Done(clocks)) => clocks,
                Part::End(Step::Exception(_)) => EXCEPTION_CLOCKS,
                Part::End(Step::Unsupported(word)) => {
                    self.unsupported = Some(word);
                    break now;
                }
            };
            let next = now.saturating_add(u64::from(clocks) * clock);
            if next >= end
                || bus.reached_device
                || self.cpu.cp0.interrupt_pending()
                || self.cpu.idle_turns() != 0
            {
                break next;
            }
            now = next;
        };
        let reached = bus.reached_device;
        if let Some(cycles) = bus.cartridge_write {
            let due = self.after(now, cycles);
            self.schedule.set(Unit::CartridgeWrite, due);
        }
        self.schedule.set(Unit::Processor, next);
        ProcessorTurn {
            last: now,
            parts,
            reached: reached || self.stop().is_some(),
        }
    }

    /// Runs one part of a unit that waits for its work.
    fn device(&mut self, unit: Unit, now: u64, workers: &dyn Workers) {
        match unit {
            Unit::Video => self.line(now, workers),
            Unit::Audio => self.sample(now, workers),
            Unit::Pif => {
                if let Some(cycles) = self.board.pif.next_event() {
                    self.restart |= self.board.pif.pass(cycles);
                }
            }
            Unit::Serial => {
                self.board
                    .settle_display_if(self.board.si.dram_address, 64, workers);
                self.sync_clock(now);
                let plugs = &mut self.plugs;
                self.board
                    .finish_serial(|channel, request, reply| plugs.answer(channel, request, reply));
            }
            Unit::CartridgeWrite => self.board.pi.finish_write(),
            Unit::Cartridge => {
                self.board.settle_display_if(
                    self.board.pi.dram_address,
                    self.board.pi.remaining,
                    workers,
                );
                self.board.pi.block(&mut self.plugs, &mut self.board.ram);
                if self.board.pi.remaining == 0 {
                    self.board.mi.raise(Source::Pi);
                }
            }
            Unit::Save => {
                if let Some(cycles) = self.plugs.chips.next_event() {
                    self.plugs.chips.pass(cycles);
                }
            }
            Unit::SignalTransfer => {
                self.board.transfer_signal_queued(workers);
            }
            Unit::Display | Unit::Signal | Unit::Processor => {
                unreachable!("these run on their own path")
            }
        }
    }

    /// Runs one part of the display processor (crate note 7).
    fn display(&mut self, now: u64, workers: &dyn Workers) {
        let interface = &mut self.board.display.interface;
        if self.sync_full {
            self.sync_full = false;
            interface.status &= !(status::PIPE_BUSY | status::START_GCLK);
            self.board.mi.raise(Source::Dp);
        }
        let interface = &mut self.board.display.interface;
        interface.status &= !status::TMEM_BUSY;
        // The noise moves on with the parts, and by itself between them.
        let cycle = self.params.time().rcp_clock();
        let idle = (now - self.display_time) / cycle;
        self.board.display.pipeline.rasterizer.noise.pass(idle);

        let clocks = self.board.line_display_queued(workers).or_else(|| {
            if self.board.display.pipeline.rasterizer.hung {
                return None;
            }
            let (opcode, clocks) = self.board.step_display_queued(workers)?;
            let interface = &mut self.board.display.interface;
            interface.status |=
                status::COMMAND_BUSY | status::DMA_BUSY | status::PIPE_BUSY | status::START_GCLK;
            if matches!(
                opcode,
                Opcode::LoadTlut | Opcode::LoadBlock | Opcode::LoadTile
            ) {
                interface.status |= status::TMEM_BUSY;
            }
            self.sync_full = opcode == Opcode::SyncFull;
            Some(clocks)
        });
        let interface = &mut self.board.display.interface;
        let Some(clocks) = clocks else {
            interface.status &= !(status::COMMAND_BUSY | status::DMA_BUSY);
            self.display_time = now;
            self.schedule.set(Unit::Display, NEVER);
            return;
        };
        for (busy, counter) in [
            (status::COMMAND_BUSY, &mut interface.command_busy),
            (status::PIPE_BUSY, &mut interface.pipe_busy),
            (status::TMEM_BUSY, &mut interface.tmem_busy),
        ] {
            if interface.status & busy != 0 {
                *counter = counter.wrapping_add(clocks);
            }
        }
        let next = self.after(now, clocks);
        self.display_time = next;
        self.schedule.set(Unit::Display, next);
    }

    /// The converter takes the next sample (crate note 10).
    fn sample(&mut self, now: u64, workers: &dyn Workers) {
        let time = self.time();
        self.converter.advance(now, time, &mut self.picture);
        let sample = self.converter.take_second().or_else(|| {
            if !self.board.display.batch.is_empty() && self.board.ai.count != 0 {
                self.board
                    .settle_display_if(self.board.ai.address[0], 8, workers);
            }
            let (samples, interrupt) = self.board.ai.fetch(&mut self.board.ram)?;
            self.board.mi.signal(Source::Ai, interrupt);
            Some(self.converter.hold_second(samples))
        });
        self.converter.set(sample.unwrap_or(0));
        if sample.is_some() {
            let next = now.saturating_add(sample_ticks(&self.board.ai, time));
            self.schedule.set(Unit::Audio, next);
        }
    }

    /// Gives a time to every unit that has work and none yet, and takes it
    /// from those whose work went away.
    fn arm(&mut self, now: u64) {
        if self.stop().is_some() {
            self.schedule.set(Unit::Processor, NEVER);
        }
        if self.schedule.waits(Unit::Audio) && self.board.ai.count != 0 && self.board.ai.dma_enable
        {
            // The first sample leaves one period after the start.
            let next = now.saturating_add(sample_ticks(&self.board.ai, self.time()));
            self.schedule.set(Unit::Audio, next);
        }
        let pif = self.board.pif.next_event();
        self.arm_unit(Unit::Pif, now, pif);
        let serial = match self.board.si.activity() {
            Activity::Idle => None,
            Activity::ToMemory => {
                let frame = self.board.pif.read_cycles();
                Some(Activity::ToMemory.link_cycles() + frame)
            }
            activity => Some(activity.link_cycles()),
        };
        self.arm_unit(Unit::Serial, now, serial);
        let block = self.board.pi.block_cycles();
        self.arm_unit(Unit::Cartridge, now, block);
        let save = self.plugs.chips.next_event();
        self.arm_unit(Unit::Save, now, save);
        self.arm_rcp(now);
    }

    fn arm_unit(&mut self, unit: Unit, now: u64, cycles: Option<u32>) {
        match cycles {
            None => self.schedule.set(unit, NEVER),
            Some(cycles) if self.schedule.waits(unit) => {
                self.schedule.set(unit, self.after(now, cycles));
            }
            Some(_) => {}
        }
    }

    /// The part of [`Machine::arm`] for the two processors in the RCP.
    fn arm_rcp(&mut self, now: u64) {
        if !self.board.signal_running() {
            self.schedule.set(Unit::Signal, NEVER);
        } else if self.schedule.waits(Unit::Signal) {
            self.schedule.set(Unit::Signal, self.next_cycle(now));
        }
        let interface = &self.board.signal.interface;
        let transfer = (interface.status & top_rsp::sp::status::DMA_BUSY != 0).then(|| {
            let bytes = interface.active.rows() * interface.active.row_bytes();
            // Crate note 3: 3.7 bytes in two thirds of an RCP cycle.
            (bytes * 20).div_ceil(111)
        });
        self.arm_unit(Unit::SignalTransfer, now, transfer);
        let display = &self.board.display;
        if self.schedule.waits(Unit::Display)
            && display.interface.next_fetch().is_some()
            && !display.pipeline.rasterizer.hung
        {
            self.schedule.set(Unit::Display, self.next_cycle(now));
        }
    }

    /// The video interface starts a line (crate notes 8 and 9).
    fn line(&mut self, now: u64, workers: &dyn Workers) {
        let vi = &mut self.board.vi;
        let interrupt = self.beam.next_line(vi, self.params.standard(), now);
        self.board.mi.signal(Source::Vi, interrupt);
        if !self.board.display.batch.is_empty() {
            let overlaps = self
                .scan
                .line_range(&self.board.vi)
                .is_none_or(|(start, len)| self.board.display.batch.touches(start, len));
            if overlaps {
                self.board.settle_display(workers);
            }
        }
        let clocks = Beam::line_clocks(&self.board.vi, self.params.standard());
        self.picture.line(
            &self.beam,
            &mut self.scan,
            &self.board.vi,
            &mut self.board.ram,
            now,
            clocks,
            self.params.time().video_clock(),
        );
        let next = now.saturating_add(u64::from(clocks) * self.time().video_clock());
        self.schedule.set(Unit::Video, next);
    }

    /// The first end of a field at or after `from`, if no register changes
    /// (ADR-0059 §2).
    pub(crate) fn field_end(&self, from: u64) -> u64 {
        let standard = self.params.standard();
        let (mut beam, mut vi) = (self.beam, self.board.vi);
        let mut tick = self.schedule.get(Unit::Video);
        loop {
            let fields = beam.fields();
            let _ = beam.next_line(&mut vi, standard, tick);
            if beam.fields() != fields && tick >= from {
                return tick;
            }
            let clocks = u64::from(Beam::line_clocks(&vi, standard));
            tick = tick.saturating_add(clocks * self.time().video_clock());
        }
    }
}

/// Direct boot with a chip that the caller names.
fn enter(
    cpu: &mut Cpu,
    board: &mut Board,
    standard: Standard,
    chip: Cic,
    start: &[u8; START_BYTES],
) -> Result<Cic, Refusal> {
    if boot::needs_boot_rom(chip) {
        return Err(Refusal::NeedsBootRom);
    }
    let (Some(header), Some(code)) = (
        start.first_chunk::<4>(),
        start.last_chunk::<BOOT_CODE_BYTES>(),
    ) else {
        unreachable!("the start has room for both");
    };
    boot::enter(cpu, board, standard, chip, *header, code);
    Ok(chip)
}

/// Ticks between two samples.
fn sample_ticks(ai: &Ai, time: N64Timebase) -> u64 {
    (u64::from(ai.dac_rate) + 1) * time.video_clock()
}

/// The timebase of a console.
pub(crate) const fn timebase(standard: Standard) -> N64Timebase {
    N64Timebase::new(match standard {
        Standard::Ntsc => N64Standard::Ntsc,
        Standard::Pal => N64Standard::Pal,
        Standard::Mpal => N64Standard::Mpal,
    })
}
