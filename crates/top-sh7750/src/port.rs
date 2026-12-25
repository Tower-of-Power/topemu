// SPDX-License-Identifier: MPL-2.0
//! SH7750 general-purpose port: 20 pins, 16 of which can interrupt.
//!
//! # Overview
//!
//! **Official · \[2] chapter 18; high unless stated.** Each pin is an input or
//! an output with a data latch behind it. The port shares its pins with the
//! upper half of the data bus; BCR2.PORTEN gives them to the port.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | PCTRA (`FF80002C`) | 2n+1, 2n | pin n = 0..15: no pull-up, output |
//! | PDTRA (`FF800030`) | 15:0 | data of the pins 15 to 0 |
//! | PCTRB (`FF800040`) | 2n+1, 2n | pin 16+n, n = 0..3: no pull-up, output |
//! | PDTRB (`FF800044`) | 3:0 | data of the pins 19 to 16 |
//! | GPIOIC (`FF800048`) | 15:0 | the pin interrupts while it is low |
//!
//! # Behaviour and quirks
//!
//! 1. **Data reads** give the latch for an output and the pin for an input. A
//!    write always goes to the latch.
//! 2. **The interrupt** is the OR of all enabled pins that are low. It is a
//!    level, with one code for all pins.
//! 3. **Resets.** A power-on reset clears the control registers. The latches
//!    keep their value. A manual reset changes nothing.
//!
//! # Known unknowns
//!
//! - What a data read gives while PORTEN is clear; the port does not look at
//!   that bit here.
//! - An interrupt pin that is set to output is not described; it interrupts by
//!   its latch here.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 18.
use top_state::pod_struct;

use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::bsc::{GPIOIC, PCTRA, PCTRB, PDTRA, PDTRB};

/// Pins of the port.
const PINS: u32 = 0xF_FFFF;

/// The port.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Port {
    pctra: u32,
    pctrb: u32,
    gpioic: u32,
    /// Latches of the 20 pins.
    latch: u32,
    /// Levels that the board puts on the pins.
    pins: u32,
}
pod_struct!(Port {
    1 => pctra: u32,
    2 => pctrb: u32,
    3 => gpioic: u32,
    4 => latch: u32,
    5 => pins: u32,
});

impl Port {
    /// State after a power-on reset, with nothing connected: the pull-ups hold
    /// all pins high. The latches are undefined then; zero is a deterministic
    /// choice.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pctra: 0,
            pctrb: 0,
            gpioic: 0,
            latch: 0,
            pins: PINS,
        }
    }

    /// A power-on reset. A manual reset does nothing to the port.
    pub const fn reset(&mut self) {
        self.pctra = 0;
        self.pctrb = 0;
        self.gpioic = 0;
    }

    /// Reads a register at its P4 address; `None` when there is none.
    #[must_use]
    pub const fn read(&self, address: u32) -> Option<u32> {
        Some(match address {
            PCTRA => self.pctra,
            PCTRB => self.pctrb,
            PDTRA => self.levels() & 0xFFFF,
            PDTRB => self.levels() >> 16,
            GPIOIC => self.gpioic,
            _ => return None,
        })
    }

    /// Writes a register at its P4 address. False when there is none.
    pub const fn write(&mut self, address: u32, value: u32) -> bool {
        match address {
            PCTRA => self.pctra = value,
            PCTRB => self.pctrb = value & 0xFF,
            PDTRA => self.latch = self.latch & 0xF_0000 | value & 0xFFFF,
            PDTRB => self.latch = self.latch & 0xFFFF | (value & 0xF) << 16,
            GPIOIC => self.gpioic = value & 0xFFFF,
            _ => return false,
        }
        true
    }

    /// Sets the levels that the board puts on the pins 19 to 0. A pin that
    /// nothing drives is high while its pull-up is on.
    pub const fn set_pins(&mut self, levels: u32) {
        self.pins = levels & PINS;
    }

    /// The pins that are outputs.
    #[must_use]
    pub const fn outputs(&self) -> u32 {
        let mut outputs = 0;
        let mut pin = 0;
        while pin < 16 {
            outputs |= (self.pctra >> (2 * pin) & 1) << pin;
            if pin < 4 {
                outputs |= (self.pctrb >> (2 * pin) & 1) << (16 + pin);
            }
            pin += 1;
        }
        outputs
    }

    /// The levels of the pins 19 to 0: the latch of an output, the board's
    /// level of an input.
    #[must_use]
    pub const fn levels(&self) -> u32 {
        let outputs = self.outputs();
        self.latch & outputs | self.pins & !outputs
    }

    /// Drives the request line of the interrupt controller.
    pub const fn drive(&self, intc: &mut Intc) {
        intc.set_source(Interrupt::Gpio, self.gpioic & !self.levels() != 0);
    }
}

impl Default for Port {
    fn default() -> Self {
        Self::new()
    }
}
