// SPDX-License-Identifier: MPL-2.0
//! INTBACK: the status block and the collection of peripheral data. The rules
//! are in the crate header, quirks 5, 6 and 11 to 13.

#![allow(
    clippy::verbose_bit_mask,
    reason = "the masks name the status bits of the registers"
)]

use crate::port::{Ports, TH, TL, TR};
use crate::{Area, Command, Effect, INTBACK_BREAK, INTBACK_CONTINUE, Inputs, OREGS, SmpcState};

/// Times in SMPC clock periods (4 MHz). Reading of \[3], U-4850.
pub mod time {
    /// From the command write to its decoding.
    pub const DECODE: u32 = 92;
    /// Before the first port, and before each port.
    pub const START: u32 = 120;
    pub const PORT: u32 = 380;
    /// From a change of the select lines to the read of the data pins.
    pub const SETTLE: u32 = 50;
    /// Control pad: from the last read to the first result.
    pub const PAD: u32 = 30;
    /// For each four bits put in an output register.
    pub const NIBBLE: u32 = 21;
    pub const PORT_END: u32 = 26;
    /// To end a collection that was stopped.
    pub const STOP: u32 = 87;
    /// How long before the vertical blank an optimised collection should be
    /// ready.
    pub const MARGIN: u32 = 5000;
}

/// Where the program of the SMPC is. The values are saved.
pub(crate) mod step {
    pub const IDLE: u8 = 0;
    /// A command runs until `remaining` is 0.
    pub const COMMAND: u8 = 1;
    /// The status block is out; waits for continue or break.
    pub const FIRST_REQUEST: u8 = 2;
    /// Waits for the end of the vertical blank.
    pub const BLANK_END: u8 = 3;
    pub const START: u8 = 4;
    pub const PORT: u8 = 5;
    /// The two reads that identify a device.
    pub const IDENTIFY_1: u8 = 6;
    pub const IDENTIFY_2: u8 = 7;
    /// The two other reads of a control pad.
    pub const PAD_1: u8 = 8;
    pub const PAD_2: u8 = 9;
    /// The two halves of a byte with handshake.
    pub const HIGH: u8 = 10;
    pub const LOW: u8 = 11;
    pub const OUTPUT: u8 = 12;
    /// The output registers are full; waits for continue or break.
    pub const REQUEST: u8 = 13;
    pub const PORT_END: u8 = 14;
    pub const STOPPED: u8 = 15;
}

/// What the byte that comes in with handshake is.
pub(crate) mod expect {
    pub const FIRST: u8 = 0;
    pub const TAP: u8 = 1;
    pub const DEVICE: u8 = 2;
    pub const DATA: u8 = 3;
}

/// Most bytes one device adds to the results: port status, identifier and 15
/// data bytes.
pub(crate) const RESULT_BYTES: usize = 17;
/// Four-bit halves in the output registers.
const POSITIONS: u8 = 64;

/// The outcome of one step of the program.
pub(crate) enum Next {
    /// Go on after `remaining` periods.
    Run,
    /// Nothing happens before a signal from outside changes.
    Wait,
    Effect(Effect),
}

/// The four-bit device type from two reads of the data pins: each bit is two
/// neighbouring pins or-ed.
pub(crate) const fn device_type(high: u8, low: u8) -> u8 {
    const fn pairs(pins: u8) -> u8 {
        ((pins >> 3 | pins >> 2) & 1) << 1 | (pins >> 1 | pins) & 1
    }
    pairs(high) << 2 | pairs(low)
}

impl SmpcState {
    /// Mode of a port, IREG1 bits 5..4 and 7..6, as a value.
    const fn port_mode(&self, port: u8) -> u8 {
        self.ireg[1] >> (4 + 2 * port) & 3
    }

    fn go(&mut self, step: u8, after: u32) -> Next {
        self.step = step;
        self.remaining = after;
        Next::Run
    }

    /// Set TH and TR of the current port as outputs.
    fn select(&mut self, lines: u8, ports: &mut impl Ports) {
        let port = usize::from(self.port);
        self.own_ddr[port] = TH | TR;
        self.own_pdr[port] = lines;
        self.drive(port, ports);
    }

    fn select_and_go(&mut self, lines: u8, step: u8, ports: &mut impl Ports) -> Next {
        self.select(lines, ports);
        self.go(step, time::SETTLE)
    }

    fn release(&mut self, port: u8, ports: &mut impl Ports) {
        let port = usize::from(port);
        self.own_ddr[port] = 0;
        self.drive(port, ports);
    }

    pub(crate) fn finish(&mut self) {
        self.step = step::IDLE;
        self.busy = false;
    }

    fn data_pins(&self) -> u8 {
        self.pins[usize::from(self.port)] & 0xF
    }

    /// A peripheral collection is under way, or waits for software.
    const fn collecting(&self) -> bool {
        self.step >= step::FIRST_REQUEST && self.step < step::STOPPED
    }

    /// The decoded INTBACK command: the status block if it is wanted.
    pub(crate) fn start_intback(&mut self, area: Area, inputs: Inputs) -> Next {
        let peripheral_data = self.ireg[1] & 0x08 != 0;
        self.sr &= !0x20;
        self.next_continue = true;
        self.step = step::BLANK_END;
        if self.ireg[0] & 0xF == 0 {
            if !peripheral_data {
                self.finish();
            }
            return Next::Run;
        }
        self.oreg[0] = u8::from(self.clock_set) << 7 | u8::from(!self.reset_enabled) << 6;
        self.oreg[1..8].copy_from_slice(&self.clock);
        self.oreg[8] = inputs.cartridge & 3;
        self.oreg[9] = area as u8;
        self.oreg[10] = 0x3E | u8::from(inputs.dots_352) << 6 | u8::from(!inputs.sound_reset);
        self.oreg[11] = u8::from(!inputs.cd_reset) << 6;
        self.oreg[12..16].copy_from_slice(&self.memory);
        self.sr = self.sr & 0x10 | 0x4F | u8::from(peripheral_data) << 5;
        if peripheral_data {
            self.step = step::FIRST_REQUEST;
        } else {
            self.finish();
        }
        Next::Effect(Effect::SystemManagerInterrupt)
    }

    /// Software asked for the next pass.
    fn take_continue(&mut self) -> bool {
        let asked = (self.ireg[0] & INTBACK_CONTINUE != 0) == self.next_continue;
        if asked {
            self.next_continue = !self.next_continue;
        }
        asked
    }

    /// The status register and the interrupt of a pass.
    fn report(&mut self, more: bool) -> Next {
        self.sr = 0x80
            | u8::from(self.passes < 2) << 6
            | u8::from(more) << 5
            | self.sr & 0x10
            | self.ireg[1] >> 4;
        Next::Effect(Effect::SystemManagerInterrupt)
    }

    fn next_port(&mut self) -> Next {
        self.port += 1;
        self.go(step::PORT, if self.port < 2 { time::PORT } else { 0 })
    }

    /// Read a byte with handshake: `kind` is one of [`expect`].
    fn receive(&mut self, kind: u8, ports: &mut impl Ports) -> Next {
        self.expect = kind;
        self.select_and_go(0, step::HIGH, ports)
    }

    fn put(&mut self, byte: u8) {
        self.result[usize::from(self.filled)] = byte;
        self.filled += 1;
    }

    /// A device answered with its identifier.
    fn device(&mut self, identifier: u8, ports: &mut impl Ports) -> Next {
        if self.tap == 0 {
            self.put(self.port_status);
        }
        self.put(identifier);
        self.data_left = if identifier >> 4 == 0xF {
            0
        } else {
            identifier & 0xF
        };
        self.data_or_output(ports)
    }

    fn data_or_output(&mut self, ports: &mut impl Ports) -> Next {
        if self.data_left == 0 {
            self.go(step::OUTPUT, 0)
        } else {
            self.receive(expect::DATA, ports)
        }
    }

    fn accept(&mut self, ports: &mut impl Ports) -> Next {
        let byte = self.received;
        match self.expect {
            expect::FIRST => {
                // The mouse answers with the type of a Mega Drive device.
                let identifier = if self.kind == 3 { 0xE3 } else { byte };
                if identifier >> 4 == 4 {
                    self.port_status = identifier << 4;
                    self.receive(expect::TAP, ports)
                } else {
                    self.device(identifier, ports)
                }
            }
            expect::TAP => {
                // Only the first half carries data: the number of taps.
                self.port_status |= byte >> 4;
                if self.port_status & 0xF == 0 {
                    return self.go(step::PORT_END, time::PORT_END);
                }
                self.receive(expect::DEVICE, ports)
            }
            expect::DEVICE => self.device(byte, ports),
            _ => {
                self.put(byte);
                self.data_left -= 1;
                self.data_or_output(ports)
            }
        }
    }

    /// Put the next four bits of the results in the output registers.
    fn put_out(&mut self) -> Next {
        let byte = self.result[usize::from(self.sent / 2)];
        let high = self.sent & 1 == 0;
        let nibble = if high { byte >> 4 } else { byte & 0xF };
        if self.position == 0 {
            self.passes = self.passes.saturating_add(1);
        }
        let register = &mut self.oreg[usize::from(self.position / 2)];
        *register = if self.position & 1 == 0 {
            *register & 0x0F | nibble << 4
        } else {
            *register & 0xF0 | nibble
        };
        self.position = (self.position + 1) % POSITIONS;
        self.sent += 1;
        self.go(step::OUTPUT, time::NIBBLE)
    }

    fn output(&mut self, ports: &mut impl Ports) -> Next {
        if self.sent < 2 * self.filled {
            if self.position == 0 && self.passes > 0 {
                self.step = step::REQUEST;
                return self.report(true);
            }
            return self.put_out();
        }
        self.sent = 0;
        self.filled = 0;
        self.tap += 1;
        if self.tap < self.port_status & 0xF {
            self.receive(expect::DEVICE, ports)
        } else {
            self.go(step::PORT_END, time::PORT_END)
        }
    }

    fn identified(&mut self, ports: &mut impl Ports) -> Next {
        self.reads[1] = self.data_pins();
        self.kind = device_type(self.reads[0], self.reads[1]);
        self.tap = 0;
        self.filled = 0;
        self.sent = 0;
        self.port_status = 0xF1;
        match self.kind {
            0xB => self.select_and_go(TH, step::PAD_1, ports),
            0x3 | 0x5 => self.receive(expect::FIRST, ports),
            kind => {
                // Nothing there, or a device that the SMPC does not know.
                self.port_status = kind << 4;
                self.put(self.port_status);
                self.go(step::OUTPUT, 0)
            }
        }
    }

    /// One step of a peripheral collection.
    pub(crate) fn collect(&mut self, ports: &mut impl Ports) -> Next {
        if self.blank_pending && self.collecting() {
            return self.go(step::STOPPED, time::STOP);
        }
        let acknowledge = self.pins[usize::from(self.port & 1)] & TL != 0;
        match self.step {
            step::FIRST_REQUEST | step::REQUEST => {
                let first = self.step == step::FIRST_REQUEST;
                let stop = self.ireg[0] & INTBACK_BREAK != 0;
                if !first && stop {
                    self.go(step::STOPPED, time::STOP)
                } else if self.take_continue() {
                    if first {
                        self.go(step::BLANK_END, 0)
                    } else {
                        self.put_out()
                    }
                } else if stop {
                    self.go(step::STOPPED, time::STOP)
                } else {
                    Next::Wait
                }
            }
            step::BLANK_END => {
                if self.blank {
                    return Next::Wait;
                }
                let optimised = self.ireg[1] & 0x02 == 0;
                let start = if optimised { self.start_at } else { 0 };
                self.start_at = 0;
                self.collection_time = 0;
                self.go(step::START, start.saturating_sub(self.frame_time))
            }
            step::START => {
                self.started_at = self.frame_time;
                self.passes = 0;
                self.position = 0;
                self.port = 0;
                self.go(step::PORT, time::START + time::PORT)
            }
            step::PORT if self.port > 1 => {
                self.port = 0;
                self.finish();
                if self.ireg[1] & 0x02 == 0 {
                    self.collection_time = self.frame_time.saturating_sub(self.started_at);
                }
                self.report(false)
            }
            step::PORT if self.port_mode(self.port) & 2 != 0 => self.next_port(),
            step::PORT => self.select_and_go(TH | TR, step::IDENTIFY_1, ports),
            step::IDENTIFY_1 => {
                self.reads[0] = self.data_pins();
                self.select_and_go(TR, step::IDENTIFY_2, ports)
            }
            step::IDENTIFY_2 => self.identified(ports),
            step::PAD_1 => {
                self.received = self.data_pins();
                self.select_and_go(0, step::PAD_2, ports)
            }
            step::PAD_2 => {
                let last = self.data_pins();
                for byte in [
                    self.port_status,
                    0x02,
                    self.reads[1] << 4 | self.received,
                    last << 4 | self.reads[0] | 7,
                ] {
                    self.put(byte);
                }
                self.go(step::OUTPUT, time::PAD)
            }
            step::HIGH if !acknowledge => {
                self.received = self.data_pins() << 4;
                self.select_and_go(TR, step::LOW, ports)
            }
            step::LOW if acknowledge => {
                self.received |= self.data_pins();
                self.accept(ports)
            }
            // The device has not answered yet.
            step::HIGH | step::LOW => Next::Wait,
            step::OUTPUT => self.output(ports),
            step::PORT_END => {
                self.release(self.port, ports);
                self.next_port()
            }
            _ => {
                self.port = 0;
                self.release(0, ports);
                self.release(1, ports);
                self.finish();
                Next::Run
            }
        }
    }

    /// The start of a vertical blank: when the next optimised collection
    /// should begin, counted from the blank.
    pub(crate) fn begin_frame(&mut self) {
        self.start_at = if self.collection_time == 0 {
            0
        } else {
            self.frame_time
                .saturating_sub(self.collection_time + time::MARGIN)
        };
        self.frame_time = 0;
        self.blank_pending = self.step != step::IDLE;
    }

    /// The ranges that the program relies on.
    pub(crate) fn program_valid(&self) -> bool {
        let receiving = matches!(self.step, step::HIGH | step::LOW);
        self.step <= step::STOPPED
            && self.port <= 2
            && (self.port < 2 || self.step == step::PORT)
            && self.position < POSITIONS
            && self.expect <= expect::DATA
            && self.tap <= 15
            && (self.data_left > 0 || self.expect != expect::DATA || !receiving)
            && usize::from(self.filled) + usize::from(self.data_left) <= RESULT_BYTES
            && self.sent <= 2 * self.filled
    }
}

/// Time until the first result of `command`.
pub(crate) fn duration(command: Option<Command>, ireg0: u8, durations: &[u32; 16]) -> u32 {
    match command {
        Some(Command::Intback) if ireg0 & 0xF == 0 => time::DECODE,
        Some(command) => durations[command.index()].max(1),
        None => time::DECODE,
    }
}

const _: () = assert!(OREGS * 2 == POSITIONS as usize);
