// SPDX-License-Identifier: MPL-2.0
//! Interrupt lines \[1, section 6]: two 8259 controllers in cascade and the
//! latch of the vertical interrupt.

use top_i8259::{Acknowledge, I8259, Role, acknowledge_cascade};
use top_state::Pod;

/// Master input that carries the slave.
const CASCADE: u8 = 7;
/// Vector when no controller answers the acknowledge: the open bus,
/// `inferred`.
const OPEN_VECTOR: u8 = 0xff;

/// Lines with a source on the console. Lines 3, 8, 12 and those of the
/// expansion bus exist and stay low.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Timer channels 0 and 1 and the second interval timer.
    Timers = 0,
    /// Keyboard controller.
    Keyboard = 1,
    /// Serial port.
    Serial = 2,
    /// Floppy controller.
    Floppy = 6,
    /// CD controller.
    Cd = 9,
    /// Vertical sync.
    Vertical = 11,
    /// FM and PCM sound.
    Sound = 13,
}

/// The two controllers and their inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Interrupts {
    #[id(1)]
    master: I8259,
    #[id(2)]
    slave: I8259,
}

impl Interrupts {
    /// The controllers at power-on, all lines low.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            master: I8259::new(Role::Master),
            slave: I8259::new(Role::Slave),
        }
    }

    /// Drive a line. A line with several sources gets the sum of their
    /// requests. The vertical interrupt rises with vertical sync, and only a
    /// write to `05CAh` lowers it.
    pub fn set_line(&mut self, line: Line, high: bool) {
        let line = line as u8;
        if line < 8 {
            self.master.set_line(line, high);
        } else {
            self.slave.set_line(line - 8, high);
            self.settle();
        }
    }

    /// Whether the processor sees a request.
    #[must_use]
    pub fn request(&self) -> bool {
        self.master.int_output()
    }

    /// The processor accepts the request. Returns the vector.
    pub fn acknowledge(&mut self) -> u8 {
        match acknowledge_cascade(&mut self.master, &mut self.slave) {
            Acknowledge::Vector(vector) => vector,
            Acknowledge::Slave(_) | Acknowledge::Initializing | Acknowledge::Mcs80Mode => {
                OPEN_VECTOR
            }
        }
    }

    /// Read a controller port. The read after a poll command takes the request.
    pub fn read(&mut self, port: u16) -> u8 {
        let second = port & 2 != 0;
        match port {
            0x0000 | 0x0002 => self.master.read(second),
            0x0010 | 0x0012 => {
                let value = self.slave.read(second);
                self.settle();
                value
            }
            _ => 0xff,
        }
    }

    /// Value of a controller port without the effect of the read.
    #[must_use]
    pub fn peek(&self, port: u16) -> u8 {
        let second = port & 2 != 0;
        match port {
            0x0000 | 0x0002 => self.master.peek(second),
            0x0010 | 0x0012 => self.slave.peek(second),
            _ => 0xff,
        }
    }

    /// Write a controller port or `05CAh`.
    pub fn write(&mut self, port: u16, value: u8) {
        let second = port & 2 != 0;
        match port {
            0x0000 | 0x0002 => self.master.write(second, value),
            0x0010 | 0x0012 => {
                self.slave.write(second, value);
                self.settle();
            }
            0x05ca => self.set_line(Line::Vertical, false),
            _ => {}
        }
    }

    /// Whether the controllers can hold this state.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.master.valid() && self.slave.valid()
    }

    /// The slave's output drives the cascade input.
    fn settle(&mut self) {
        self.master.set_line(CASCADE, self.slave.int_output());
    }
}

impl Default for Interrupts {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;
