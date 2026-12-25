// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor, the console around it, and who goes next.

use alloc::boxed::Box;
use alloc::vec;
use core::fmt;

use top_aica::clock::Clock;
use top_bus::av::FrameSink;
use top_bus::work::{Serial, Workers};
use top_dc::board::Board;
use top_dc::flash_image::{self, Settings};
use top_dc::{ConsoleProfile, map};
use top_disc::{DiscSet, LidAction, LidError, MediaFault};
use top_maple::{Controller, ControllerCondition};
use top_sh7750::cpg::Reset;
use top_sh7750::{Event, Op, Sh7750};
use top_state::file::PowerOn;
use top_state::{MemBlock, MemClass, MemId};
use top_time::civil::CivilTime;
use top_time::{DcTimebase, Time};

use crate::console::{Console, Memory};
use crate::schedule::CORE;
use crate::state::Parameters;

/// Levels of the mode pins MD7 to MD0 (U-5287): bus master, area 0 as a
/// 64-bit multiplexed bus, little endian, clock mode 5.
const MODE_PINS: u32 = 0b1010_0101;
/// The version register of the SH7750 (\[2] appendix J, U-5203).
const VERSION: u32 = 0x0402_0500;

/// Where the memories are in the machine (ADR-0060 §3).
const MAIN: [u8; 4] = [0, 0, 0, 0];
const TEXTURE: [u8; 4] = [2, 0, 0, 0];
const SOUND: [u8; 4] = [3, 0, 0, 0];
const FLASH: [u8; 4] = [6, 0, 0, 0];

/// A memory that holds what its chips have after power on.
fn ram(path: [u8; 4], length: u32, power: PowerOn) -> MemBlock {
    let mut block = MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, length as usize);
    let _ = block.update(0, length as usize, |bytes| {
        for (offset, byte) in (0..).zip(bytes) {
            *byte = power.page_byte(path, 1, 1, offset);
        }
    });
    block
}

/// What a run needs from the one who asks for it.
pub trait Caller {
    /// A part of the processor has ended at this tick.
    fn step(&mut self, _: u64) {}

    /// Who runs the render jobs (crate note 19).
    fn workers(&self) -> &dyn Workers {
        &Serial
    }
}

/// Draws in place.
impl Caller for () {}

/// What a console starts with.
pub struct Setup {
    pub profile: ConsoleProfile,
    /// The boot ROM, 2 MiB. The caller has identified it.
    pub boot: Box<[u8]>,
    /// The flash ROM of an earlier session, 128 KiB. Without one the console
    /// gets a new flash ROM for its profile. The copy of the date in it is
    /// brought up to `date` ([`flash_image::keep_clock`], ADR-0069 S12).
    pub flash: Option<Box<[u8]>>,
    /// The discs of the title. The first one is in the drive.
    pub discs: DiscSet,
    /// The date at which the console's clock starts.
    pub date: CivilTime,
    /// What the memories hold before anything is written.
    pub power: PowerOn,
}

/// Why a machine was not built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    /// The boot ROM has this size instead of 2 MiB.
    BootSize(usize),
    /// The flash ROM has this size instead of 128 KiB.
    FlashSize(usize),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, size, wanted) = match self {
            Self::BootSize(size) => ("boot", size, map::BOOT_ROM_LEN),
            Self::FlashSize(size) => ("flash", size, map::FLASH_LEN),
        };
        write!(f, "the {name} ROM has {size} bytes instead of {wanted}")
    }
}

impl core::error::Error for BuildError {}

/// Why the machine did not go on. Nothing of the next part has happened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Halt {
    /// Emulated time has reached its end (ADR-0060 §2).
    Horizon,
    /// The processor crate does not have this instruction.
    Unimplemented(Op),
    /// The host could not read a frame of the disc (crate note 17). Another
    /// call tries again.
    Media(MediaFault),
}

impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Horizon => f.write_str("the emulated clock has reached its end"),
            Self::Unimplemented(op) => write!(f, "the instruction {op:?} is not implemented"),
            Self::Media(fault) => write!(
                f,
                "frame {} of {} cannot be read: {}",
                fault.frame, fault.path, fault.reason
            ),
        }
    }
}

impl core::error::Error for Halt {}

/// The assembled console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) chip: Sh7750,
    pub(crate) console: Console,
    /// When the next part of the processor starts.
    pub(crate) next: u64,
    /// When the present step started.
    pub(crate) step: u64,
    /// The tick of the next event. It follows from the rest.
    pub(crate) due: u64,
}

impl Machine {
    /// A console that was just switched on, with the first disc in the drive
    /// and nothing in its ports.
    ///
    /// # Errors
    /// Refuses a ROM of the wrong size.
    pub fn new(setup: Setup) -> Result<Self, BuildError> {
        let mut clock = Clock::default();
        clock.set(setup.date);
        Self::power_on_with_clock(setup, clock)
    }

    /// Assembles a console at power-on with a chosen clock state, bringing the
    /// flash settings clock witness up to that clock (ADR-0069 S12).
    fn power_on_with_clock(setup: Setup, clock: Clock) -> Result<Self, BuildError> {
        let now = clock.seconds();
        let mut flash = setup.flash.unwrap_or_else(|| {
            let mut image = vec![0; flash_image::SIZE].into_boxed_slice();
            if let Ok(image) = <&mut [u8; flash_image::SIZE]>::try_from(&mut image[..]) {
                let settings = Settings {
                    clock_set: now,
                    ..Settings::default()
                };
                flash_image::write_image(setup.profile, settings, image);
            }
            image
        });
        if let Ok(image) = <&mut [u8; flash_image::SIZE]>::try_from(&mut flash[..]) {
            flash_image::keep_clock(now, image);
        }
        let mut machine = Self::assembled(Setup {
            flash: Some(flash),
            ..setup
        })?;
        machine.console.board.clock = clock;
        Ok(machine)
    }

    /// The console with its flash ROM as it is.
    fn assembled(setup: Setup) -> Result<Self, BuildError> {
        let Setup {
            profile,
            boot,
            flash,
            discs,
            date,
            power,
        } = setup;
        if boot.len() != map::BOOT_ROM_LEN as usize {
            return Err(BuildError::BootSize(boot.len()));
        }
        let flash = flash.unwrap_or_default();
        if flash.len() != map::FLASH_LEN as usize {
            return Err(BuildError::FlashSize(flash.len()));
        }
        let id = MemId {
            path: FLASH,
            key: 1,
        };
        let mut array = MemBlock::new(id, MemClass::Durable, flash.len());
        let _ = array.write(0, &flash);
        let params = Parameters::new(profile, &boot, &discs, power);
        let memory = Memory {
            boot,
            flash: array,
            main: ram(MAIN, map::MAIN_RAM_LEN, power),
            texture: ram(TEXTURE, map::TEXTURE_RAM_LEN, power),
            sound: ram(SOUND, map::SOUND_RAM_LEN, power),
        };
        let mut machine = Self {
            params,
            chip: Sh7750::power_on(MODE_PINS, VERSION),
            console: Console::new(profile, memory, discs),
            next: 0,
            step: 0,
            due: 0,
        };
        machine.console.board.clock.set(date);
        machine.refresh(&Serial);
        Ok(machine)
    }

    #[must_use]
    pub const fn processor(&self) -> &Sh7750 {
        &self.chip
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.console.board
    }

    #[must_use]
    pub fn main_memory(&self) -> &[u8] {
        self.console.memory.main.bytes()
    }

    #[must_use]
    pub fn texture_memory(&self) -> &[u8] {
        self.console.memory.texture.bytes()
    }

    #[must_use]
    pub fn sound_memory(&self) -> &[u8] {
        self.console.memory.sound.bytes()
    }

    /// The flash ROM, which the host keeps for the next session.
    #[must_use]
    pub fn flash(&self) -> &[u8] {
        self.console.memory.flash.bytes()
    }

    /// When the processor goes on.
    #[must_use]
    pub const fn now(&self) -> Time {
        Time::dc(self.next)
    }

    /// What the controller in a port, 0 to 3, reports to the program.
    #[must_use]
    pub fn controller(&self, port: usize) -> Option<ControllerCondition> {
        let controller = self.console.ports.get(port)?.as_ref()?;
        Some(controller.condition())
    }

    /// The same console after its switch was off for a moment. What is plugged
    /// in, the flash ROM and the date stay, and the flash clock witness is
    /// brought up to the kept clock (ADR-0069 S12).
    pub(crate) fn switched_on(&self) -> Result<Self, BuildError> {
        let mut machine = Self::power_on_with_clock(
            Setup {
                profile: self.console.profile,
                boot: self.console.memory.boot.clone(),
                flash: Some(self.flash().into()),
                discs: self.console.discs.clone(),
                date: CivilTime::Y2000,
                power: self.params.power(),
            },
            self.console.board.clock,
        )?;
        machine.console.take_disc(&self.console.disc);
        machine.refresh(&Serial);
        for port in 0..self.console.ports.len() {
            machine.set_controller(port, self.controller(port));
        }
        Ok(machine)
    }

    /// Plugs a controller with this input into a port, 0 to 3, or changes the
    /// input of the one that is there. `None` unplugs it.
    ///
    /// # Panics
    /// Panics for another port.
    pub fn set_controller(&mut self, port: usize, input: Option<ControllerCondition>) {
        let slot = &mut self.console.ports[port];
        match input {
            Some(input) => slot
                .get_or_insert_with(Controller::default)
                .set_input(input),
            None => *slot = None,
        }
    }

    /// Discs in the set of this launch.
    #[must_use]
    pub fn disc_count(&self) -> usize {
        self.console.discs.discs().len()
    }

    /// Whether the lid of the drive is open, and which disc of the set is
    /// inside.
    #[must_use]
    pub const fn lid(&self) -> (bool, Option<u8>) {
        (self.console.disc.is_open(), self.console.disc.inside())
    }

    /// Does one thing to the lid or the disc under it (crate note 16).
    ///
    /// # Errors
    /// Refuses to move a disc under a closed lid and a disc that the set does
    /// not have. The machine stays as it is.
    pub fn move_lid(&mut self, action: LidAction) -> Result<(), LidError> {
        self.console.move_lid(action)?;
        // A machine that was loaded at this cut has the same.
        self.console.now = self.next;
        self.refresh(&Serial);
        Ok(())
    }

    /// The last cut before the event that comes next.
    pub(crate) const fn before_event(&self) -> Time {
        Time::dc(self.due / CORE * CORE)
    }

    /// The first cut that is not before `target`: a core clock.
    #[must_use]
    pub const fn normalize(target: u64) -> u64 {
        target.next_multiple_of(CORE)
    }

    /// Runs every part and every event before `target`, which
    /// [`Machine::normalize`] rounds up. A target in the past does nothing.
    ///
    /// # Errors
    /// Returns [`Halt`] when the machine cannot go on.
    pub fn run_until(&mut self, target: Time) -> Result<(), Halt> {
        self.run(target, &mut (), &mut ())
    }

    /// The same with picture and sound for `sink`, on behalf of `caller`.
    ///
    /// # Errors
    /// Returns [`Halt`] when the machine cannot go on. The sink then has what
    /// came before.
    pub fn run(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
    ) -> Result<(), Halt> {
        if !DcTimebase.is_live(target) {
            return Err(Halt::Horizon);
        }
        let target = Self::normalize(target.edge);
        self.console.pending.wanted = sink.wants_pixels();
        let mut result = Ok(());
        while self.next < target && result.is_ok() {
            result = self.part(target, caller.workers());
            if result.is_ok() {
                caller.step(self.next);
            }
            if !self.console.pending.is_empty() {
                self.console.deliver(sink);
            }
        }
        if result.is_ok()
            && let Some(last) = target.checked_sub(1)
        {
            result = self.events_to(last, caller.workers());
        }
        let end = match result {
            Ok(()) => target,
            Err(Halt::Media(_)) => self.before_event().edge,
            Err(_) => self.next,
        };
        self.console.sound_to(end);
        self.console.deliver(sink);
        self.console.pending.wanted = false;
        result
    }

    /// Runs the next part of a step, after the events up to its start. A core
    /// that sleeps does so until the next event or `target`.
    fn part(&mut self, target: u64, workers: &dyn Workers) -> Result<(), Halt> {
        let start = self.next;
        if start >= DcTimebase::HORIZON {
            return Err(Halt::Horizon);
        }
        self.events_to(start, workers)?;
        if !self.chip.cpu.mid_step() {
            self.step = start;
            if self.chip.interrupt().is_some() {
                self.next = start + self.clocks();
                return Ok(());
            }
            if self.chip.cpu.asleep() {
                self.next = Self::normalize(self.due).min(target);
                return Ok(());
            }
        }
        self.console.now = start;
        match self.chip.part(&mut self.console) {
            None => self.next = start + CORE,
            Some(Event::Unimplemented(op)) => return Err(Halt::Unimplemented(op)),
            Some(_) => self.next = start.max(self.step + self.clocks()),
        }
        if self.console.touched {
            self.refresh(workers);
        }
        Ok(())
    }

    /// Ticks of the step that ended last.
    fn clocks(&self) -> u64 {
        u64::from(self.chip.cpu.clocks()) * CORE
    }

    fn events_to(&mut self, tick: u64, workers: &dyn Workers) -> Result<(), Halt> {
        while self.due <= tick {
            let watchdog = self.console.events(&mut self.chip, self.due);
            let watchdog = watchdog.map_err(Halt::Media)?;
            if let Some(kind) = watchdog {
                self.chip.reset(kind);
            }
            self.refresh(workers);
        }
        Ok(())
    }

    /// Does what the last part or event asked for and finds the next event.
    fn refresh(&mut self, workers: &dyn Workers) {
        let console = &mut self.console;
        console.touched = false;
        let requests = console.board.take_requests();
        if requests.render {
            console.start_render(workers);
        }
        if requests.reset {
            let pixel = console.pixel();
            console.picture_restarts();
            console.disc.silence();
            console.board.reset(console.disc.drive(&console.discs));
            console.keep_pace(pixel);
            console.schedule.reset();
            self.chip.reset(Reset::PowerOn);
        }
        console.arm(&mut self.chip);
        self.due = console.due(&self.chip);
    }
}
