// SPDX-License-Identifier: MPL-2.0
//! Register reads and writes.

use crate::{
    ACR_LATCH_A, ACR_T1_PB7, IFR_ANY, IFR_CA1, IFR_CA2, IFR_CB1, IFR_CB2, IFR_SHIFT, IFR_T1,
    IFR_T2, PORT_A, PORT_B, Register, Via,
};

impl Via {
    /// The value a read would return, without its effects.
    #[must_use]
    pub const fn peek(&self, register: Register) -> u8 {
        match register {
            Register::PortB => self.port_read(PORT_B),
            Register::PortA | Register::PortAQuiet => self.port_read(PORT_A),
            Register::DirectionB => self.direction[PORT_B],
            Register::DirectionA => self.direction[PORT_A],
            Register::T1CounterLow => self.timer1.counter.to_le_bytes()[0],
            Register::T1CounterHigh => self.timer1.counter.to_le_bytes()[1],
            Register::T1LatchLow => self.timer1.latch.to_le_bytes()[0],
            Register::T1LatchHigh => self.timer1.latch.to_le_bytes()[1],
            Register::T2CounterLow => self.timer2.counter.to_le_bytes()[0],
            Register::T2CounterHigh => self.timer2.counter.to_le_bytes()[1],
            Register::Shift => self.shifter.data,
            Register::Auxiliary => self.auxiliary,
            Register::Peripheral => self.peripheral,
            Register::Flags => self.flags | if self.interrupt() { IFR_ANY } else { 0 },
            Register::Enables => self.enables | IFR_ANY,
        }
    }

    /// A processor read.
    pub const fn read(&mut self, register: Register) -> u8 {
        let value = self.peek(register);
        match register {
            Register::PortB => self.clear_port_flags(PORT_B),
            Register::PortA => {
                self.clear_port_flags(PORT_A);
                self.handshake(PORT_A);
            }
            Register::T1CounterLow => self.flags &= !IFR_T1,
            Register::T2CounterLow => self.flags &= !IFR_T2,
            Register::Shift => self.shift_access(false),
            _ => {}
        }
        value
    }

    /// A processor write.
    pub const fn write(&mut self, register: Register, value: u8) {
        match register {
            Register::PortB => {
                self.output[PORT_B] = value;
                self.clear_port_flags(PORT_B);
                self.handshake(PORT_B);
            }
            Register::PortA => {
                self.output[PORT_A] = value;
                self.clear_port_flags(PORT_A);
                self.handshake(PORT_A);
            }
            Register::PortAQuiet => self.output[PORT_A] = value,
            Register::DirectionB => self.direction[PORT_B] = value,
            Register::DirectionA => self.direction[PORT_A] = value,
            Register::T1CounterLow | Register::T1LatchLow => {
                self.timer1.latch = with_low(self.timer1.latch, value);
            }
            Register::T1LatchHigh => {
                self.timer1.latch = with_high(self.timer1.latch, value);
                self.flags &= !IFR_T1;
            }
            Register::T1CounterHigh => {
                self.timer1.latch = with_high(self.timer1.latch, value);
                self.timer1.counter = self.timer1.latch;
                self.timer1.hold = true;
                self.timer1.reload = false;
                self.timer1.armed = true;
                self.flags &= !IFR_T1;
                self.lines.pb7 = self.auxiliary & ACR_T1_PB7 == 0;
            }
            Register::T2CounterLow => self.timer2.latch = with_low(self.timer2.latch, value),
            Register::T2CounterHigh => {
                self.timer2.counter = with_high(self.timer2.latch, value);
                self.timer2.hold = true;
                self.timer2.reload = false;
                self.timer2.armed = true;
                self.flags &= !IFR_T2;
            }
            Register::Shift => {
                self.shifter.data = value;
                self.shift_access(true);
            }
            Register::Auxiliary => self.write_auxiliary(value),
            Register::Peripheral => self.write_peripheral(value),
            Register::Flags => self.flags &= !value,
            Register::Enables => {
                if value & IFR_ANY == 0 {
                    self.enables &= !value;
                } else {
                    self.enables |= value & !IFR_ANY;
                }
            }
        }
    }

    /// Quirk 3.
    const fn port_read(&self, port: usize) -> u8 {
        if self.auxiliary & (ACR_LATCH_A << port) != 0 {
            self.latched[port]
        } else {
            self.port_levels(port)
        }
    }

    /// Quirk 16.
    const fn clear_port_flags(&mut self, port: usize) {
        let (first, second) = if port == PORT_A {
            (IFR_CA1, IFR_CA2)
        } else {
            (IFR_CB1, IFR_CB2)
        };
        self.flags &= !first;
        let independent = self.second_mode(port) & 5 == 1;
        if !independent {
            self.flags &= !second;
        }
    }

    /// Quirk 17.
    const fn handshake(&mut self, port: usize) {
        let mode = self.second_mode(port);
        if mode & 6 == 4 {
            self.lines.output[port] = false;
            self.lines.pulse[port] = mode == 5;
        }
    }

    /// Quirks 11 and 12. A read in the middle of a transfer does not start
    /// the count of eight again.
    const fn shift_access(&mut self, write: bool) {
        let mode = self.shift_mode();
        let finished = self.flags & IFR_SHIFT != 0 || !self.shifter.busy;
        if write || finished || !mode.drives_clock() {
            self.shifter.bits = 8;
        }
        if mode.drives_clock() && !self.shifter.busy {
            self.shifter.busy = true;
            self.shifter.start = if mode.uses_clock() { 2 } else { 0 };
        }
        self.flags &= !IFR_SHIFT;
    }

    const fn write_auxiliary(&mut self, value: u8) {
        let old_mode = self.shift_mode();
        let enabled = value & !self.auxiliary;
        let mut port = PORT_A;
        while port <= PORT_B {
            if enabled & (ACR_LATCH_A << port) != 0 {
                self.latched[port] = self.port_levels(port);
            }
            port += 1;
        }
        self.auxiliary = value;

        let mode = self.shift_mode();
        if !(mode.drives_clock() && old_mode.drives_clock()) {
            self.shifter.busy = false;
            self.shifter.start = 0;
            self.shifter.clock = true;
        }
        if !mode.uses_timer() {
            self.timer2.reload = false;
        }
        if mode as u8 != old_mode as u8 && !mode.sends() {
            self.shifter.output = true;
        }
    }

    const fn write_peripheral(&mut self, value: u8) {
        self.peripheral = value;
        let mut port = PORT_A;
        while port <= PORT_B {
            let mode = self.second_mode(port);
            if mode & 6 == 6 {
                self.lines.output[port] = mode & 1 != 0;
            }
            port += 1;
        }
    }
}

const fn with_low(word: u16, low: u8) -> u16 {
    u16::from_le_bytes([low, word.to_le_bytes()[1]])
}

const fn with_high(word: u16, high: u8) -> u16 {
    u16::from_le_bytes([word.to_le_bytes()[0], high])
}
