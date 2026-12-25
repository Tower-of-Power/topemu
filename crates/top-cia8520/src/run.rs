// SPDX-License-Identifier: MPL-2.0
//! Register access and the running parts: timers, event counter and serial
//! register. Quirk numbers refer to the crate header.

use crate::{
    CR_LOAD, CR_RUNMODE, CR_START, CRA_INMODE, CRA_SPMODE, CRB_ALARM, CiaState, ICR_ALARM,
    ICR_FLAG, ICR_SP, ICR_TA, ICR_TB, Register, SerialOutput, TimerBInput,
};

/// Index of timer A in the two-element arrays.
const A: usize = 0;
/// Index of timer B.
const B: usize = 1;

/// Replaces byte `index` (0 is the lowest) of a 24-bit value.
fn with_byte(value: u32, index: usize, byte: u8) -> u32 {
    let mut bytes = value.to_le_bytes();
    bytes[index] = byte;
    u32::from_le_bytes(bytes)
}

impl CiaState {
    /// A processor read. `external` holds the levels the board applies to
    /// ports A and B.
    pub fn read(&mut self, register: Register, external: [u8; 2]) -> u8 {
        match register {
            Register::Pra => self.pins(0, external[0]),
            Register::Prb => self.pins(1, external[1]),
            Register::Ddra => self.direction[0],
            Register::Ddrb => self.direction[1],
            Register::Talo => self.counter[A].to_le_bytes()[0],
            Register::Tahi => self.counter[A].to_le_bytes()[1],
            Register::Tblo => self.counter[B].to_le_bytes()[0],
            Register::Tbhi => self.counter[B].to_le_bytes()[1],
            Register::TodLow => {
                let value = self.tod_read(0);
                self.tod_latched = false;
                value
            }
            Register::TodMid => self.tod_read(1),
            Register::TodHigh => {
                if !self.tod_latched {
                    self.tod_latch = self.tod;
                    self.tod_latched = true;
                }
                self.tod_read(2)
            }
            // What the unconnected select returns is part of `U-4961`.
            Register::Unused => 0,
            Register::Sdr => self.serial,
            Register::Icr => self.read_pending(),
            Register::Cra => self.control[A],
            Register::Crb => self.control[B],
        }
    }

    /// A processor write.
    pub fn write(&mut self, register: Register, value: u8) {
        match register {
            Register::Pra => self.port[0] = value,
            Register::Prb => self.port[1] = value,
            Register::Ddra => self.direction[0] = value,
            Register::Ddrb => self.direction[1] = value,
            Register::Talo => self.write_latch_low(A, value),
            Register::Tahi => self.write_latch_high(A, value),
            Register::Tblo => self.write_latch_low(B, value),
            Register::Tbhi => self.write_latch_high(B, value),
            Register::TodLow => self.tod_write(0, value),
            Register::TodMid => self.tod_write(1, value),
            Register::TodHigh => self.tod_write(2, value),
            Register::Unused => {}
            Register::Sdr => self.write_serial(value),
            Register::Icr => self.write_mask(value),
            Register::Cra => {
                if (self.control[A] ^ value) & CRA_SPMODE != 0 {
                    self.output = SerialOutput::default();
                    self.serial_bits = 0;
                    self.lines.count[1] = true;
                }
                // Bit 7 is not used and reads as zero.
                self.write_control(A, value & 0x7F);
            }
            Register::Crb => self.write_control(B, value),
        }
    }

    /// One `E` clock.
    pub fn clock(&mut self) {
        self.pulse = [false; 2];
        if self.control[A] & CRA_INMODE == 0 {
            self.count(A);
        }
        if TimerBInput::from_control(self.control[B]) == TimerBInput::Clock {
            self.count(B);
        }
    }

    /// A rising edge on the `TOD` pin (quirk 4).
    pub fn tod_edge(&mut self) {
        if self.tod_stopped {
            return;
        }
        self.tod = (self.tod + 1) & 0x00FF_FFFF;
        if self.tod == self.alarm {
            self.pending |= ICR_ALARM;
        }
    }

    /// A falling edge on the `FLAG` pin.
    pub const fn flag_edge(&mut self) {
        self.pending |= ICR_FLAG;
    }

    /// The level the outside drives on `SP`.
    pub const fn set_data_input(&mut self, level: bool) {
        self.lines.data[0] = level;
    }

    /// The level the outside drives on `CNT`.
    pub fn set_count_input(&mut self, level: bool) {
        let before = self.count_line();
        self.lines.count[0] = level;
        self.count_changed(before);
    }

    /// The level of the `CNT` line, both sides combined.
    #[must_use]
    pub const fn count_line(&self) -> bool {
        self.lines.count[0] && (self.lines.count[1] || !self.serial_is_output())
    }

    /// The level of the `SP` line, both sides combined.
    #[must_use]
    pub const fn data_line(&self) -> bool {
        self.lines.data[0] && (self.lines.data[1] || !self.serial_is_output())
    }

    const fn serial_is_output(&self) -> bool {
        self.control[A] & CRA_SPMODE != 0
    }

    fn write_latch_low(&mut self, timer: usize, value: u8) {
        let [_, high] = self.latch[timer].to_le_bytes();
        self.latch[timer] = u16::from_le_bytes([value, high]);
    }

    fn write_latch_high(&mut self, timer: usize, value: u8) {
        let [low, _] = self.latch[timer].to_le_bytes();
        self.latch[timer] = u16::from_le_bytes([low, value]);
        let one_shot = self.control[timer] & CR_RUNMODE != 0;
        if one_shot || self.control[timer] & CR_START == 0 {
            self.counter[timer] = self.latch[timer];
        }
        if one_shot {
            self.start(timer);
        }
    }

    fn write_control(&mut self, timer: usize, value: u8) {
        if value & CR_LOAD != 0 {
            self.counter[timer] = self.latch[timer];
        }
        if value & CR_START != 0 {
            self.start(timer);
        }
        self.control[timer] = value & !CR_LOAD;
    }

    /// Sets the start bit; a timer that was stopped raises its toggle
    /// output (quirk 6).
    fn start(&mut self, timer: usize) {
        if self.control[timer] & CR_START == 0 {
            self.control[timer] |= CR_START;
            self.toggle[timer] = true;
        }
    }

    /// One count of a timer, if it is running (quirk 2).
    fn count(&mut self, timer: usize) {
        if self.control[timer] & CR_START == 0 {
            return;
        }
        if let Some(next) = self.counter[timer].checked_sub(1) {
            self.counter[timer] = next;
            return;
        }
        self.counter[timer] = self.latch[timer];
        self.pulse[timer] = true;
        self.toggle[timer] = !self.toggle[timer];
        if self.control[timer] & CR_RUNMODE != 0 {
            self.control[timer] &= !CR_START;
        }
        if timer == B {
            self.pending |= ICR_TB;
            return;
        }
        self.pending |= ICR_TA;
        match TimerBInput::from_control(self.control[B]) {
            TimerBInput::TimerA => self.count(B),
            TimerBInput::TimerAGated if self.count_line() => self.count(B),
            _ => {}
        }
        self.serial_output_step();
    }

    /// Effects of a change of the `CNT` line (quirks 3 and 7).
    fn count_changed(&mut self, before: bool) {
        if before || !self.count_line() {
            return;
        }
        if !self.serial_is_output() {
            self.shift = (self.shift << 1) | u8::from(self.data_line());
            self.serial_bits += 1;
            if self.serial_bits == 8 {
                self.serial_bits = 0;
                self.serial = self.shift;
                self.pending |= ICR_SP;
            }
        }
        if self.control[A] & CRA_INMODE != 0 {
            self.count(A);
        }
        if TimerBInput::from_control(self.control[B]) == TimerBInput::Count {
            self.count(B);
        }
    }

    fn write_serial(&mut self, value: u8) {
        self.serial = value;
        if self.serial_is_output() {
            if self.output.busy {
                self.output.queued = true;
            } else {
                self.output.busy = true;
                self.shift = value;
                self.serial_bits = 0;
            }
        }
    }

    /// Half a bit of serial output, at a timer A underflow (quirk 7).
    fn serial_output_step(&mut self) {
        if !self.output.busy {
            return;
        }
        let before = self.count_line();
        if self.lines.count[1] {
            self.lines.count[1] = false;
            self.lines.data[1] = self.shift & 0x80 != 0;
            self.shift <<= 1;
            return;
        }
        self.lines.count[1] = true;
        self.serial_bits += 1;
        if self.serial_bits == 8 {
            self.serial_bits = 0;
            self.pending |= ICR_SP;
            self.output.busy = self.output.queued;
            self.output.queued = false;
            if self.output.busy {
                self.shift = self.serial;
            }
        }
        self.count_changed(before);
    }

    fn tod_read(&self, index: usize) -> u8 {
        let value = if self.tod_latched {
            self.tod_latch
        } else {
            self.tod
        };
        value.to_le_bytes()[index]
    }

    /// A write to byte `index` of the event counter or the alarm
    /// (quirk 4).
    fn tod_write(&mut self, index: usize, value: u8) {
        if self.control[B] & CRB_ALARM != 0 {
            self.alarm = with_byte(self.alarm, index, value);
        } else {
            self.tod = with_byte(self.tod, index, value);
            self.tod_stopped = index != 0;
        }
    }
}
