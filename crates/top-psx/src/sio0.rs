// SPDX-License-Identifier: MPL-2.0
//! PlayStation controller and memory card port (serial interface 0).
//!
//! # Used in
//!
//! - Every console model, inside the CPU package. Both front connectors
//!   and both memory card slots share this one interface.
//!
//! # Overview
//!
//! A synchronous serial interface with the CPU as the clock source. The
//! program selects one of the two front ports, writes a byte, and the
//! interface shifts it out while it shifts a byte in from the selected
//! device. The device pulls an acknowledge line low when it has more to
//! say; that line can raise an interrupt. Received bytes go to a queue of
//! eight \[1].
//!
//! The board calls [`ControllerPort::start`] after each register write and
//! after each byte, passes time with [`ControllerPort::step`], and when that
//! reports the end of a byte it asks the attached device for its answer and
//! calls [`ControllerPort::finish`]. The devices drive the acknowledge line
//! and own its timing (U-4550).
//!
//! Evidence label: `doc (psx-spx)` is the community hardware
//! specification \[1], read in full for this module. Lines marked
//! `choice` are this module's reading where the document is silent.
//!
//! # Register / port map
//!
//! | Address | Register |
//! |---|---|
//! | `0x1f80_1040` | Data: write a byte to send, read the oldest received byte |
//! | `0x1f80_1044` | Status, read only |
//! | `0x1f80_1048` | Mode |
//! | `0x1f80_104a` | Control |
//! | `0x1f80_104e` | Baud rate reload value |
//!
//! Status:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 0 | Ready for a new byte to send |
//! | 1 | Receive queue not empty |
//! | 2 | Transmitter idle |
//! | 3 | Receive parity error, sticky |
//! | 4..6, 8 | Always zero on this interface |
//! | 7 | Acknowledge input is low (asserted) |
//! | 9 | Interrupt request, sticky |
//! | 10 | Always zero |
//! | 31..11 | Baud rate timer |
//!
//! Mode:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 1..0 | Reload factor: 0 and 1 = 1, 2 = 16, 3 = 64 |
//! | 3..2 | Character length: 5, 6, 7 or 8 bits |
//! | 4 | Parity enable |
//! | 5 | Parity type: 0 odd, 1 even |
//! | 7..6 | Always zero on this interface |
//! | 8 | Clock polarity: 0 high when idle, 1 low when idle |
//! | 15..9 | Always zero |
//!
//! Control:
//!
//! | Bits | Meaning |
//! |---|---|
//! | 0 | Transmit enable |
//! | 1 | Select: drives the select line of the chosen port low |
//! | 2 | Force the reception of one byte; cleared after a byte arrives |
//! | 4 | Write 1 to clear status bits 3 and 9 |
//! | 6 | Write 1 to reset most registers to zero |
//! | 9..8 | Receive interrupt when the queue holds 1, 2, 4 or 8 bytes |
//! | 10 | Interrupt enable: ready for a byte, or idle |
//! | 11 | Interrupt enable: receive queue level |
//! | 12 | Interrupt enable: acknowledge input |
//! | 13 | Port: 0 first, 1 second |
//! | 15..14 | Always zero |
//!
//! # Behaviour and quirks
//!
//! 1. **Start of a transfer.** A written byte is sent when transmit
//!    enable is set. The value of transmit enable is also latched by the
//!    write, so a byte written while it was set is sent even if the bit
//!    is cleared before the shift starts.
//! 2. **Transmit flags.** A write to the data register clears status bits
//!    0 and 2. Bit 0 is set again when the transfer starts, bit 2 when
//!    the last transfer ends. A second write before the start replaces
//!    the waiting byte.
//! 3. **Reception.** A byte is stored while the select bit is set, or
//!    once when control bit 2 is set.
//! 4. **Receive queue.** Eight bytes. A byte that arrives is stored in
//!    every free entry, so reads past the last byte repeat it until the
//!    eighth entry has moved out, and return zero after that. A byte that
//!    arrives when the queue is full replaces the newest entry. The
//!    overrun flag does not exist on this interface. A 16-bit read shows
//!    two entries and removes one; a 32-bit read shows and removes four.
//! 5. **Bit rate.** One bit takes the reload value times the factor, with
//!    the lowest bit cleared and a minimum of one, in system clocks. The
//!    usual reload value `0x0088` with factor 1 gives 136 clocks per bit.
//!    A byte takes eight bits from its start; the bit time is read once, at
//!    the start (`choice`).
//! 6. **Interrupt.** Status bit 9 is set while an enabled condition holds
//!    and stays set until control bit 4 is written. If the condition
//!    still holds at that moment the bit is set again at once. The
//!    interrupt controller sees the bit as an edge.
//! 7. **Bit timer.** A 21-bit timer in the status counts down on every
//!    clock. It is loaded with half the bit time when the baud rate is
//!    written and when it reaches zero. A reload value of zero stops it
//!    (`choice`, U-4551). A byte does not wait for it (`choice`, as in the
//!    reference emulator \[2]).
//! 8. **Settings in use.** Every documented device expects 8-bit
//!    characters, no parity and the clock high when idle.
//!
//! # Known unknowns
//!
//! - U-4550: acknowledge timing per device (research notes).
//! - U-4551: which registers the reset bit clears and the timer field of
//!   the status.
//!
//! # References
//!
//! 1. psx-spx, "Serial Interfaces (SIO)",
//!    <https://psx-spx.consoledev.net/serialinterfacessio/>. Community
//!    hardware specification. Confidence: high for the register layout;
//!    medium for the transmit flag sequence, which the document describes
//!    from observation.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/frontio.c:785-828`.
//!    Read for behaviour.

use top_state::pod_struct;

/// Bus address of the data register.
pub const DATA_ADDRESS: u32 = 0x1f80_1040;
/// Bus address of the status register.
pub const STATUS_ADDRESS: u32 = 0x1f80_1044;
/// Bus address of the mode register.
pub const MODE_ADDRESS: u32 = 0x1f80_1048;
/// Bus address of the control register.
pub const CONTROL_ADDRESS: u32 = 0x1f80_104a;
/// Bus address of the baud rate register.
pub const BAUD_ADDRESS: u32 = 0x1f80_104e;
/// Bytes the receive queue holds.
pub const RECEIVE_SIZE: usize = 8;
/// The reload value software normally writes.
pub const USUAL_BAUD: u16 = 0x0088;

/// Mode bits that exist on this interface.
const MODE_BITS: u16 = 0x013f;
/// Control bits that are stored on this interface. That the bits
/// documented for the other serial interface (3, 5 and 7) do not store is
/// a `choice`.
const CONTROL_BITS: u16 = 0x3f07;

/// Bits of the control register.
pub mod control {
    /// Transmit enable.
    pub const TRANSMIT: u16 = 0x0001;
    /// Drive the select line of the chosen port.
    pub const SELECT: u16 = 0x0002;
    /// Receive one byte without select.
    pub const RECEIVE_ONCE: u16 = 0x0004;
    /// Clear the sticky status bits.
    pub const ACKNOWLEDGE: u16 = 0x0010;
    /// Reset the interface.
    pub const RESET: u16 = 0x0040;
    /// Interrupt when ready for a byte or idle.
    pub const TRANSMIT_INTERRUPT: u16 = 0x0400;
    /// Interrupt on the receive queue level.
    pub const RECEIVE_INTERRUPT: u16 = 0x0800;
    /// Interrupt on the acknowledge input.
    pub const ACKNOWLEDGE_INTERRUPT: u16 = 0x1000;
    /// Second port.
    pub const PORT: u16 = 0x2000;
}

/// The controller and memory card interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate latch of the hardware"
)]
pub struct ControllerPort {
    transmit: u8,
    /// The byte that is shifting, or was last.
    sending: u8,
    transmit_waiting: bool,
    transmit_latched: bool,
    transmit_ready: bool,
    transmit_idle: bool,
    shifting: bool,
    receive: [u8; RECEIVE_SIZE],
    receive_count: u8,
    acknowledge: bool,
    request: bool,
    mode: u16,
    control: u16,
    baud: u16,
    /// The bit timer (note 7).
    timer: u32,
    /// Clocks until the byte that is shifting has ended.
    left: u32,
}

pod_struct!(ControllerPort {
    1 => transmit: u8, 2 => transmit_waiting: bool, 3 => transmit_latched: bool,
    4 => transmit_ready: bool, 5 => transmit_idle: bool, 6 => shifting: bool,
    7 => receive: [u8; RECEIVE_SIZE], 8 => receive_count: u8, 9 => acknowledge: bool,
    10 => request: bool, 11 => mode: u16, 12 => control: u16, 13 => baud: u16,
    14 => timer: u32 => 0 .. 0x20_0000, 15 => left: u32, 16 => sending: u8,
});

impl Default for ControllerPort {
    fn default() -> Self {
        Self::new()
    }
}

impl ControllerPort {
    /// An interface after reset: nothing waiting, transmitter ready and
    /// idle, every register zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            transmit: 0,
            sending: 0,
            transmit_waiting: false,
            transmit_latched: false,
            transmit_ready: true,
            transmit_idle: true,
            shifting: false,
            receive: [0; RECEIVE_SIZE],
            receive_count: 0,
            acknowledge: false,
            request: false,
            mode: 0,
            control: 0,
            baud: 0,
            timer: 0,
            left: 0,
        }
    }

    /// An 8-bit read of the data register: the oldest received byte
    /// (note 4).
    pub fn read_data(&mut self) -> u8 {
        let value = self.receive[0];
        self.receive.copy_within(1.., 0);
        self.receive[RECEIVE_SIZE - 1] = 0;
        self.receive_count = self.receive_count.saturating_sub(1);
        value
    }

    /// A 16-bit read of the data register (note 4).
    pub fn read_data_half(&mut self) -> u16 {
        let next = self.receive[1];
        u16::from_le_bytes([self.read_data(), next])
    }

    /// A 32-bit read of the data register (note 4).
    pub fn read_data_word(&mut self) -> u32 {
        u32::from_le_bytes([(); 4].map(|()| self.read_data()))
    }

    /// A write to the data register (notes 1 and 2).
    pub fn write_data(&mut self, value: u8) {
        self.transmit = value;
        self.transmit_waiting = true;
        self.transmit_latched = self.control & control::TRANSMIT != 0;
        self.transmit_ready = false;
        self.transmit_idle = false;
    }

    /// A read of the status register.
    #[must_use]
    pub fn read_status(&self) -> u32 {
        u32::from(self.transmit_ready)
            | (u32::from(self.receive_count > 0) << 1)
            | (u32::from(self.transmit_idle) << 2)
            | (u32::from(self.acknowledge) << 7)
            | (u32::from(self.request) << 9)
            | (self.timer << 11)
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
        self.control
    }

    /// A write to the control register.
    ///
    /// A reset returns every register and flag to its reset value and
    /// ignores the other bits of the same write (`choice`, U-4551). The
    /// level of the acknowledge input is not a register and is kept.
    pub fn write_control(&mut self, value: u16) {
        if value & control::RESET != 0 {
            let acknowledge = self.acknowledge;
            *self = Self::new();
            self.acknowledge = acknowledge;
            return;
        }
        self.control = value & CONTROL_BITS;
        if value & control::ACKNOWLEDGE != 0 {
            self.request = false;
        }
        self.update_request();
    }

    /// A read of the baud rate register.
    #[must_use]
    pub const fn read_baud(&self) -> u16 {
        self.baud
    }

    /// A write to the baud rate register.
    pub const fn write_baud(&mut self, value: u16) {
        self.baud = value;
        self.timer = self.reload();
    }

    /// The reload factor the mode register selects.
    #[must_use]
    pub const fn factor(&self) -> u32 {
        match self.mode & 3 {
            2 => 16,
            3 => 64,
            _ => 1,
        }
    }

    /// The value the bit timer starts from (note 7).
    const fn reload(&self) -> u32 {
        (self.baud as u32 * self.factor()) >> 1
    }

    /// System clocks until the byte that is shifting ends, if there is one.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.shifting { Some(self.left) } else { None }
    }

    /// Lets time pass. Returns `true` when a byte has ended; the board then
    /// calls [`ControllerPort::finish`]. A step must not be longer than
    /// [`ControllerPort::wait`].
    #[must_use]
    pub const fn step(&mut self, clocks: u32) -> bool {
        let reload = self.reload();
        if clocks < self.timer {
            self.timer -= clocks;
        } else if reload > 0 {
            self.timer = reload - (clocks - self.timer) % reload;
        } else {
            self.timer = 0;
        }
        self.left = self.left.saturating_sub(clocks);
        self.shifting && self.left == 0
    }

    /// System clocks one bit takes (note 5).
    #[must_use]
    pub fn clocks_per_bit(&self) -> u32 {
        ((u32::from(self.baud) * self.factor()) & !1).max(1)
    }

    /// The port whose select line is driven: `Some(0)` or `Some(1)`, or
    /// `None` while the select bit is clear.
    #[must_use]
    pub fn selected(&self) -> Option<u8> {
        if self.control & control::SELECT == 0 {
            return None;
        }
        Some(u8::from(self.control & control::PORT != 0))
    }

    /// The level of the request to the interrupt controller.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.request
    }

    /// Starts shifting the waiting byte if the conditions of note 1 hold,
    /// and returns it. Returns `None` when there is nothing to send, when
    /// a byte is still shifting or when transmission is not enabled.
    pub fn start(&mut self) -> Option<u8> {
        if self.shifting || !self.transmit_waiting {
            return None;
        }
        if self.control & control::TRANSMIT == 0 && !self.transmit_latched {
            return None;
        }
        self.transmit_waiting = false;
        self.transmit_latched = false;
        self.shifting = true;
        self.sending = self.transmit;
        self.left = self.clocks_per_bit() * 8;
        self.transmit_ready = true;
        self.update_request();
        Some(self.transmit)
    }

    /// The byte that is shifting. A later write does not change it.
    #[must_use]
    pub const fn sending(&self) -> u8 {
        self.sending
    }

    /// Ends the shift started by [`ControllerPort::start`]. `received` is
    /// the byte the device sent, `0xff` when no device answers.
    pub fn finish(&mut self, received: u8) {
        if !self.shifting {
            return;
        }
        self.shifting = false;
        self.transmit_idle = !self.transmit_waiting;
        if self.control & (control::SELECT | control::RECEIVE_ONCE) != 0 {
            self.push(received);
            self.control &= !control::RECEIVE_ONCE;
        }
        self.update_request();
    }

    /// Sets the level of the acknowledge input: `true` while a device
    /// pulls the line low.
    pub fn set_acknowledge(&mut self, asserted: bool) {
        self.acknowledge = asserted;
        self.update_request();
    }

    /// Stores a received byte (note 4).
    fn push(&mut self, value: u8) {
        let count = usize::from(self.receive_count).min(RECEIVE_SIZE - 1);
        self.receive[count..].fill(value);
        self.receive_count = (count + 1) as u8;
    }

    /// Sets the sticky request bit while an enabled condition holds
    /// (note 6).
    fn update_request(&mut self) {
        let level = 1u8 << ((self.control >> 8) & 3);
        let transmit = self.control & control::TRANSMIT_INTERRUPT != 0
            && (self.transmit_ready || self.transmit_idle);
        let receive = self.control & control::RECEIVE_INTERRUPT != 0 && self.receive_count >= level;
        let acknowledge = self.control & control::ACKNOWLEDGE_INTERRUPT != 0 && self.acknowledge;
        if transmit || receive || acknowledge {
            self.request = true;
        }
    }
}
