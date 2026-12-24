// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor, the console around it, and who goes next.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;

use top_dc::board::Board;
use top_dc::flash_image::{self, Settings};
use top_dc::{ConsoleProfile, map};
use top_maple::{Controller, ControllerCondition};
use top_sh7750::cpg::Reset;
use top_sh7750::{Event, Op, Sh7750};
use top_state::file::PowerOn;
use top_state::{MemBlock, MemClass, MemId};
use top_time::civil::CivilTime;
use top_time::{DcTimebase, Time};

use crate::console::{Console, Memory, drive};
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

/// What a console starts with.
pub struct Setup {
    pub profile: ConsoleProfile,
    /// The boot ROM, 2 MiB. The caller has identified it.
    pub boot: Box<[u8]>,
    /// The flash ROM of an earlier session, 128 KiB. Without one the console
    /// gets a new flash ROM for its profile.
    pub flash: Option<Box<[u8]>>,
    /// The date in the console's clock.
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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Halt {
    /// Emulated time has reached its end (ADR-0060 §2).
    Horizon,
    /// The processor crate does not have this instruction.
    Unimplemented(Op),
}

impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Horizon => f.write_str("the emulated clock has reached its end"),
            Self::Unimplemented(op) => write!(f, "the instruction {op:?} is not implemented"),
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
    /// A console that was just switched on, without a disc and with nothing
    /// in its ports.
    ///
    /// # Errors
    /// Refuses a ROM of the wrong size.
    pub fn new(setup: Setup) -> Result<Self, BuildError> {
        let Setup {
            profile,
            boot,
            flash,
            date,
            power,
        } = setup;
        if boot.len() != map::BOOT_ROM_LEN as usize {
            return Err(BuildError::BootSize(boot.len()));
        }
        let flash = flash.unwrap_or_else(|| {
            let mut image = vec![0; flash_image::SIZE].into_boxed_slice();
            if let Ok(image) = <&mut [u8; flash_image::SIZE]>::try_from(&mut image[..]) {
                flash_image::write_image(profile, Settings::default(), image);
            }
            image
        });
        if flash.len() != map::FLASH_LEN as usize {
            return Err(BuildError::FlashSize(flash.len()));
        }
        let id = MemId {
            path: FLASH,
            key: 1,
        };
        let mut array = MemBlock::new(id, MemClass::Durable, flash.len());
        let _ = array.write(0, &flash);
        let params = Parameters::new(profile, &boot, power);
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
            console: Console::new(profile, memory),
            next: 0,
            step: 0,
            due: 0,
        };
        machine.console.board.clock.set(date);
        machine.refresh();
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

    /// The sound since the last call, 44,100 samples a second.
    pub fn take_audio(&mut self) -> Vec<[i16; 2]> {
        core::mem::take(&mut self.console.audio)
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
        if !DcTimebase.is_live(target) {
            return Err(Halt::Horizon);
        }
        let target = Self::normalize(target.edge);
        while self.next < target {
            self.part(target)?;
        }
        if target > 0 {
            self.events_to(target - 1);
        }
        Ok(())
    }

    /// Runs the next part of a step, after the events up to its start. A core
    /// that sleeps does so until the next event or `target`.
    fn part(&mut self, target: u64) -> Result<(), Halt> {
        let start = self.next;
        if start >= DcTimebase::HORIZON {
            return Err(Halt::Horizon);
        }
        self.events_to(start);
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
            self.refresh();
        }
        Ok(())
    }

    /// Ticks of the step that ended last.
    fn clocks(&self) -> u64 {
        u64::from(self.chip.cpu.clocks()) * CORE
    }

    fn events_to(&mut self, tick: u64) {
        while self.due <= tick {
            let watchdog = self.console.events(&mut self.chip, self.due);
            if let Some(kind) = watchdog {
                self.chip.reset(kind);
            }
            self.refresh();
        }
    }

    /// Does what the last part or event asked for and finds the next event.
    fn refresh(&mut self) {
        let console = &mut self.console;
        console.touched = false;
        let requests = console.board.take_requests();
        if requests.render {
            console.start_render();
        }
        if requests.reset {
            console.board.reset(drive());
            console.schedule.reset();
            self.chip.reset(Reset::PowerOn);
        }
        console.arm(&mut self.chip);
        self.due = console.due(&self.chip);
    }
}
