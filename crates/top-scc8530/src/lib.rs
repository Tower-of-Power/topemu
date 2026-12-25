// SPDX-License-Identifier: MPL-2.0
//! Zilog 8530 serial communications controller (SCC).
//!
//! # Used in
//!
//! A library chip that knows no board. The owner wires the modem lines,
//! passes characters in with [`Scc::receive`] and gets the sent ones from
//! [`Scc::run`]. An owner that connects nothing has a quiet line.
//!
//! # Overview
//!
//! Two channels, A and B, each with a transmitter, a receiver with a buffer
//! of three characters, a baud rate generator and six external conditions.
//! One interrupt output serves both. The register set is that of the NMOS
//! part and its CMOS version `Z85C30` without the frame status buffer.
//! (Official \[1].)
//!
//! This model works with whole characters. It has the length of a character
//! on the line, but not its bits: line coding, clock recovery and check
//! sums are not modelled, and the owner says whether a received character
//! has an error.
//!
//! # Register map
//!
//! Each channel has a data port and a control port. A write to the control
//! port goes to `WR0`, which selects the register for the next access of
//! either channel; after that access the selection is zero again.
//!
//! ```text
//! WR0  command 5-3, register 2-0      RR0  buffers and external status
//! WR1  interrupt and request modes    RR1  errors, all sent
//! WR2  vector (one for the chip)      RR2  vector (B: with status)
//! WR3  receiver                       RR3  pending interrupts (A only)
//! WR4  parity, stop bits, clock mode
//! WR5  transmitter, RTS, DTR
//! WR6  sync character or address
//! WR7  sync character or flag
//! WR8  transmit buffer                RR8  receive buffer
//! WR9  master interrupt, resets (one for the chip)
//! WR10 coding, idle line              RR10 loop and clock status
//! WR11 clock sources
//! WR12 time constant, low             RR12 the same
//! WR13 time constant, high            RR13 the same
//! WR14 baud rate generator, loops
//! WR15 external interrupt enables     RR15 the same
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The commands in `WR0` act at once. "Point high" is one of them, so a
//!    write that selects registers 8 to 15 cannot carry another command.
//! 2. A read of a register that does not exist returns another one: 4 to 7
//!    give 0 to 3, 9 gives 13, 11 gives 15 and 14 gives 10.
//! 3. A pending interrupt exists only while its enable bit is set. The order
//!    is receiver, transmitter, external, with channel A first.
//! 4. The transmit interrupt comes when the buffer becomes empty, not while
//!    it is empty: enabling it does nothing before the first character.
//!    Writing data or the reset command removes it. In the synchronous modes
//!    it comes once more after the check sum.
//! 5. The external conditions share one latch. A change of an enabled one
//!    closes it, and `RR0` shows the enabled ones as they were at that
//!    moment until the reset command opens it. If a condition differs from
//!    the latched state then, the latch closes again at once. Both edges of a
//!    break count even when they are over before the command. For the
//!    underrun bit only the change to one counts.
//! 6. The zero count bit shows the present state and is zero unless enabled
//!    in `WR15`.
//! 7. A character that arrives when the receive buffer is full replaces the
//!    newest one and marks it with an overrun.
//! 8. Overrun and parity errors stay in `RR1` until the error reset command.
//!    Framing error and end of frame belong to the oldest character.
//! 9. In the two receive interrupt modes for DMA ("first character" and
//!    "special condition only") reading a character with a special condition
//!    raises the interrupt and locks the buffer: the character stays there
//!    until the error reset command. In the mode "all characters" nothing
//!    locks.
//! 10. `RR2` of channel B replaces three bits of the vector by the source
//!     with the highest priority: bits 3 to 1, or bits 4 to 6 in the reverse
//!     order. Without a pending interrupt they read as 011 and 110.
//! 11. An acknowledge blocks the same source and the lower ones until the
//!     command "reset highest". With `WR9` bit 5 set a read of `RR2`
//!     acknowledges.
//! 12. The baud rate generator counts from the time constant to zero and
//!     needs one more clock to load it, and two passes make one clock cycle:
//!     a bit lasts `2 * mode * (constant + 2)` clocks. A new constant counts
//!     from the next load on.
//! 13. A disabled transmitter finishes the character on the line and keeps
//!     the buffered one. With "auto enables" `CTS` also stops the
//!     transmitter and `DCD` the receiver.
//! 14. An underrun in the synchronous modes sends the check sum if the
//!     underrun bit was reset before, and sets that bit when the check sum
//!     starts.
//! 15. In local loopback the receiver gets what the transmitter sends and
//!     ignores the line.
//! 16. The modem inputs are active low, and their status bits are one while
//!     the pin is low. This interface speaks of active lines, not of levels.
//!
//! All of these are official \[1].
//!
//! # Known unknowns
//!
//! - `U-5030`: how many clocks pass between an access and its effect, what a
//!   change of the enable bits does to a pending interrupt, and how long the
//!   zero count bit lasts.
//!
//! Not modelled: the frame status buffer of the CMOS part, the additions of
//! the later `Z85230`, SDLC loop mode, auto echo, and the search for sync
//! characters and addresses.
//!
//! # References
//!
//! - \[1] Zilog, *Serial Communication Controllers User's Manual*, 1992:
//!   register access 2.3.4, reset table 2-7, interrupts 2.4.3 to 2.4.9, baud
//!   rate generator 3.2, registers chapter 5.
//! - \[2] MAME, `src/devices/machine/z80scc.cpp`: modem line polarity and
//!   the shared register selection, as a check of \[1].
//!
//! Research provenance: the manufacturer manual.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

#[cfg(test)]
mod tests;

mod access;
mod channel;
mod interrupt;
mod time;

pub use channel::{BaudRate, Channel, External, PhaseLoop, Receiver, Transmitter};
pub use time::ClockInput;

/// Index of channel A.
pub const CHANNEL_A: usize = 0;
/// Index of channel B.
pub const CHANNEL_B: usize = 1;

/// `RR0`: a received character waits.
pub const RR0_RX_AVAILABLE: u8 = 0x01;
/// `RR0`: the baud rate counter is at zero.
pub const RR0_ZERO_COUNT: u8 = 0x02;
/// `RR0`: the transmit buffer is empty.
pub const RR0_TX_EMPTY: u8 = 0x04;
/// `RR0`: `DCD` is active.
pub const RR0_DCD: u8 = 0x08;
/// `RR0`: `SYNC` is active, or the receiver searches for a sync character.
pub const RR0_SYNC_HUNT: u8 = 0x10;
/// `RR0`: `CTS` is active.
pub const RR0_CTS: u8 = 0x20;
/// `RR0`: transmit underrun or end of message.
pub const RR0_UNDERRUN: u8 = 0x40;
/// `RR0`: break or abort on the line.
pub const RR0_BREAK: u8 = 0x80;

/// `RR1`: everything has left the transmitter.
pub const RR1_ALL_SENT: u8 = 0x01;
/// `RR1`: parity error.
pub const RR1_PARITY: u8 = 0x10;
/// `RR1`: receive overrun.
pub const RR1_OVERRUN: u8 = 0x20;
/// `RR1`: framing error, or check sum error in the synchronous modes.
pub const RR1_FRAMING: u8 = 0x40;
/// `RR1`: end of an SDLC frame.
pub const RR1_END_OF_FRAME: u8 = 0x80;

/// Pending interrupt of the external conditions, in the bits of channel B
/// in `RR3`. Channel A has the same three bits [`IP_CHANNEL_A`] higher.
pub const IP_EXTERNAL: u8 = 0x01;
/// Pending interrupt of the transmitter.
pub const IP_TRANSMIT: u8 = 0x02;
/// Pending interrupt of the receiver.
pub const IP_RECEIVE: u8 = 0x04;
/// Shift of the bits of channel A in `RR3`.
pub const IP_CHANNEL_A: u32 = 3;

/// What leaves a transmitter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sent {
    /// One character, without parity.
    Data(u8),
    /// The check sum and the closing flag of a synchronous frame.
    EndOfFrame,
    /// An abort sequence.
    Abort,
}

/// The whole chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scc {
    /// Channels A and B.
    pub channels: [Channel; 2],
    /// Register for the next control access.
    pub pointer: u8,
    /// Interrupt vector, `WR2`.
    pub vector: u8,
    /// Master interrupt control, `WR9`, without the reset commands.
    pub master: u8,
    /// Interrupts under service, in the bits of `RR3`.
    pub in_service: u8,
}

pod_struct!(Scc {
    1 => channels: [Channel; 2],
    2 => pointer: u8 => 0..16,
    3 => vector: u8,
    4 => master: u8 => 0..0x40,
    5 => in_service: u8 => 0..0x40,
});

impl Default for Scc {
    fn default() -> Self {
        Self::new()
    }
}

impl Scc {
    /// The chip after power-on and reset, with no modem line active. Bits
    /// that reset leaves undefined start at zero.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            channels: [Channel::new(); 2],
            pointer: 0,
            vector: 0,
            master: 0,
            in_service: 0,
        }
    }

    /// Whether the chip can have this state. The fields refuse values outside
    /// their ranges when a saved state is read; this is what they cannot see
    /// alone: a clock is left exactly while something is on the line.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.channels.iter().all(|channel| {
            let transmitter = &channel.transmitter;
            (transmitter.phase == channel::PHASE_IDLE) == (transmitter.left == 0)
        })
    }

    /// The reset pins.
    pub const fn reset(&mut self) {
        self.channels[CHANNEL_A].reset(true);
        self.channels[CHANNEL_B].reset(true);
        self.pointer = 0;
        self.master &= 0x03;
        self.in_service = 0;
    }

    /// The `RTS` output is active.
    #[must_use]
    pub const fn rts(&self, channel: usize) -> bool {
        self.channels[channel & 1].rts()
    }

    /// The `DTR` output is active: the register bit, or the transmit request
    /// when `WR14` selects that function.
    #[must_use]
    pub const fn dtr(&self, channel: usize) -> bool {
        self.channels[channel & 1].dtr()
    }

    /// The transmitter holds the line in a break.
    #[must_use]
    pub const fn sends_break(&self, channel: usize) -> bool {
        self.channels[channel & 1].registers[5] & 0x10 != 0
    }

    /// The `W/REQ` output asks for a DMA transfer.
    #[must_use]
    pub const fn request(&self, channel: usize) -> bool {
        self.channels[channel & 1].request()
    }

    /// `CTS` changes; `true` is active.
    pub const fn set_cts(&mut self, channel: usize, active: bool) {
        self.channels[channel & 1].set_line(RR0_CTS, active);
    }

    /// `DCD` changes; `true` is active.
    pub const fn set_dcd(&mut self, channel: usize, active: bool) {
        self.channels[channel & 1].set_line(RR0_DCD, active);
    }

    /// `SYNC` changes; `true` is active.
    pub const fn set_sync(&mut self, channel: usize, active: bool) {
        self.channels[channel & 1].set_line(RR0_SYNC_HUNT, active);
    }

    /// A break or an abort starts or ends on the receive line.
    pub const fn set_break(&mut self, channel: usize, active: bool) {
        self.channels[channel & 1].set_line(RR0_BREAK, active);
    }

    /// A character has arrived whole from the line. `errors` has the bits
    /// [`RR1_PARITY`], [`RR1_FRAMING`] and [`RR1_END_OF_FRAME`] that apply.
    pub const fn receive(&mut self, channel: usize, data: u8, errors: u8) {
        let channel = &mut self.channels[channel & 1];
        if !channel.loops_back() {
            channel.arrive(data, errors);
        }
    }
}
