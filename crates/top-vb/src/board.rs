// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy board registers and work RAM behind one interface.
//!
//! The video and sound chips and the game pak are separate parts that the
//! machine crate wires to the processor; this type owns what is left on
//! the board: 64 KiB of work RAM, the timer, the game pad port, the link
//! port and wait control. Register map and evidence are in [`crate::map`].
//!
//! 1. Work RAM is zero at power-on here; hardware contents are U-4123.
//! 2. Unused slots of the register block ignore writes. Their value when
//!    read is undefined \[1]; zero is the project choice.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, sections
//!    "Miscellaneous Hardware" and "System Reset".

use top_state::{MemBlock, MemClass, MemId};

use crate::link::Link;
use crate::map::{HardwareRegister, Interrupt, Requests, WORK_RAM_BYTES, WaitControl};
use crate::pad::{Pad, button};
use crate::timer::Timer;

/// The board units.
pub struct Board {
    ram: MemBlock,
    pub timer: Timer,
    pub pad: Pad,
    pub link: Link,
    pub wait: WaitControl,
}

impl Board {
    /// Cold power, with the work RAM saved under `ram`.
    #[must_use]
    pub fn new(ram: MemId) -> Self {
        Self {
            ram: MemBlock::new(ram, MemClass::Volatile, WORK_RAM_BYTES),
            timer: Timer::RESET,
            pad: Pad::RESET,
            link: Link::RESET,
            wait: WaitControl { bits: 0 },
        }
    }

    /// The reset line: the registers return to their reset state and the
    /// work RAM keeps its contents.
    pub fn reset(&mut self) {
        self.timer = Timer::RESET;
        self.pad = Pad::RESET;
        self.link = Link::RESET;
        self.wait = WaitControl { bits: 0 };
    }

    /// Work RAM, for snapshots and the debugger.
    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    /// The same, writable.
    #[must_use]
    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    /// The work RAM byte at an offset inside its region.
    #[must_use]
    pub fn read_ram(&self, offset: u32) -> u8 {
        self.ram.bytes()[offset as usize % WORK_RAM_BYTES]
    }

    /// Write a work RAM byte at an offset inside its region.
    pub fn write_ram(&mut self, offset: u32, value: u8) {
        let stored = self.ram.set(offset as usize % WORK_RAM_BYTES, value);
        debug_assert!(stored);
    }

    /// Read a board register. `None` is an unused slot.
    #[must_use]
    pub fn read_register(&self, register: Option<HardwareRegister>) -> u8 {
        let Some(register) = register else {
            return 0;
        };
        match register {
            HardwareRegister::Ccr => self.link.read_control(),
            HardwareRegister::Ccsr => self.link.read_auxiliary(),
            HardwareRegister::Cdtr => self.link.read_transmit(),
            HardwareRegister::Cdrr => self.link.read_receive(),
            HardwareRegister::Sdlr => self.pad.read_low(),
            HardwareRegister::Sdhr => self.pad.read_high(),
            HardwareRegister::Tlr => self.timer.read_low(),
            HardwareRegister::Thr => self.timer.read_high(),
            HardwareRegister::Tcr => self.timer.read_control(),
            HardwareRegister::Wcr => self.wait.read(),
            HardwareRegister::Scr => self.pad.read_control(),
        }
    }

    /// Write a board register. `None` is an unused slot.
    pub fn write_register(&mut self, register: Option<HardwareRegister>, value: u8) {
        let Some(register) = register else {
            return;
        };
        match register {
            HardwareRegister::Ccr => self.link.write_control(value),
            HardwareRegister::Ccsr => self.link.write_auxiliary(value),
            HardwareRegister::Cdtr => self.link.write_transmit(value),
            // Read-only.
            HardwareRegister::Cdrr | HardwareRegister::Sdlr | HardwareRegister::Sdhr => {}
            HardwareRegister::Tlr => self.timer.write_low(value),
            HardwareRegister::Thr => self.timer.write_high(value),
            HardwareRegister::Tcr => self.timer.write_control(value),
            HardwareRegister::Wcr => self.wait.bits = value & 3,
            HardwareRegister::Scr => self.pad.write_control(value),
        }
    }

    /// Advance the timer, the pad port and the link port by processor
    /// clocks. `held` is the pad word of the buttons held now; the
    /// standard pad adds its signature bit.
    pub fn advance(&mut self, clocks: u32, held: u16) {
        self.timer.advance(clocks);
        self.pad.advance(clocks, held | button::SIGNATURE);
        self.link.advance(clocks);
    }

    /// The interrupt request lines of the board units. The caller adds
    /// the video chip (level 4) and, if a pak drives it, level 2.
    #[must_use]
    pub fn requests(&self) -> Requests {
        let mut requests = Requests::default();
        requests.set(Interrupt::Pad, self.pad.interrupt());
        requests.set(Interrupt::Timer, self.timer.interrupt());
        requests.set(Interrupt::Link, self.link.interrupt());
        requests
    }
}
