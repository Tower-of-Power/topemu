// SPDX-License-Identifier: MPL-2.0
//! Interrupt lines \[1, section 6]: two 8259 controllers in cascade and the
//! latch of the vertical interrupt.

use top_i8259::{Acknowledge, I8259, PicSnapshot, Role, first_cascade_pulse, second_cascade_pulse};
use top_state::Pod;

use crate::timers::{ChannelTimers, IntervalTimer};

/// Master input that carries the slave.
const CASCADE: u8 = 7;
/// Slave input of the vertical interrupt, line 11.
const VERTICAL: u8 = 3;
/// Master input of the timers.
const TIMERS: u8 = 0;
/// Vector when no controller answers the acknowledge: the open bus,
/// `inferred`.
const OPEN_VECTOR: u8 = 0xff;

/// Lines that follow the level of one source. Line 0 has
/// [`Interrupts::set_timers`] and line 11 [`Interrupts::raise_vertical`].
/// Lines 2 (quirk 88), 3, 8, 12 and those of the expansion bus exist and stay
/// low.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// Keyboard controller.
    Keyboard = 1,
    /// Floppy controller.
    Floppy = 6,
    /// CD controller.
    Cd = 9,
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

    /// Drive a line with the level of its source.
    pub fn set_line(&mut self, line: Line, high: bool) {
        let line = line as u8;
        if line < 8 {
            self.master.set_line(line, high);
        } else {
            self.slave.set_line(line - 8, high);
            self.settle();
        }
    }

    /// Drive line 0. It is high while any of its three sources requests: timer
    /// channels 0 and 1 and the second interval timer.
    pub fn set_timers(&mut self, channels: &ChannelTimers, interval: &IntervalTimer) {
        self.master
            .set_line(TIMERS, channels.request() || interval.request());
    }

    /// Vertical sync starts. The interrupt then holds through the end of the
    /// sync, until a write to `05CAh`, `single-source (FMT)`.
    pub fn raise_vertical(&mut self) {
        self.slave.set_line(VERTICAL, true);
        self.settle();
    }

    /// Whether the processor sees a request.
    #[must_use]
    pub fn request(&self) -> bool {
        self.master.int_output()
    }

    /// Master and slave at the same tick, even between acknowledge cycles.
    #[must_use]
    pub fn controllers(&self) -> [PicSnapshot; 2] {
        [self.master.snapshot(), self.slave.snapshot()]
    }

    /// First acknowledge cycle of the processor: freezes the request. The
    /// byte on the bus does not count.
    pub fn first_acknowledge(&mut self) {
        first_cascade_pulse(&mut self.master, &mut self.slave, CASCADE);
    }

    /// Second acknowledge cycle: the vector of the request that
    /// [`Self::first_acknowledge`] froze, and the automatic end of interrupt.
    pub fn second_acknowledge(&mut self) -> u8 {
        match second_cascade_pulse(&mut self.master, &mut self.slave, CASCADE) {
            Acknowledge::Vector(vector) => vector,
            Acknowledge::Slave(_)
            | Acknowledge::NotStarted
            | Acknowledge::Initializing
            | Acknowledge::Mcs80Mode => OPEN_VECTOR,
        }
    }

    /// Read a controller port. The read after a poll command takes the request.
    pub fn read(&mut self, port: u16) -> u8 {
        let second = port & 2 != 0;
        match port {
            0x0000 | 0x0002 => self.master.read(second),
            0x0010 | 0x0012 => {
                let polled = self.slave.poll_pending();
                let value = self.slave.read(second);
                if polled {
                    // A poll acknowledges like the processor does: the output
                    // drops, so a line that still waits is a new request.
                    self.master.set_line(CASCADE, false);
                }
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
            0x05ca => {
                self.slave.set_line(VERTICAL, false);
                self.settle();
            }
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
