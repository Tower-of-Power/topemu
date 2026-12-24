// SPDX-License-Identifier: MPL-2.0
//! PlayStation serial port (serial interface 1) with nothing attached.
//!
//! # Used in
//!
//! - Every console model, inside the CPU package. The connector on the back
//!   is missing on the last models
//!   ([`crate::ConsoleProfile::serial_port`]); the registers stay.
//!
//! # Overview
//!
//! An asynchronous serial interface, close to the controller port of
//! [`crate::sio0`] but with start and stop bits, two handshake outputs and
//! two handshake inputs \[1] (`doc (psx-spx)`). A cable joins two consoles
//! for games on two screens.
//!
//! This module is the register side for an empty connector: both handshake
//! inputs are off and no byte arrives. Transmission needs the
//! clear-to-send input, so a written byte waits for ever. The cable and the
//! receive queue come with the multi-machine bench (plan decision D16).
//!
//! # Register / port map
//!
//! | Address | Register |
//! |---|---|
//! | `0x1f80_1050` | Data: write a byte to send, read the oldest received byte |
//! | `0x1f80_1054` | Status, read only |
//! | `0x1f80_1058` | Mode |
//! | `0x1f80_105a` | Control |
//! | `0x1f80_105c` | Internal register, not modelled (U-4552) |
//! | `0x1f80_105e` | Baud rate reload value |
//!
//! Status:
//!
//! | Bits | Meaning | Empty connector |
//! |---|---|---|
//! | 0 | Ready for a new byte to send | set until a byte is written |
//! | 1 | Receive queue not empty | 0 |
//! | 2 | Transmitter idle | set until a byte is written |
//! | 3, 4, 5 | Parity error, queue overrun, bad stop bit; sticky | 0 |
//! | 6 | Receive input level | 0 |
//! | 7, 8 | Data-set-ready and clear-to-send inputs | 0 |
//! | 9 | Interrupt request, sticky | |
//! | 10 | Always zero | 0 |
//! | 31..11 | Baud rate timer | reads zero here (U-4552) |
//!
//! Mode:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 1..0 | Reload factor: 0 = stopped, 1 = 1, 2 = 16, 3 = 64 |
//! | 3..2 | Character length: 5, 6, 7 or 8 bits |
//! | 4, 5 | Parity enable; parity type, 0 odd, 1 even |
//! | 7..6 | Stop bits: 1, 1, 1.5 or 2 |
//! | 15..8 | Always zero |
//!
//! Control:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 0, 2 | Transmit enable, receive enable |
//! | 1, 5 | Data-terminal-ready and request-to-send outputs |
//! | 3 | Inverts the transmit output level |
//! | 4 | Write 1 to clear status bits 3, 4, 5 and 9 |
//! | 6 | Write 1 to reset most registers to zero |
//! | 7 | Not known; reads back while the reload factor is not zero |
//! | 9..8 | Receive interrupt when the queue holds 1, 2, 4 or 8 bytes |
//! | 10, 11, 12 | Interrupt enables: transmit, receive, data-set-ready |
//! | 15..13 | Always zero |
//!
//! # Behaviour and quirks
//!
//! 1. A write to the data register clears status bits 0 and 2. They are set
//!    again when the transfer starts and ends, which never happens without
//!    clear-to-send. A second write replaces the waiting byte \[1].
//! 2. Status bit 9 is set while an enabled condition holds. Acknowledging
//!    it while the condition holds sets it again at once \[1].
//! 3. One bit takes the reload value times the factor, with the lowest bit
//!    cleared and a minimum of one factor, in system clocks \[1]. With
//!    factor zero the timer is stopped.
//! 4. The empty receive queue reads as zero \[1].
//! 5. Bit 13 of the control register is documented only for the other
//!    interface. That it does not store here is a `choice`.
//!
//! # Known unknowns
//!
//! - U-4552: status bits 0 and 2 without clear-to-send, the reset bit, the
//!   timer field and the internal register.
//!
//! # References
//!
//! 1. psx-spx, "Serial Interfaces (SIO)",
//!    <https://psx-spx.consoledev.net/serialinterfacessio/>. Community
//!    hardware specification. Confidence: high for the register layout,
//!    medium for the transmit flags.

use top_state::pod_struct;

/// Bus address of the data register.
pub const DATA_ADDRESS: u32 = 0x1f80_1050;
/// Bus address of the status register.
pub const STATUS_ADDRESS: u32 = 0x1f80_1054;
/// Bus address of the mode register.
pub const MODE_ADDRESS: u32 = 0x1f80_1058;
/// Bus address of the control register.
pub const CONTROL_ADDRESS: u32 = 0x1f80_105a;
/// Bus address of the baud rate register.
pub const BAUD_ADDRESS: u32 = 0x1f80_105e;

/// Mode bits that exist on this interface.
const MODE_BITS: u16 = 0x00ff;
/// Control bits that are stored on this interface.
const CONTROL_BITS: u16 = 0x1faf;
/// The control bit that needs a reload factor.
const CONTROL_WITH_FACTOR: u16 = 0x0080;
const CONTROL_ACKNOWLEDGE: u16 = 0x0010;
const CONTROL_RESET: u16 = 0x0040;
const CONTROL_TRANSMIT_INTERRUPT: u16 = 0x0400;

/// The serial port with an empty connector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialPort {
    transmit: u8,
    waiting: bool,
    request: bool,
    mode: u16,
    control: u16,
    baud: u16,
}

pod_struct!(SerialPort {
    1 => transmit: u8, 2 => waiting: bool, 3 => request: bool,
    4 => mode: u16, 5 => control: u16, 6 => baud: u16,
});

impl Default for SerialPort {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialPort {
    /// An interface after reset: every register zero, no byte waiting.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            transmit: 0,
            waiting: false,
            request: false,
            mode: 0,
            control: 0,
            baud: 0,
        }
    }

    /// A read of the data register (note 4).
    #[must_use]
    pub const fn read_data(&self) -> u32 {
        0
    }

    /// A write to the data register (note 1).
    pub const fn write_data(&mut self, value: u8) {
        self.transmit = value;
        self.waiting = true;
    }

    /// The byte that waits for clear-to-send.
    #[must_use]
    pub const fn waiting(&self) -> Option<u8> {
        if self.waiting {
            Some(self.transmit)
        } else {
            None
        }
    }

    /// A read of the status register.
    #[must_use]
    pub const fn read_status(&self) -> u32 {
        let transmit = if self.waiting { 0 } else { 0b101 };
        transmit | ((self.request as u32) << 9)
    }

    /// A read of the mode register.
    #[must_use]
    pub const fn read_mode(&self) -> u16 {
        self.mode
    }

    /// A write to the mode register.
    pub const fn write_mode(&mut self, value: u16) {
        self.mode = value & MODE_BITS;
    }

    /// A read of the control register. The two command bits read as zero
    /// (`choice`).
    #[must_use]
    pub const fn read_control(&self) -> u16 {
        match self.mode & 3 {
            0 => self.control & !CONTROL_WITH_FACTOR,
            _ => self.control,
        }
    }

    /// A write to the control register. A reset clears everything and
    /// ignores the other bits of the same write (`choice`, U-4552).
    pub const fn write_control(&mut self, value: u16) {
        if value & CONTROL_RESET != 0 {
            *self = Self::new();
            return;
        }
        self.control = value & CONTROL_BITS;
        if value & CONTROL_ACKNOWLEDGE != 0 {
            self.request = false;
        }
        if self.control & CONTROL_TRANSMIT_INTERRUPT != 0 && !self.waiting {
            self.request = true;
        }
    }

    /// A read of the baud rate register.
    #[must_use]
    pub const fn read_baud(&self) -> u16 {
        self.baud
    }

    /// A write to the baud rate register.
    pub const fn write_baud(&mut self, value: u16) {
        self.baud = value;
    }

    /// System clocks one bit takes, or `None` while the timer is stopped
    /// (note 3).
    #[must_use]
    pub fn clocks_per_bit(&self) -> Option<u32> {
        let factor = match self.mode & 3 {
            0 => return None,
            1 => 1,
            2 => 16,
            _ => 64,
        };
        Some(((u32::from(self.baud) * factor) & !1).max(factor))
    }

    /// The level of the request to the interrupt controller.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.request
    }
}
