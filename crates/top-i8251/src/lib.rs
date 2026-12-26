// SPDX-License-Identifier: MPL-2.0
//! # `Intel` 8251A programmable communication interface
//!
//! ## Used in
//!
//! No machine instantiates it today. It was written for the serial port of the
//! Fujitsu FM Towns computers. The FM Towns Marty console has no such port
//! (U-4759), so this chip is no part of it.
//!
//! ## Overview
//!
//! A serial interface with a double-buffered transmitter and receiver and
//! four modem-control lines. This crate models the asynchronous mode. The
//! synchronous mode is **not implemented**: its mode word and sync
//! characters are accepted in order, and nothing is then transferred.
//!
//! Time enters only as clock counts: [`I8251::clock_tx`] counts periods of
//! `TxC` and [`I8251::clock_rx`] periods of `RxC`. The `CLK` input and the
//! delays measured in it are not modelled.
//!
//! ## Register map
//!
//! `C/D` selects control/status (1) or data (0). Official \[1] "Read/Write
//! Control Logic"; the bit layouts are from \[2] Figures 5 to 7 and \[1]
//! "Command Instruction", "Status Read Definition".
//!
//! | Access | `C/D` | Function |
//! |---|---|---|
//! | write data | 0 | transmit buffer |
//! | read data | 0 | receive buffer |
//! | write control | 1 | mode, sync characters, then commands |
//! | read status | 1 | status |
//!
//! | Word | D7 | D6 | D5 | D4 | D3 | D2 | D1 | D0 |
//! |---|---|---|---|---|---|---|---|---|
//! | mode, async | stop 1 | stop 0 | even | parity | length 1 | length 0 | rate 1 | rate 0 |
//! | mode, sync | single | external | even | parity | length 1 | length 0 | 0 | 0 |
//! | command | hunt | reset | RTS | error reset | break | `RxE` | DTR | `TxEN` |
//! | status | DSR | break | FE | OE | PE | `TxE` | `RxRDY` | `TxRDY` |
//!
//! | Field | 00 | 01 | 10 | 11 |
//! |---|---|---|---|---|
//! | rate | sync mode | clock x1 | clock x16 | clock x64 |
//! | length | 5 bits | 6 bits | 7 bits | 8 bits |
//! | stop | not valid | 1 bit | 1.5 bits | 2 bits |
//!
//! ## Behaviour and quirks
//!
//! 1. **Write sequence.** After a reset the first control write is the mode
//!    word; in synchronous mode one or two sync characters follow; every
//!    later control write is a command. Official \[1] "Programming".
//! 2. **Reset.** The reset pin and command bit 6 both return the chip to the
//!    idle state that waits for a mode word. Official \[1] "RESET". That
//!    both abort characters in flight, clear both data buffers, and that the
//!    other bits of a reset command have no effect, is inferred.
//! 3. **Frame.** A start bit (low), the data bits from the least significant,
//!    the parity bit if enabled, and the stop time (high). Unused high bits
//!    of a short character are dropped on transmit and read as zero.
//!    Official \[1] "Asynchronous Mode". Stop time is rounded down to whole
//!    input clocks, so 1.5 bits at x1 last one clock; the invalid stop code
//!    acts as one bit. Inferred.
//! 4. **Transmit gate.** Data is sent only with `TxEN` set and `CTS` active.
//!    When either goes away while the transmitter is in operation, the
//!    characters already written are still sent; a character written
//!    afterwards waits. Official \[1] "CTS". The same is done for a character
//!    written but not yet started by an idle transmitter. Writing over a
//!    waiting older character makes the buffer a new one, which waits.
//!    Inferred.
//! 5. **Transmit start.** A buffered character moves to the shifter on a
//!    `TxC` period, either an idle one or the one that ends the previous stop
//!    time. Inferred.
//! 6. **`TxRDY`.** The status bit shows only that the buffer is empty; the pin
//!    also needs `CTS` active and `TxEN`. Official \[1] Figure 13.
//! 7. **`TxEmpty`.** High when nothing is being sent and nothing that may be
//!    sent is buffered; a character held by a closed gate leaves it high.
//!    Official \[1] "`TxE`".
//! 8. **Break send.** While the break bit is set the output is low. Official
//!    \[1] Figure 12. The transmitter keeps running underneath. Inferred.
//! 9. **Start bit.** After a reset the line must be seen high before a low
//!    counts. A falling edge starts a character; at x16 and x64 the line is
//!    sampled again in the middle of the start bit and a high there cancels
//!    it. Official \[1] "Receiver Control", "Asynchronous Mode (Receive)".
//!    At x1 the first low sample is the start bit. Inferred.
//! 10. **Sampling.** One sample in the middle of each bit. Only the first
//!     stop bit is checked. Official \[1] "Asynchronous Mode (Receive)". The
//!     character is delivered at that sample. Inferred.
//! 11. **Errors.** Wrong parity sets PE, a low stop bit sets FE, and a
//!     character arriving while `RxRDY` is set replaces the unread one and
//!     sets OE. The character is delivered in all three cases, the flags
//!     stay until error reset, and reception goes on. Official \[1]. PE is
//!     set at the parity sample, before the stop bit, the other two at the
//!     stop sample. The exact moment is inferred.
//! 12. **Receive enable.** With `RxE` clear, `RxRDY` is held clear. A
//!     character is delivered only if `RxE` was set when its start bit was
//!     seen. Official \[1] "`RxRDY`". The receiver follows the line all the
//!     time (official for the 8251, \[2] signal descriptions); an undelivered
//!     character changes neither the buffer nor the flags. For PE, `RxE` is
//!     looked at when the parity bit is sampled: a later disable leaves PE
//!     set, and a character disabled only across that sample arrives without
//!     it. Inferred.
//! 13. **Break detect.** Set when the line stays low through two whole
//!     characters, up to the second stop bit; cleared by reset or by the line
//!     returning high. Official \[1] "BREAK". The count starts at a falling
//!     edge and ends at the second stop sample, the return to high is seen at
//!     the next `RxC` period, and it works with `RxE` clear. One character (with
//!     FE) is delivered for a break, because the next needs a new falling
//!     edge. Inferred.
//! 14. **Status bit 6** is the break detect output in asynchronous mode.
//!     Official \[1] "BREAK".
//!
//! ## Known unknowns
//!
//! All are marked inferred above.
//!
//! - State cleared by a reset, and the other bits of a reset command.
//! - 1.5 stop bits at x1, and stop code 00.
//! - A character written but not yet started when the gate closes.
//! - The moment PE is set, and `RxE` changes in the middle of a character.
//! - A character overwritten in the buffer while the gate is closed.
//! - The clock period at which a character starts and is delivered.
//! - Break send over a character in progress.
//! - Start bit at x1.
//! - Flags and buffer for characters received while disabled.
//! - Exact start and end of the break detect count, and the characters
//!   delivered during a break.
//! - Data and command writes made before the mode word, or in synchronous
//!   mode: data is buffered and never sent before an asynchronous command
//!   enables it.
//!
//! ## References
//!
//! - \[1] `Intel`, *Microsystem Components Handbook*, 1984, volume 2, chapter
//!   "8251A Programmable Communication Interface", pages 7-155 to 7-165.
//! - \[2] `Intel`, application note AP-16, "Using the 8251 Universal
//!   Synchronous/Asynchronous Receiver/Transmitter", in the same handbook.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
mod tests;

use top_state::{pod_enum, pod_struct};

/// Mode word: clock rate field.
pub const MODE_RATE: u8 = 0x03;
/// Mode word: character length field.
pub const MODE_LENGTH: u8 = 0x0c;
/// Mode word: parity enable.
pub const MODE_PARITY: u8 = 0x10;
/// Mode word: even parity (1) or odd (0).
pub const MODE_EVEN: u8 = 0x20;
/// Mode word, asynchronous: stop bit field.
pub const MODE_STOP: u8 = 0xc0;
/// Mode word, synchronous: one sync character (1) or two (0).
pub const MODE_SINGLE_SYNC: u8 = 0x80;

/// Command: transmit enable.
pub const COMMAND_TX_ENABLE: u8 = 0x01;
/// Command: make `DTR` active.
pub const COMMAND_DTR: u8 = 0x02;
/// Command: receive enable.
pub const COMMAND_RX_ENABLE: u8 = 0x04;
/// Command: hold `TxD` low.
pub const COMMAND_BREAK: u8 = 0x08;
/// Command: clear the three error flags.
pub const COMMAND_ERROR_RESET: u8 = 0x10;
/// Command: make `RTS` active.
pub const COMMAND_RTS: u8 = 0x20;
/// Command: internal reset.
pub const COMMAND_RESET: u8 = 0x40;
/// Command: enter hunt mode (synchronous only).
pub const COMMAND_HUNT: u8 = 0x80;

/// Status: the transmit buffer is empty.
pub const STATUS_TX_READY: u8 = 0x01;
/// Status: a received character is waiting.
pub const STATUS_RX_READY: u8 = 0x02;
/// Status: the transmitter has nothing to send.
pub const STATUS_TX_EMPTY: u8 = 0x04;
/// Status: parity error.
pub const STATUS_PARITY: u8 = 0x08;
/// Status: overrun error.
pub const STATUS_OVERRUN: u8 = 0x10;
/// Status: framing error.
pub const STATUS_FRAMING: u8 = 0x20;
/// Status: break detected.
pub const STATUS_BREAK: u8 = 0x40;
/// Status: `DSR` is active.
pub const STATUS_DSR: u8 = 0x80;

/// The clock rate selector of the mode word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rate {
    /// Synchronous mode.
    Sync,
    /// One input clock per bit.
    X1,
    /// Sixteen input clocks per bit.
    X16,
    /// Sixty-four input clocks per bit.
    X64,
}

impl Rate {
    /// The selector of a mode word.
    #[must_use]
    pub const fn from_mode(mode: u8) -> Self {
        match mode & MODE_RATE {
            0 => Self::Sync,
            1 => Self::X1,
            2 => Self::X16,
            _ => Self::X64,
        }
    }

    /// Input clocks per bit, or `None` in synchronous mode.
    #[must_use]
    pub const fn divider(self) -> Option<u32> {
        match self {
            Self::Sync => None,
            Self::X1 => Some(1),
            Self::X16 => Some(16),
            Self::X64 => Some(64),
        }
    }
}

/// The stop bit selector of an asynchronous mode word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StopBits {
    /// Code 00, not valid (quirk 3).
    Invalid,
    /// One bit.
    One,
    /// One and a half bits.
    OneAndHalf,
    /// Two bits.
    Two,
}

impl StopBits {
    /// The selector of a mode word.
    #[must_use]
    pub const fn from_mode(mode: u8) -> Self {
        match (mode & MODE_STOP) >> 6 {
            0 => Self::Invalid,
            1 => Self::One,
            2 => Self::OneAndHalf,
            _ => Self::Two,
        }
    }

    /// Stop time in input clocks (quirk 3); none in synchronous mode.
    #[must_use]
    pub const fn clocks(self, rate: Rate) -> u32 {
        let Some(divider) = rate.divider() else {
            return 0;
        };
        match self {
            Self::Invalid | Self::One => divider,
            Self::OneAndHalf => divider * 3 / 2,
            Self::Two => divider * 2,
        }
    }
}

/// The parity the mode word asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Parity {
    /// No parity bit.
    None,
    /// An odd number of ones in data and parity.
    Odd,
    /// An even number of ones in data and parity.
    Even,
}

impl Parity {
    /// The selector of a mode word.
    #[must_use]
    pub const fn from_mode(mode: u8) -> Self {
        if mode & MODE_PARITY == 0 {
            Self::None
        } else if mode & MODE_EVEN == 0 {
            Self::Odd
        } else {
            Self::Even
        }
    }

    /// The parity bit that goes with `data`, or `None` without parity.
    #[must_use]
    pub const fn bit(self, data: u8) -> Option<bool> {
        let odd_ones = data.count_ones() & 1 != 0;
        match self {
            Self::None => None,
            Self::Odd => Some(!odd_ones),
            Self::Even => Some(odd_ones),
        }
    }
}

/// Data bits per character, 5 to 8.
#[must_use]
pub const fn data_bits(mode: u8) -> u8 {
    5 + ((mode & MODE_LENGTH) >> 2)
}

/// The shape of an asynchronous character.
#[derive(Clone, Copy)]
struct Format {
    divider: u32,
    bits: u8,
    parity: Parity,
    stop_clocks: u32,
}

impl Format {
    /// Bit cells before the stop time: start, data and parity.
    fn cells(self) -> u32 {
        1 + u32::from(self.bits) + u32::from(self.parity != Parity::None)
    }

    fn frame_clocks(self) -> u32 {
        self.cells() * self.divider + self.stop_clocks
    }

    fn mask(self) -> u8 {
        0xff >> (8 - self.bits)
    }

    /// The bits sent before the stop time for `data`, the first in bit 0.
    fn frame(self, data: u8) -> u16 {
        let data = data & self.mask();
        // Bit 0 stays low: the start bit.
        let mut frame = u16::from(data) << 1;
        if let Some(parity) = self.parity.bit(data) {
            frame |= u16::from(parity) << (self.bits + 1);
        }
        frame
    }

    /// Clocks from a falling edge to the middle of the start bit.
    fn half_bit(self) -> u32 {
        self.divider / 2
    }

    /// Low samples, the falling edge's included, that make a break (quirk 13).
    fn break_samples(self) -> u32 {
        // Two characters with one stop bit each, less half a stop bit.
        let second_stop = 2 * (self.cells() + 1) - 1;
        1 + self.half_bit() + second_stop * self.divider
    }
}

/// What the next control write is.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Phase {
    /// The mode word.
    #[default]
    Mode,
    /// The first sync character.
    Sync1,
    /// The second sync character.
    Sync2,
    /// A command.
    Command,
}

pod_enum!(Phase: u8 { Mode = 0, Sync1 = 1, Sync2 = 2, Command = 3 });

/// Transmitter state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Transmitter {
    buffer: u8,
    full: bool,
    /// The buffered character was written before the gate closed (quirk 4).
    committed: bool,
    active: bool,
    /// Start, data and parity bits, the first in bit 0.
    frame: u16,
    /// Clocks since the start bit began.
    position: u32,
}

impl Transmitter {
    const RESET: Self = Self {
        buffer: 0,
        full: false,
        committed: false,
        active: false,
        frame: 0,
        position: 0,
    };
}

pod_struct!(Transmitter {
    1 => buffer: u8,
    2 => full: bool,
    3 => committed: bool,
    4 => active: bool,
    5 => frame: u16,
    6 => position: u32,
});

/// Receiver state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent latches of the chip"
)]
struct Receiver {
    buffer: u8,
    ready: bool,
    assembling: bool,
    /// Next bit to sample; 0 is the start bit.
    index: u8,
    shift: u16,
    /// Clocks until the next sample.
    countdown: u32,
    /// `RxE` was set at the start bit (quirk 12).
    wanted: bool,
    /// The line was high at the last clock.
    was_high: bool,
    /// Low samples since a falling edge, or 0.
    low_run: u32,
    broken: bool,
}

impl Receiver {
    const RESET: Self = Self {
        buffer: 0,
        ready: false,
        assembling: false,
        index: 0,
        shift: 0,
        countdown: 0,
        wanted: false,
        was_high: false,
        low_run: 0,
        broken: false,
    };
}

pod_struct!(Receiver {
    1 => buffer: u8,
    2 => ready: bool,
    3 => assembling: bool,
    4 => index: u8,
    5 => shift: u16,
    6 => countdown: u32,
    7 => wanted: bool,
    8 => was_high: bool,
    9 => low_run: u32,
    10 => broken: bool,
});

/// One 8251A. The whole struct is its save state.
///
/// Modem lines are passed as "active", which is a low pin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I8251 {
    phase: Phase,
    mode: u8,
    command: u8,
    /// The PE, OE and FE bits of the status word.
    errors: u8,
    cts: bool,
    dsr: bool,
    rxd: bool,
    tx: Transmitter,
    rx: Receiver,
}

pod_struct!(I8251 {
    1 => phase: Phase,
    2 => mode: u8,
    3 => command: u8,
    4 => errors: u8,
    5 => cts: bool,
    6 => dsr: bool,
    7 => rxd: bool,
    8 => tx: Transmitter,
    9 => rx: Receiver,
});

impl Default for I8251 {
    fn default() -> Self {
        Self::new()
    }
}

impl I8251 {
    /// A chip after reset, with `CTS` and `DSR` inactive and `RxD` high.
    #[must_use]
    pub fn new() -> Self {
        Self {
            phase: Phase::Mode,
            mode: 0,
            command: 0,
            errors: 0,
            cts: false,
            dsr: false,
            rxd: true,
            tx: Transmitter::RESET,
            rx: Receiver::RESET,
        }
    }

    /// The reset pin (quirk 2). The input pins keep their levels.
    pub fn reset(&mut self) {
        *self = Self {
            cts: self.cts,
            dsr: self.dsr,
            rxd: self.rxd,
            ..Self::new()
        };
    }

    /// True when running code could have produced this state. The machine
    /// that owns the chip calls it after loading a save state.
    #[must_use]
    pub fn valid(&self) -> bool {
        let phase = match self.phase {
            Phase::Mode => self.mode == 0,
            Phase::Sync1 => Rate::from_mode(self.mode) == Rate::Sync,
            Phase::Sync2 => {
                Rate::from_mode(self.mode) == Rate::Sync && self.mode & MODE_SINGLE_SYNC == 0
            }
            Phase::Command => true,
        };
        let commanded = self.phase == Phase::Command;
        let never_stored = COMMAND_ERROR_RESET | COMMAND_RESET | COMMAND_HUNT;
        let command = self.command & never_stored == 0 && (commanded || self.command == 0);
        // Only a closing gate commits, and only a command can open it.
        let committed = !self.tx.committed || (self.tx.full && commanded);
        let parts = match self.format() {
            Some(format) => self.tx_valid(format) && self.rx_valid(format),
            None => self.unformatted_valid(),
        };
        phase && command && committed && parts
    }

    /// Without a character format only the transmit buffer is in use.
    fn unformatted_valid(&self) -> bool {
        let idle = Transmitter {
            buffer: self.tx.buffer,
            full: self.tx.full,
            committed: self.tx.committed,
            ..Transmitter::RESET
        };
        self.tx == idle && self.rx == Receiver::RESET && self.errors == 0
    }

    fn tx_valid(&self, format: Format) -> bool {
        let tx = &self.tx;
        let [low, _] = (tx.frame >> 1).to_le_bytes();
        let framed = tx.frame == format.frame(low);
        if tx.active {
            framed && tx.position < format.frame_clocks()
        } else {
            // The last frame sent stays, or nothing was sent yet.
            (framed || tx.frame == 0) && tx.position == 0
        }
    }

    fn rx_valid(&self, format: Format) -> bool {
        let rx = &self.rx;
        let mut errors = STATUS_OVERRUN | STATUS_FRAMING;
        if format.parity != Parity::None {
            errors |= STATUS_PARITY;
        }
        let limit = format.break_samples();
        let line = rx.low_run <= limit
            && rx.broken == (rx.low_run == limit)
            && (!rx.was_high || rx.low_run == 0);
        let character = if rx.assembling {
            let index = u32::from(rx.index);
            let (first, longest) = if index == 0 {
                (format.half_bit() != 0, format.half_bit())
            } else {
                (true, format.divider)
            };
            first
                && index <= format.cells()
                && (1..=longest).contains(&rx.countdown)
                && u32::from(rx.shift) >> index.saturating_sub(1) == 0
        } else {
            rx.index == 0 && rx.countdown == 0 && rx.shift == 0 && !rx.wanted
        };
        line && character
            && self.errors & !errors == 0
            && rx.buffer <= format.mask()
            && (!rx.ready || self.command & COMMAND_RX_ENABLE != 0)
    }

    /// What the next control write is.
    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    /// Writes the transmit buffer.
    pub fn write_data(&mut self, value: u8) {
        self.tx.buffer = value;
        self.tx.full = true;
        self.tx.committed = false;
    }

    /// Reads the receive buffer and clears `RxRDY`.
    pub fn read_data(&mut self) -> u8 {
        self.rx.ready = false;
        self.rx.buffer
    }

    /// The receive buffer, without side effects.
    #[must_use]
    pub const fn peek_data(&self) -> u8 {
        self.rx.buffer
    }

    /// Writes a mode word, sync character or command (quirk 1).
    pub fn write_control(&mut self, value: u8) {
        match self.phase {
            Phase::Mode => {
                self.mode = value;
                self.phase = match Rate::from_mode(value) {
                    Rate::Sync => Phase::Sync1,
                    Rate::X1 | Rate::X16 | Rate::X64 => Phase::Command,
                };
            }
            Phase::Sync1 => {
                self.phase = if self.mode & MODE_SINGLE_SYNC == 0 {
                    Phase::Sync2
                } else {
                    Phase::Command
                };
            }
            Phase::Sync2 => self.phase = Phase::Command,
            Phase::Command => self.write_command(value),
        }
    }

    /// Reads the status word. In asynchronous mode the read changes nothing.
    #[must_use]
    pub fn read_status(&self) -> u8 {
        self.peek_status()
    }

    /// The status word, without side effects.
    #[must_use]
    pub fn peek_status(&self) -> u8 {
        let mut status = self.errors;
        if !self.tx.full {
            status |= STATUS_TX_READY;
        }
        if self.rx.ready {
            status |= STATUS_RX_READY;
        }
        if self.tx_empty() {
            status |= STATUS_TX_EMPTY;
        }
        if self.rx.broken {
            status |= STATUS_BREAK;
        }
        if self.dsr {
            status |= STATUS_DSR;
        }
        status
    }

    /// Drives the `CTS` input.
    pub fn set_cts(&mut self, active: bool) {
        let open = self.gate_open();
        self.cts = active;
        self.commit_if_closing(open);
    }

    /// Drives the `DSR` input.
    pub fn set_dsr(&mut self, active: bool) {
        self.dsr = active;
    }

    /// Drives the `RxD` input; `true` is high (marking).
    pub fn set_rxd(&mut self, level: bool) {
        self.rxd = level;
    }

    /// The `TxD` output; `true` is high (marking).
    #[must_use]
    pub fn txd(&self) -> bool {
        if self.command & COMMAND_BREAK != 0 {
            return false;
        }
        match self.format() {
            Some(format) if self.tx.active => self.level_at(format, self.tx.position),
            Some(_) | None => true,
        }
    }

    /// The `TxRDY` pin (quirk 6).
    #[must_use]
    pub const fn tx_ready(&self) -> bool {
        !self.tx.full && self.gate_open()
    }

    /// The `TxEMPTY` pin (quirk 7).
    #[must_use]
    pub const fn tx_empty(&self) -> bool {
        !self.tx.active && !(self.tx.full && (self.gate_open() || self.tx.committed))
    }

    /// The `RxRDY` pin.
    #[must_use]
    pub const fn rx_ready(&self) -> bool {
        self.rx.ready
    }

    /// The `SYNDET/BRKDET` pin (quirk 13).
    #[must_use]
    pub const fn break_detected(&self) -> bool {
        self.rx.broken
    }

    /// True while the `DTR` output is active.
    #[must_use]
    pub const fn dtr(&self) -> bool {
        self.command & COMMAND_DTR != 0
    }

    /// True while the `RTS` output is active.
    #[must_use]
    pub const fn rts(&self) -> bool {
        self.command & COMMAND_RTS != 0
    }

    /// `TxC` periods until `TxD`, `TxRDY` or `TxEMPTY` next changes, or `None`
    /// if nothing changes without a write or an input change. The end of a
    /// character is also reported.
    #[must_use]
    pub fn next_event_tx(&self) -> Option<u32> {
        let format = self.format()?;
        if !self.tx.active {
            return self.can_load().then_some(1);
        }
        let end = format.frame_clocks();
        let position = self.tx.position;
        let mut next = end;
        if self.command & COMMAND_BREAK == 0 {
            let level = self.level_at(format, position);
            let mut edge = (position / format.divider)
                .saturating_add(1)
                .saturating_mul(format.divider);
            while edge < end {
                if self.level_at(format, edge) != level {
                    next = edge;
                    break;
                }
                edge = edge.saturating_add(format.divider);
            }
        }
        Some(next.saturating_sub(position).max(1))
    }

    /// Advances the transmitter by up to `clocks` periods of `TxC`, stopping
    /// after the period that makes the next change. Returns the periods
    /// used; call again with the rest.
    pub fn clock_tx(&mut self, clocks: u32) -> u32 {
        if clocks == 0 {
            return 0;
        }
        match self.next_event_tx() {
            Some(distance) if distance <= clocks => {
                self.tx.position = self.tx.position.saturating_add(distance - 1);
                self.tx_period();
                distance
            }
            Some(_) => {
                if self.tx.active {
                    self.tx.position = self.tx.position.saturating_add(clocks);
                }
                clocks
            }
            None => clocks,
        }
    }

    /// `RxC` periods until `RxRDY`, the receive buffer, an error flag or break
    /// detect next changes with `RxD` held at its present level, or `None`.
    #[must_use]
    pub fn next_event_rx(&self) -> Option<u32> {
        let format = self.format()?;
        let mut probe = *self;
        let mut total = 0;
        loop {
            let distance = probe.rx_distance(format)?;
            total = u32::saturating_add(total, distance);
            if probe.rx_advance(format, distance) {
                return Some(total);
            }
        }
    }

    /// Advances the receiver by up to `clocks` periods of `RxC` with `RxD`
    /// held, stopping after the period that makes a change. Returns the
    /// periods used; call again with the rest.
    pub fn clock_rx(&mut self, clocks: u32) -> u32 {
        let Some(format) = self.format() else {
            return clocks;
        };
        let mut used = 0;
        while used < clocks {
            let left = clocks - used;
            let step = self.rx_distance(format).map_or(left, |d| d.min(left));
            used += step;
            if self.rx_advance(format, step) {
                break;
            }
        }
        used
    }

    /// The character format, once an asynchronous mode word is in force.
    fn format(&self) -> Option<Format> {
        if self.phase != Phase::Command {
            return None;
        }
        let rate = Rate::from_mode(self.mode);
        Some(Format {
            divider: rate.divider()?,
            bits: data_bits(self.mode),
            parity: Parity::from_mode(self.mode),
            stop_clocks: StopBits::from_mode(self.mode).clocks(rate),
        })
    }

    const fn gate_open(&self) -> bool {
        self.cts && self.command & COMMAND_TX_ENABLE != 0
    }

    fn commit_if_closing(&mut self, was_open: bool) {
        if was_open && !self.gate_open() && self.tx.full {
            self.tx.committed = true;
        }
    }

    fn write_command(&mut self, value: u8) {
        if value & COMMAND_RESET != 0 {
            self.reset();
            return;
        }
        let open = self.gate_open();
        self.command = value & !(COMMAND_ERROR_RESET | COMMAND_HUNT);
        self.commit_if_closing(open);
        if value & COMMAND_ERROR_RESET != 0 {
            self.errors = 0;
        }
        if value & COMMAND_RX_ENABLE == 0 {
            self.rx.ready = false;
        }
    }

    fn can_load(&self) -> bool {
        self.tx.full && (self.gate_open() || self.tx.committed)
    }

    fn level_at(&self, format: Format, position: u32) -> bool {
        let cell = position / format.divider;
        cell >= format.cells() || (self.tx.frame >> cell) & 1 != 0
    }

    /// The `TxC` period that follows `tx.position`.
    fn tx_period(&mut self) {
        let Some(format) = self.format() else {
            return;
        };
        if self.tx.active {
            self.tx.position = self.tx.position.saturating_add(1);
            if self.tx.position < format.frame_clocks() {
                return;
            }
            self.tx.active = false;
            self.tx.position = 0;
        }
        if !self.can_load() {
            return;
        }
        self.tx.frame = format.frame(self.tx.buffer);
        self.tx.position = 0;
        self.tx.active = true;
        self.tx.full = false;
        self.tx.committed = false;
    }

    /// `RxC` periods until the receiver does something with `RxD` held.
    fn rx_distance(&self, format: Format) -> Option<u32> {
        let rx = &self.rx;
        let edge = if self.rxd {
            (!rx.was_high || rx.broken || rx.low_run != 0).then_some(1)
        } else {
            (rx.was_high && !rx.assembling).then_some(1)
        };
        let sample = rx.assembling.then(|| rx.countdown.max(1));
        let break_at = (!self.rxd && !rx.broken && rx.low_run != 0)
            .then(|| format.break_samples().saturating_sub(rx.low_run).max(1));
        [edge, sample, break_at].into_iter().flatten().min()
    }

    /// Advances by `clocks`, no more than [`Self::rx_distance`]. True when
    /// something the processor or a pin can see changed.
    fn rx_advance(&mut self, format: Format, clocks: u32) -> bool {
        let level = self.rxd;
        let falling = !level && self.rx.was_high;
        self.rx.was_high = level;
        let mut changed = false;
        if level {
            self.rx.low_run = 0;
            changed = self.rx.broken;
            self.rx.broken = false;
        } else if self.rx.low_run != 0 || falling {
            let limit = format.break_samples();
            self.rx.low_run = self.rx.low_run.saturating_add(clocks).min(limit);
            if self.rx.low_run == limit && !self.rx.broken {
                self.rx.broken = true;
                changed = true;
            }
        }
        if self.rx.assembling {
            self.rx.countdown = self.rx.countdown.saturating_sub(clocks);
            if self.rx.countdown == 0 {
                changed |= self.rx_sample(format);
            }
        } else if falling {
            self.rx.assembling = true;
            self.rx.shift = 0;
            self.rx.wanted = self.command & COMMAND_RX_ENABLE != 0;
            // At x1 this sample is the start bit (quirk 9).
            if format.half_bit() == 0 {
                self.rx.index = 1;
                self.rx.countdown = format.divider;
            } else {
                self.rx.index = 0;
                self.rx.countdown = format.half_bit();
            }
        }
        changed
    }

    /// Samples one bit. True when a character or a new parity error shows.
    fn rx_sample(&mut self, format: Format) -> bool {
        let index = u32::from(self.rx.index);
        // The stop bit is the cell after the last one of `cells`.
        if index >= format.cells() {
            let delivered = self.deliver(format);
            self.end_character();
            return delivered;
        }
        let mut changed = false;
        if index == 0 {
            if self.rxd {
                self.end_character();
                return false;
            }
        } else {
            self.rx.shift |= u16::from(self.rxd) << (index - 1);
            // The parity bit is the one after the data (quirk 11).
            if index > u32::from(format.bits) {
                changed = self.check_parity(format);
            }
        }
        self.rx.index = self.rx.index.saturating_add(1);
        self.rx.countdown = format.divider;
        changed
    }

    fn end_character(&mut self) {
        self.rx.assembling = false;
        self.rx.index = 0;
        self.rx.shift = 0;
        self.rx.countdown = 0;
        self.rx.wanted = false;
    }

    /// The character is one that will be delivered if `RxE` stays set.
    fn accepting(&self) -> bool {
        self.rx.wanted && self.command & COMMAND_RX_ENABLE != 0
    }

    fn received_data(&self, format: Format) -> u8 {
        let [low, _] = self.rx.shift.to_le_bytes();
        low & format.mask()
    }

    /// Sets PE for a wrong parity bit. True when the flag was clear.
    fn check_parity(&mut self, format: Format) -> bool {
        let received = (self.rx.shift >> format.bits) & 1 != 0;
        let wrong = format
            .parity
            .bit(self.received_data(format))
            .is_some_and(|expected| expected != received);
        let new = wrong && self.accepting() && self.errors & STATUS_PARITY == 0;
        if new {
            self.errors |= STATUS_PARITY;
        }
        new
    }

    /// Ends a character at its stop sample (quirks 10 to 12).
    fn deliver(&mut self, format: Format) -> bool {
        if !self.accepting() {
            return false;
        }
        if !self.rxd {
            self.errors |= STATUS_FRAMING;
        }
        if self.rx.ready {
            self.errors |= STATUS_OVERRUN;
        }
        self.rx.buffer = self.received_data(format);
        self.rx.ready = true;
        true
    }
}
