// SPDX-License-Identifier: MPL-2.0
//! The data and control ports.

use crate::{CHANNEL_A, CHANNEL_B, IP_CHANNEL_A, Scc};

impl Scc {
    /// A read of the data port of a channel.
    pub const fn read_data(&mut self, channel: usize) -> u8 {
        self.channels[channel & 1].read_data()
    }

    /// A write to the data port of a channel.
    pub const fn write_data(&mut self, channel: usize, value: u8) {
        self.channels[channel & 1].write_data(value);
    }

    /// What a read of a register would return, without its effects.
    #[must_use]
    pub const fn peek(&self, channel: usize, register: u8) -> u8 {
        let index = channel & 1;
        let channel = &self.channels[index];
        // Quirk 2.
        match register & 0x0F {
            0 | 4 => channel.status(),
            1 | 5 => channel.errors(),
            2 | 6 => {
                if index == CHANNEL_A {
                    self.vector
                } else {
                    self.vector_with_status()
                }
            }
            3 | 7 => {
                if index == CHANNEL_A {
                    self.pending()
                } else {
                    0
                }
            }
            8 => channel.receiver.data[0],
            // RR10: neither the loop nor the clock recovery is modelled.
            10 | 14 => 0,
            12 => channel.registers[12],
            9 | 13 => channel.registers[13],
            _ => channel.registers[15],
        }
    }

    /// A read of the control port of a channel.
    pub const fn read_control(&mut self, channel: usize) -> u8 {
        let register = self.pointer;
        self.pointer = 0;
        let value = self.peek(channel, register);
        match register {
            8 => {
                let _ = self.read_data(channel);
            }
            // Quirk 11.
            2 | 6 if self.master & 0x20 != 0 => {
                let _ = self.acknowledge();
            }
            _ => {}
        }
        value
    }

    /// A write to the control port of a channel.
    pub const fn write_control(&mut self, channel: usize, value: u8) {
        let index = channel & 1;
        let register = self.pointer;
        self.pointer = 0;
        match register {
            0 => {
                let command = (value >> 3) & 7;
                self.pointer = value & 7;
                match command {
                    1 => self.pointer |= 8,
                    7 => self.reset_highest(),
                    _ => {}
                }
                self.channels[index].command(value);
            }
            2 => self.vector = value,
            8 => self.write_data(index, value),
            9 => self.write_master(value),
            _ => self.channels[index].write_register(register as usize, value),
        }
    }

    /// `WR9`: resets and the master interrupt control.
    const fn write_master(&mut self, value: u8) {
        let mut control = value & 0x3F;
        match value >> 6 {
            1 => {
                self.channels[CHANNEL_B].reset(false);
                self.in_service &= 7 << IP_CHANNEL_A;
                control &= 0x1F;
            }
            2 => {
                self.channels[CHANNEL_A].reset(false);
                self.in_service &= 7;
                control &= 0x1F;
            }
            3 => {
                self.reset();
                control &= 0x1F;
            }
            _ => {}
        }
        self.master = control;
    }
}
