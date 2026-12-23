// SPDX-License-Identifier: MPL-2.0
//! Serial port registers: port `0xB1` data, port `0xB3` control and status
//! (crate header \[16], `single-source (WSdev)`). 8 data bits, no parity, one
//! byte of buffer each way.

use crate::timing::{SERIAL_DIVIDER_9600, SERIAL_DIVIDER_38400};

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
