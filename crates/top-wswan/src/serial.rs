// SPDX-License-Identifier: MPL-2.0
//! Serial port registers: port `0xB1` data, port `0xB3` control and status
//! (crate header \[16], `single-source (WSdev)`). 8 data bits, no parity, one
//! byte of buffer each way. The other end of the cable is not modelled here.

pub mod link;

use top_state::Pod;

use crate::timing::{SERIAL_DIVIDER_9600, SERIAL_DIVIDER_38400, SERIAL_DIVIDER_TEST};

/// Line speed, control bit 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Baud {
    B9600,
    B38400,
}

impl Baud {
    /// Processor clocks per bit.
    #[must_use]
    pub const fn divider(self) -> u32 {
        match self {
            Self::B9600 => SERIAL_DIVIDER_9600,
            Self::B38400 => SERIAL_DIVIDER_38400,
        }
    }

    /// Processor clocks per byte on the line: start bit, 8 data bits, stop
    /// bit.
    #[must_use]
    pub const fn byte_clocks(self) -> u32 {
        self.divider() * 10
    }
}

/// Write to port `0xB3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Control(pub u8);

impl Control {
    /// Bit 7.
    #[must_use]
    pub const fn enable(self) -> bool {
        self.0 & 0x80 != 0
    }
    /// Bit 6.
    #[must_use]
    pub const fn baud(self) -> Baud {
        if self.0 & 0x40 == 0 {
            Baud::B9600
        } else {
            Baud::B38400
        }
    }
    /// Bit 5: writing one clears the overrun flag.
    #[must_use]
    pub const fn clear_overrun(self) -> bool {
        self.0 & 0x20 != 0
    }
}

/// Read of port `0xB3`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status(pub u8);

impl Status {
    /// Builds the status byte: bits 7 and 6 mirror the control write, bit 2
    /// send buffer empty, bit 1 overrun, bit 0 a received byte waits.
    #[must_use]
    pub const fn new(
        control: Control,
        send_ready: bool,
        overrun: bool,
        receive_ready: bool,
    ) -> Self {
        Self(
            (control.0 & 0xC0)
                | ((send_ready as u8) << 2)
                | ((overrun as u8) << 1)
                | receive_ready as u8,
        )
    }
    /// Bit 2. While set and the port is enabled, the send interrupt line
    /// holds.
    #[must_use]
    pub const fn send_ready(self) -> bool {
        self.0 & 0x04 != 0
    }
    /// Bit 1.
    #[must_use]
    pub const fn overrun(self) -> bool {
        self.0 & 0x02 != 0
    }
    /// Bit 0. While set and the port is enabled, the receive interrupt line
    /// holds.
    #[must_use]
    pub const fn receive_ready(self) -> bool {
        self.0 & 0x01 != 0
    }
}

/// The port with its two buffers.
///
/// A byte written to the data port leaves the send buffer when its last bit
/// is on the line, and the buffer counts as full until then. A second write
/// before that replaces the byte and starts over. Both are the behaviour of
/// the reference emulator, `single-source (Mesen2)` (U-4378).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Port {
    /// Bits 7 and 6 of the last write to port `0xB3`.
    #[id(1)]
    control: u8,
    #[id(2)]
    send_buffer: u8,
    /// Processor clocks until the byte in the send buffer is out; zero when
    /// the buffer is empty.
    #[id(3)]
    send_clocks: u16,
    #[id(4)]
    receive_buffer: u8,
    /// Bit 0: a received byte waits. Bit 1: overrun. As in port `0xB3`.
    #[id(5)]
    receive_status: u8,
}

impl Default for Port {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Port {
    /// Off, with nothing in either buffer.
    pub const POWER_ON: Self = Self {
        control: 0,
        send_buffer: 0,
        send_clocks: 0,
        receive_buffer: 0,
        receive_status: 0,
    };
}

const RECEIVED: u8 = 0x01;
const OVERRUN: u8 = 0x02;

impl Port {
    /// Write to port `0xB3`.
    pub fn write_control(&mut self, value: u8) {
        self.control = value & 0xC0;
        if Control(value).clear_overrun() {
            self.receive_status &= !OVERRUN;
        }
    }

    /// Read of port `0xB3`. A port that is off does not report room in the
    /// send buffer, `single-source (Mesen2)` (U-4378).
    #[must_use]
    pub const fn status(&self) -> Status {
        Status::new(
            Control(self.control),
            self.send_line(),
            self.receive_status & OVERRUN != 0,
            self.receive_status & RECEIVED != 0,
        )
    }

    /// Write to port `0xB1`. `test_speed` is bit 3 of port `0xA3`. The byte
    /// keeps the speed it starts with (`inferred`).
    pub fn write_data(&mut self, value: u8, test_speed: bool) {
        self.send_buffer = value;
        let clocks = if test_speed {
            SERIAL_DIVIDER_TEST * 10
        } else {
            Control(self.control).baud().byte_clocks()
        };
        self.send_clocks = clocks as u16;
    }

    /// Read of port `0xB1`: the received byte, which empties the buffer
    /// (`inferred` from the receive interrupt, which holds while the buffer
    /// is full and has no other way to end).
    pub fn read_data(&mut self) -> u8 {
        self.receive_status &= !RECEIVED;
        self.receive_buffer
    }

    /// Lets the line run. Returns the byte that finished in this time.
    pub fn advance(&mut self, clocks: u32) -> Option<u8> {
        if self.send_clocks == 0 {
            return None;
        }
        self.send_clocks = u32::from(self.send_clocks).saturating_sub(clocks) as u16;
        (self.send_clocks == 0).then_some(self.send_buffer)
    }

    /// A byte arrives from the other end. A port that is off does not listen,
    /// and a byte that finds the buffer full is lost and sets the overrun
    /// flag (`inferred`, U-4378).
    pub fn receive(&mut self, value: u8) {
        if !Control(self.control).enable() {
            return;
        }
        if self.receive_status & RECEIVED != 0 {
            self.receive_status |= OVERRUN;
        } else {
            self.receive_status |= RECEIVED;
            self.receive_buffer = value;
        }
    }

    /// Level of the send interrupt: on, with room in the send buffer.
    #[must_use]
    pub const fn send_line(&self) -> bool {
        Control(self.control).enable() && self.send_clocks == 0
    }

    /// Level of the receive interrupt: on, with a byte waiting.
    #[must_use]
    pub const fn receive_line(&self) -> bool {
        Control(self.control).enable() && self.receive_status & RECEIVED != 0
    }

    /// Stored control bits (bits 7 and 6 of port `0xB3`).
    #[must_use]
    pub const fn control(&self) -> u8 {
        self.control
    }

    /// Byte last written to the send buffer (port `0xB1`).
    #[must_use]
    pub const fn send_buffer(&self) -> u8 {
        self.send_buffer
    }

    /// Processor clocks remaining until the send buffer empties.
    #[must_use]
    pub const fn send_clocks(&self) -> u16 {
        self.send_clocks
    }

    /// Byte in the receive buffer without clearing the received flag.
    #[must_use]
    pub const fn receive_buffer(&self) -> u8 {
        self.receive_buffer
    }
}
