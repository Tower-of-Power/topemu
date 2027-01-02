// SPDX-License-Identifier: MPL-2.0
//! PlayStation serial port (serial interface 1): empty-connector register
//! block ([`SerialPort`]) and full asynchronous link transceiver
//! ([`SerialTransceiver`]).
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
//! two handshake inputs \[1] (`doc (psx-spx)`). A cable (`SCPH-1040`,
//! [`crate::link`]) joins two consoles for games on two screens.
//!
//! [`SerialPort`] is the minimal register side for an empty connector
//! (single-console `PXSR` v1 state): both handshake inputs are off, no byte
//! arrives, and a written byte waits for `CTS`. [`SerialTransceiver`] adds
//! the full asynchronous TX/RX bit shifters, 8-byte receive FIFO, sticky
//! error latches, `RXD`/`CTS`/`DSR` inputs, and 21-bit baud rate timer used
//! when two consoles are linked on the multi-machine bench (plan decision
//! D16, ADR-0040).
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
//! | 4, 5 | Parity enable; parity type, 0 even, 1 odd |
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
//! 6. **Linked transceiver framing (`SerialTransceiver`).** Transmits LSB
//!    first with a low start bit, 5–8 data bits, optional even/odd parity,
//!    and 1, 1.5, or 2 stop bits (`SIO_MODE` bits 7..6 = `00` acts as 1
//!    stop bit, U-4554). `SIO_CTRL` bit 3 inverts `TXD` during idle and
//!    stop bits \[1]. `CTS` gates moving a waiting byte from the holding
//!    register into the shift register; a byte already shifting completes
//!    its frame (U-4554).
//! 7. **Receive FIFO and errors.** Eight bytes deep with a 4-byte preview
//!    at `0x1f80_1050`; a read pops one entry (U-4554). Receiving a ninth
//!    byte while full sets sticky `SIO_STAT` bit 4 and overwrites the
//!    newest entry \[1]. Clearing `RXEN` empties the FIFO and aborts any
//!    in-progress reception \[1]. `SIO_STAT` bit 6 updates after each stop
//!    bit sample \[1]. Writing `SIO_CTRL` bit 6 resets internal state while
//!    preserving externally driven `RXD`, `CTS`, and `DSR`.
//! 8. **Receive sampling and interrupts.** The receiver detects a low start
//!    level (requiring high first after a low stop bit), verifies start at
//!    `clocks_per_bit / 2`, and samples subsequent bits every
//!    `clocks_per_bit` clocks (U-4554). `SIO_STAT` bit 9 latches on
//!    enabled TX ready, RX FIFO count ≥ 1/2/4/8 (`SIO_CTRL` bits 9..8), or
//!    asserted `DSR` (`SIO_CTRL` bit 12) \[1].
//!
//! # Known unknowns
//!
//! - U-4552: status bits 0 and 2 without clear-to-send, the reset bit, the
//!   timer field and the internal register.
//! - U-4554: cable latency, RX sample phase, mid-byte CTS drop, TX invert
//!   scope, 32-bit FIFO pop count, and stop-bit encoding 0.
//!
//! # References
//!
//! 1. psx-spx, "Serial Interfaces (SIO)",
//!    <https://psx-spx.consoledev.net/serialinterfacessio/>. Community
//!    hardware specification. Confidence: high for the register layout,
//!    medium for the transmit flags.

use top_r3000::Width;
use top_state::pod_struct;

use crate::{endpoint::lane, link::SerialPins};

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
const MODE_PARITY_ENABLE: u16 = 0x0010;
const MODE_PARITY_ODD: u16 = 0x0020;
/// Control bits that are stored on this interface.
const CONTROL_BITS: u16 = 0x1faf;
const CONTROL_TX_ENABLE: u16 = 0x0001;
const CONTROL_DTR: u16 = 0x0002;
const CONTROL_RX_ENABLE: u16 = 0x0004;
const CONTROL_TX_INVERT: u16 = 0x0008;
const CONTROL_ACKNOWLEDGE: u16 = 0x0010;
const CONTROL_RTS: u16 = 0x0020;
const CONTROL_RESET: u16 = 0x0040;
/// The control bit that needs a reload factor.
const CONTROL_WITH_FACTOR: u16 = 0x0080;
const CONTROL_TRANSMIT_INTERRUPT: u16 = 0x0400;
const CONTROL_RECEIVE_INTERRUPT: u16 = 0x0800;
const CONTROL_DSR_INTERRUPT: u16 = 0x1000;

/// Bytes the receive FIFO of SIO1 holds \[1].
pub const RECEIVE_SIZE: usize = 8;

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

    /// A read at an offset from [`DATA_ADDRESS`]. The byte at the address is
    /// the low one of the answer.
    #[must_use]
    pub fn read_at(&self, offset: u32) -> u32 {
        let word = match offset & 0xe {
            0x0 | 0x2 => self.read_data(),
            0x4 | 0x6 => self.read_status(),
            0x8 => u32::from(self.read_mode()),
            0xa => u32::from(self.read_control()),
            0xe => u32::from(self.read_baud()),
            _ => 0,
        };
        lane(word, if offset & 8 == 0 { offset } else { offset & 1 })
    }

    /// A write at an offset from [`DATA_ADDRESS`].
    pub fn write_at(&mut self, offset: u32, width: Width, value: u32) {
        match offset & 0xe {
            0x0 => self.write_data(value as u8),
            0x8 => {
                self.write_mode(value as u16);
                if width == Width::Word {
                    self.write_control((value >> 16) as u16);
                }
            }
            0xa => self.write_control(value as u16),
            0xe => self.write_baud(value as u16),
            _ => {}
        }
    }
}

const PHASE_IDLE: u8 = 0;
const PHASE_START: u8 = 1;
const PHASE_DATA: u8 = 2;
const PHASE_PARITY: u8 = 3;
const PHASE_STOP: u8 = 4;

const STATUS_TX_WAITING: u8 = 0x01;
const STATUS_TX_HAS_PARITY: u8 = 0x02;
const STATUS_TX_PARITY_BIT: u8 = 0x04;
const STATUS_PARITY_ERR: u8 = 0x08;
const STATUS_OVERRUN_ERR: u8 = 0x10;
const STATUS_FRAMING_ERR: u8 = 0x20;
const STATUS_RX_LEVEL: u8 = 0x40;
const STATUS_REQUEST: u8 = 0x80;

const RX_FLAG_HAS_PARITY: u8 = 0x01;
const RX_FLAG_PARITY_ODD: u8 = 0x02;
const RX_FLAG_PARITY_ERR_CUR: u8 = 0x04;
const RX_FLAG_WAIT_HIGH: u8 = 0x08;
const RX_FLAG_BAD_STOP_CUR: u8 = 0x10;
const RX_FLAG_MASK: u8 = 0x1f;

const PIN_TX: u8 = 0x01;
const PIN_RX: u8 = 0x02;
const PIN_CTS: u8 = 0x04;
const PIN_DSR: u8 = 0x08;
const PIN_MASK: u8 = 0x0f;

const BAUD_TIMER_LIMIT: u32 = 0x20_0000;

/// Full asynchronous SIO1 UART transceiver used when a link cable is attached.
///
/// Models independent TX and RX bit shifters, 8-byte RX FIFO with 4-byte
/// preview, parity/overrun/framing error latches, `TXD`/`RXD`, `RTS`/`CTS`,
/// `DTR`/`DSR`, sticky IRQ generation, and the 21-bit baud rate timer
/// (U-4554). Single-console machines keep [`SerialPort`] untouched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialTransceiver {
    mode: u16,
    control: u16,
    baud: u16,
    baud_timer: u32,
    tx_holding: u8,
    tx_shift: u8,
    tx_phase: u8,
    tx_bits_left: u8,
    tx_bit_clocks: u32,
    tx_stop_clocks: u32,
    tx_clocks_left: u32,
    rx_fifo: [u8; RECEIVE_SIZE],
    rx_count: u8,
    rx_phase: u8,
    rx_shift: u8,
    rx_bits_done: u8,
    rx_data_bits: u8,
    rx_stop_stage: u8,
    rx_bit_clocks: u32,
    rx_clocks_left: u32,
    status_flags: u8,
    rx_flags: u8,
    pins: u8,
}

pod_struct!(SerialTransceiver {
    1 => mode: u16 => 0..0x0100,
    2 => control: u16 => 0..0x2000,
    3 => baud: u16,
    4 => baud_timer: u32 => 0..0x20_0000,
    5 => tx_holding: u8,
    6 => tx_shift: u8,
    7 => tx_phase: u8 => 0..5,
    8 => tx_bits_left: u8 => 0..9,
    9 => tx_bit_clocks: u32,
    10 => tx_stop_clocks: u32,
    11 => tx_clocks_left: u32,
    12 => rx_fifo: [u8; RECEIVE_SIZE],
    13 => rx_count: u8 => 0..9,
    14 => rx_phase: u8 => 0..5,
    15 => rx_shift: u8,
    16 => rx_bits_done: u8 => 0..9,
    17 => rx_data_bits: u8 => 0..9,
    18 => rx_stop_stage: u8 => 0..3,
    19 => rx_bit_clocks: u32,
    20 => rx_clocks_left: u32,
    21 => status_flags: u8,
    22 => rx_flags: u8 => 0..0x20,
    23 => pins: u8 => 0..0x10,
});

impl Default for SerialTransceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl SerialTransceiver {
    /// Power-on state: registers zeroed, idle high `TXD`/`RXD`, handshake lines off.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mode: 0,
            control: 0,
            baud: 0,
            baud_timer: 0,
            tx_holding: 0,
            tx_shift: 0,
            tx_phase: PHASE_IDLE,
            tx_bits_left: 0,
            tx_bit_clocks: 0,
            tx_stop_clocks: 0,
            tx_clocks_left: 0,
            rx_fifo: [0; RECEIVE_SIZE],
            rx_count: 0,
            rx_phase: PHASE_IDLE,
            rx_shift: 0,
            rx_bits_done: 0,
            rx_data_bits: 0,
            rx_stop_stage: 0,
            rx_bit_clocks: 0,
            rx_clocks_left: 0,
            status_flags: 0,
            rx_flags: 0,
            pins: PIN_TX | PIN_RX,
        }
    }

    /// Reset internal registers, FIFO, shifters, and error/IRQ latches while
    /// preserving the externally driven input pins (`RXD`, `CTS`, `DSR`).
    pub const fn reset(&mut self) {
        let inputs = self.pins & (PIN_RX | PIN_CTS | PIN_DSR);
        *self = Self::new();
        self.pins = PIN_TX | inputs;
    }

    /// Verify all internal invariants for checkpoint validation.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        if self.mode & !MODE_BITS != 0
            || self.control & !CONTROL_BITS != 0
            || self.baud_timer >= BAUD_TIMER_LIMIT
            || usize::from(self.rx_count) > RECEIVE_SIZE
            || self.tx_phase > PHASE_STOP
            || self.rx_phase > PHASE_STOP
            || self.rx_flags & !RX_FLAG_MASK != 0
            || self.pins & !PIN_MASK != 0
        {
            return false;
        }
        if self.rx_fifo[usize::from(self.rx_count)..]
            .iter()
            .any(|&b| b != 0)
        {
            return false;
        }
        let tx_active_base =
            self.tx_bit_clocks > 0 && self.tx_stop_clocks > 0 && self.tx_clocks_left > 0;
        let tx_ok = match self.tx_phase {
            PHASE_IDLE => {
                self.tx_clocks_left == 0
                    && self.tx_bits_left == 0
                    && self.tx_bit_clocks == 0
                    && self.tx_stop_clocks == 0
                    && self.tx_shift == 0
                    && self.status_flags & (STATUS_TX_HAS_PARITY | STATUS_TX_PARITY_BIT) == 0
                    && self.tx_pin() == self.idle_tx_pin()
            }
            PHASE_START => {
                tx_active_base
                    && self.tx_clocks_left <= self.tx_bit_clocks
                    && (5..=8).contains(&self.tx_bits_left)
            }
            PHASE_DATA => {
                tx_active_base
                    && self.tx_clocks_left <= self.tx_bit_clocks
                    && self.tx_bits_left <= 7
            }
            PHASE_PARITY => {
                tx_active_base
                    && self.tx_clocks_left <= self.tx_bit_clocks
                    && self.tx_bits_left == 0
                    && self.tx_shift == 0
                    && self.status_flags & STATUS_TX_HAS_PARITY != 0
            }
            PHASE_STOP => {
                tx_active_base
                    && self.tx_clocks_left <= self.tx_stop_clocks
                    && self.tx_bits_left == 0
                    && self.tx_shift == 0
            }
            _ => false,
        };
        let rx_active_base = self.control & CONTROL_RX_ENABLE != 0
            && self.rx_bit_clocks > 0
            && self.rx_clocks_left > 0
            && self.rx_clocks_left <= self.rx_bit_clocks
            && (5..=8).contains(&self.rx_data_bits)
            && self.rx_stop_stage <= 2;
        let rx_ok = match self.rx_phase {
            PHASE_IDLE => {
                self.rx_clocks_left == 0
                    && self.rx_bits_done == 0
                    && self.rx_data_bits == 0
                    && self.rx_stop_stage == 0
                    && self.rx_bit_clocks == 0
                    && self.rx_shift == 0
                    && self.rx_flags & !RX_FLAG_WAIT_HIGH == 0
            }
            PHASE_START => rx_active_base && self.rx_bits_done == 0 && self.rx_shift == 0,
            PHASE_DATA => rx_active_base && self.rx_bits_done < self.rx_data_bits,
            PHASE_PARITY => {
                rx_active_base
                    && self.rx_bits_done == self.rx_data_bits
                    && self.rx_flags & RX_FLAG_HAS_PARITY != 0
            }
            PHASE_STOP => rx_active_base && self.rx_bits_done == self.rx_data_bits,
            _ => false,
        };
        let rx_disabled_ok = self.control & CONTROL_RX_ENABLE != 0
            || (self.rx_count == 0 && self.rx_phase == PHASE_IDLE && self.rx_flags == 0);
        tx_ok && rx_ok && rx_disabled_ok
    }

    /// Current output pins driven onto the cable (`TXD`, `RTS`, `DTR`).
    #[must_use]
    pub const fn output_pins(&self) -> SerialPins {
        SerialPins {
            data: self.tx_pin(),
            flow: self.control & CONTROL_RTS != 0,
            ready: self.control & CONTROL_DTR != 0,
        }
    }

    /// Current external input pins received from the cable (`RXD`, `CTS`, `DSR`).
    #[must_use]
    pub const fn input_pins(&self) -> SerialPins {
        SerialPins {
            data: self.pins & PIN_RX != 0,
            flow: self.pins & PIN_CTS != 0,
            ready: self.pins & PIN_DSR != 0,
        }
    }

    /// Update external input pins without advancing clocks.
    pub const fn set_inputs(&mut self, inputs: SerialPins) {
        let mut pins = self.pins & PIN_TX;
        if inputs.data {
            pins |= PIN_RX;
        }
        if inputs.flow {
            pins |= PIN_CTS;
        }
        if inputs.ready {
            pins |= PIN_DSR;
        }
        self.pins = pins;
    }

    /// Number of unread bytes currently in the 8-byte RX FIFO.
    #[must_use]
    pub const fn rx_count(&self) -> u8 {
        self.rx_count
    }

    /// Side-effect-free 4-byte FIFO preview (`SIO_RX_DATA`).
    #[must_use]
    pub const fn peek_data(&self) -> u32 {
        u32::from_le_bytes([
            self.rx_fifo[0],
            self.rx_fifo[1],
            self.rx_fifo[2],
            self.rx_fifo[3],
        ])
    }

    /// Read `SIO_DATA` (`0x1F80_1050`): returns the 4-byte FIFO preview and
    /// pops one byte if the queue is non-empty (U-4554).
    pub fn read_data(&mut self) -> u32 {
        let preview = self.peek_data();
        if self.rx_count > 0 {
            self.rx_fifo.copy_within(1.., 0);
            self.rx_fifo[RECEIVE_SIZE - 1] = 0;
            self.rx_count -= 1;
        }
        preview
    }

    /// Write `SIO_DATA` (`0x1F80_1050`). Replaces any waiting holding byte,
    /// and starts shifting immediately if the shifter is idle, `TXEN` and
    /// `CTS` are on, and the baud clock is running.
    pub fn write_data(&mut self, value: u8) {
        self.tx_holding = value;
        self.status_flags |= STATUS_TX_WAITING;
        if self.tx_phase == PHASE_IDLE {
            self.try_start_tx();
        }
    }

    /// Read `SIO_STAT` (`0x1F80_1054`).
    #[must_use]
    pub fn read_status(&self) -> u32 {
        let tx_waiting = self.status_flags & STATUS_TX_WAITING != 0;
        let tx_ready1 = !tx_waiting;
        let rx_ready = self.rx_count > 0;
        let tx_ready2 = !tx_waiting && self.tx_phase == PHASE_IDLE;
        let parity_err = self.status_flags & STATUS_PARITY_ERR != 0;
        let overrun_err = self.status_flags & STATUS_OVERRUN_ERR != 0;
        let framing_err = self.status_flags & STATUS_FRAMING_ERR != 0;
        let rx_level = self.status_flags & STATUS_RX_LEVEL != 0;
        let dsr = self.pins & PIN_DSR != 0;
        let cts = self.pins & PIN_CTS != 0;
        let request = self.status_flags & STATUS_REQUEST != 0;
        u32::from(tx_ready1)
            | (u32::from(rx_ready) << 1)
            | (u32::from(tx_ready2) << 2)
            | (u32::from(parity_err) << 3)
            | (u32::from(overrun_err) << 4)
            | (u32::from(framing_err) << 5)
            | (u32::from(rx_level) << 6)
            | (u32::from(dsr) << 7)
            | (u32::from(cts) << 8)
            | (u32::from(request) << 9)
            | (self.baud_timer << 11)
    }

    /// Read `SIO_MODE` (`0x1F80_1058`).
    #[must_use]
    pub const fn read_mode(&self) -> u16 {
        self.mode
    }

    /// Write `SIO_MODE` (`0x1F80_1058`).
    pub fn write_mode(&mut self, value: u16) {
        self.mode = value & MODE_BITS;
        if self.tx_phase == PHASE_IDLE {
            self.try_start_tx();
        }
    }

    /// Read `SIO_CTRL` (`0x1F80_105A`).
    #[must_use]
    pub const fn read_control(&self) -> u16 {
        match self.mode & 3 {
            0 => self.control & !CONTROL_WITH_FACTOR,
            _ => self.control,
        }
    }

    /// Write `SIO_CTRL` (`0x1F80_105A`).
    pub fn write_control(&mut self, value: u16) {
        if value & CONTROL_RESET != 0 {
            self.reset();
            return;
        }
        self.control = value & CONTROL_BITS;
        if self.control & CONTROL_RX_ENABLE == 0 {
            self.clear_rx();
        }
        if value & CONTROL_ACKNOWLEDGE != 0 {
            self.status_flags &=
                !(STATUS_PARITY_ERR | STATUS_OVERRUN_ERR | STATUS_FRAMING_ERR | STATUS_REQUEST);
        }
        if self.tx_phase == PHASE_IDLE || self.tx_phase == PHASE_STOP {
            self.set_tx_pin(self.idle_tx_pin());
        }
        if self.tx_phase == PHASE_IDLE {
            self.try_start_tx();
        }
        self.update_request();
    }

    /// Read `SIO_BAUD` (`0x1F80_105E`).
    #[must_use]
    pub const fn read_baud(&self) -> u16 {
        self.baud
    }

    /// Write `SIO_BAUD` (`0x1F80_105E`).
    pub fn write_baud(&mut self, value: u16) {
        self.baud = value;
        self.baud_timer = self.baud_reload();
    }

    /// System clocks one bit takes, or `None` while the baud timer is stopped.
    #[must_use]
    pub fn clocks_per_bit(&self) -> Option<u32> {
        let factor = self.factor();
        if factor == 0 {
            return None;
        }
        Some(((u32::from(self.baud) * factor) & !1).max(factor))
    }

    /// Level of the interrupt request line to the interrupt controller (`I_STAT.8`).
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.status_flags & STATUS_REQUEST != 0
    }

    /// Advance `clocks` system clocks with stable external input pins.
    ///
    /// Calls `on_output(offset, pins)` for each clock `offset` in `1..=clocks`
    /// where the output pin state changes.
    pub fn step_clocks(&mut self, clocks: u64, mut on_output: impl FnMut(u64, SerialPins)) {
        let mut done = 0_u64;
        while done < clocks {
            let left = clocks - done;
            let running = self.clocks_per_bit().is_some();
            if self.pins & PIN_RX != 0 {
                self.rx_flags &= !RX_FLAG_WAIT_HIGH;
            }
            let can_start_tx = self.tx_phase == PHASE_IDLE && self.can_start_tx();
            let can_start_rx = self.rx_phase == PHASE_IDLE
                && running
                && self.control & CONTROL_RX_ENABLE != 0
                && self.pins & PIN_RX == 0
                && self.rx_flags & RX_FLAG_WAIT_HIGH == 0;
            let dsr_pending = self.control & CONTROL_DSR_INTERRUPT != 0
                && self.pins & PIN_DSR != 0
                && self.status_flags & STATUS_REQUEST == 0;

            if can_start_tx || can_start_rx || dsr_pending {
                done += 1;
                let before = self.output_pins();
                self.step_one_clock();
                let after = self.output_pins();
                if after != before {
                    on_output(done, after);
                }
                continue;
            }

            if !running || (self.tx_phase == PHASE_IDLE && self.rx_phase == PHASE_IDLE) {
                self.step_baud_timer(left);
                return;
            }

            // Skip clocks where neither active shifter reaches zero.
            let tx_skip = if self.tx_phase == PHASE_IDLE {
                left
            } else {
                u64::from(self.tx_clocks_left - 1)
            };
            let rx_skip = if self.rx_phase == PHASE_IDLE {
                left
            } else {
                u64::from(self.rx_clocks_left - 1)
            };
            let skip = left.min(tx_skip).min(rx_skip);
            if skip > 0 {
                self.step_baud_timer(skip);
                if self.tx_phase != PHASE_IDLE {
                    self.tx_clocks_left -= skip as u32;
                }
                if self.rx_phase != PHASE_IDLE {
                    self.rx_clocks_left -= skip as u32;
                }
                done += skip;
                continue;
            }

            done += 1;
            let before = self.output_pins();
            self.step_one_clock();
            let after = self.output_pins();
            if after != before {
                on_output(done, after);
            }
        }
    }

    const fn factor(&self) -> u32 {
        match self.mode & 3 {
            0 => 0,
            1 => 1,
            2 => 16,
            _ => 64,
        }
    }

    const fn baud_reload(&self) -> u32 {
        (self.baud as u32 * self.factor()) >> 1
    }

    const fn tx_pin(&self) -> bool {
        self.pins & PIN_TX != 0
    }

    const fn set_tx_pin(&mut self, high: bool) {
        if high {
            self.pins |= PIN_TX;
        } else {
            self.pins &= !PIN_TX;
        }
    }

    const fn idle_tx_pin(&self) -> bool {
        self.control & CONTROL_TX_INVERT == 0
    }

    fn can_start_tx(&self) -> bool {
        self.status_flags & STATUS_TX_WAITING != 0
            && self.control & CONTROL_TX_ENABLE != 0
            && self.pins & PIN_CTS != 0
            && self.clocks_per_bit().is_some()
    }

    fn clear_rx(&mut self) {
        self.rx_fifo = [0; RECEIVE_SIZE];
        self.rx_count = 0;
        self.rx_phase = PHASE_IDLE;
        self.rx_shift = 0;
        self.rx_bits_done = 0;
        self.rx_data_bits = 0;
        self.rx_stop_stage = 0;
        self.rx_bit_clocks = 0;
        self.rx_clocks_left = 0;
        self.rx_flags = 0;
    }

    fn clear_tx_shifter(&mut self) {
        self.tx_phase = PHASE_IDLE;
        self.tx_shift = 0;
        self.tx_bits_left = 0;
        self.tx_bit_clocks = 0;
        self.tx_stop_clocks = 0;
        self.tx_clocks_left = 0;
        self.status_flags &= !(STATUS_TX_HAS_PARITY | STATUS_TX_PARITY_BIT);
    }

    fn clear_rx_shifter(&mut self, wait_high: bool) {
        self.rx_phase = PHASE_IDLE;
        self.rx_shift = 0;
        self.rx_bits_done = 0;
        self.rx_data_bits = 0;
        self.rx_stop_stage = 0;
        self.rx_bit_clocks = 0;
        self.rx_clocks_left = 0;
        self.rx_flags = if wait_high { RX_FLAG_WAIT_HIGH } else { 0 };
    }

    fn step_baud_timer(&mut self, clocks: u64) {
        let reload = u64::from(self.baud_reload());
        if reload == 0 {
            return;
        }
        let timer = u64::from(self.baud_timer);
        if clocks < timer {
            self.baud_timer = (timer - clocks) as u32;
        } else {
            let rem = (clocks - timer) % reload;
            self.baud_timer = if rem == 0 {
                reload as u32
            } else {
                (reload - rem) as u32
            };
        }
    }

    fn step_one_clock(&mut self) {
        self.step_baud_timer(1);
        let running = self.clocks_per_bit().is_some();

        // TX progression.
        if self.tx_phase == PHASE_IDLE {
            self.try_start_tx();
        } else if running {
            self.tx_clocks_left -= 1;
            if self.tx_clocks_left == 0 {
                self.advance_tx_phase();
            }
        }

        // RX progression.
        let rx_high = self.pins & PIN_RX != 0;
        if rx_high {
            self.rx_flags &= !RX_FLAG_WAIT_HIGH;
        }
        if self.rx_phase == PHASE_IDLE {
            if !rx_high
                && self.rx_flags & RX_FLAG_WAIT_HIGH == 0
                && self.control & CONTROL_RX_ENABLE != 0
                && let Some(bit_clocks) = self.clocks_per_bit()
            {
                self.start_rx(bit_clocks);
            }
        } else if running {
            self.rx_clocks_left -= 1;
            if self.rx_clocks_left == 0 {
                self.advance_rx_phase();
            }
        }

        self.update_request();
    }

    fn try_start_tx(&mut self) {
        if !self.can_start_tx() {
            return;
        }
        let Some(bit_clocks) = self.clocks_per_bit() else {
            return;
        };
        let data_bits = 5 + ((self.mode >> 2) & 3) as u8;
        let mask = ((1_u16 << data_bits) - 1) as u8;
        let data = self.tx_holding & mask;
        let has_parity = self.mode & MODE_PARITY_ENABLE != 0;
        let odd = self.mode & MODE_PARITY_ODD != 0;
        let parity_bit = ((data.count_ones() as u8 & 1) ^ u8::from(odd)) != 0;
        let stop_clocks = match (self.mode >> 6) & 3 {
            2 => (bit_clocks + bit_clocks / 2).max(1),
            3 => bit_clocks * 2,
            _ => bit_clocks,
        };

        self.status_flags &= !(STATUS_TX_WAITING | STATUS_TX_HAS_PARITY | STATUS_TX_PARITY_BIT);
        if has_parity {
            self.status_flags |= STATUS_TX_HAS_PARITY;
            if parity_bit {
                self.status_flags |= STATUS_TX_PARITY_BIT;
            }
        }
        self.tx_shift = data;
        self.tx_bits_left = data_bits;
        self.tx_bit_clocks = bit_clocks;
        self.tx_stop_clocks = stop_clocks;
        self.tx_phase = PHASE_START;
        self.tx_clocks_left = bit_clocks;
        self.set_tx_pin(false);
        self.update_request();
    }

    fn advance_tx_phase(&mut self) {
        match self.tx_phase {
            PHASE_START => {
                self.tx_phase = PHASE_DATA;
                self.shift_next_tx_data_bit();
            }
            PHASE_DATA => {
                if self.tx_bits_left > 0 {
                    self.shift_next_tx_data_bit();
                } else if self.status_flags & STATUS_TX_HAS_PARITY != 0 {
                    self.tx_phase = PHASE_PARITY;
                    self.set_tx_pin(self.status_flags & STATUS_TX_PARITY_BIT != 0);
                    self.tx_clocks_left = self.tx_bit_clocks;
                } else {
                    self.enter_tx_stop();
                }
            }
            PHASE_PARITY => {
                self.enter_tx_stop();
            }
            PHASE_STOP => {
                self.clear_tx_shifter();
                self.set_tx_pin(self.idle_tx_pin());
                self.try_start_tx();
            }
            _ => unreachable!("valid tx_phase"),
        }
    }

    fn shift_next_tx_data_bit(&mut self) {
        self.set_tx_pin(self.tx_shift & 1 != 0);
        self.tx_shift >>= 1;
        self.tx_bits_left -= 1;
        self.tx_clocks_left = self.tx_bit_clocks;
    }

    fn enter_tx_stop(&mut self) {
        self.tx_phase = PHASE_STOP;
        self.set_tx_pin(self.idle_tx_pin());
        self.tx_clocks_left = self.tx_stop_clocks;
    }

    fn start_rx(&mut self, bit_clocks: u32) {
        let data_bits = 5 + ((self.mode >> 2) & 3) as u8;
        let stop_stage = match (self.mode >> 6) & 3 {
            2 => 1,
            3 => 2,
            _ => 0,
        };
        let mut flags = 0_u8;
        if self.mode & MODE_PARITY_ENABLE != 0 {
            flags |= RX_FLAG_HAS_PARITY;
        }
        if self.mode & MODE_PARITY_ODD != 0 {
            flags |= RX_FLAG_PARITY_ODD;
        }
        self.rx_flags = flags;
        self.rx_shift = 0;
        self.rx_bits_done = 0;
        self.rx_data_bits = data_bits;
        self.rx_stop_stage = stop_stage;
        self.rx_bit_clocks = bit_clocks;
        let half = bit_clocks / 2;
        if half == 0 {
            // 1 clock/bit: start bit verified immediately on detection clock.
            self.rx_phase = PHASE_DATA;
            self.rx_clocks_left = 1;
        } else {
            self.rx_phase = PHASE_START;
            self.rx_clocks_left = half;
        }
    }

    fn advance_rx_phase(&mut self) {
        let rx_high = self.pins & PIN_RX != 0;
        match self.rx_phase {
            PHASE_START => {
                if rx_high {
                    // False start / noise glitch.
                    self.clear_rx_shifter(false);
                } else {
                    self.rx_phase = PHASE_DATA;
                    self.rx_clocks_left = self.rx_bit_clocks;
                }
            }
            PHASE_DATA => {
                if rx_high {
                    self.rx_shift |= 1_u8 << self.rx_bits_done;
                }
                self.rx_bits_done += 1;
                if self.rx_bits_done < self.rx_data_bits {
                    self.rx_clocks_left = self.rx_bit_clocks;
                } else if self.rx_flags & RX_FLAG_HAS_PARITY != 0 {
                    self.rx_phase = PHASE_PARITY;
                    self.rx_clocks_left = self.rx_bit_clocks;
                } else {
                    self.rx_phase = PHASE_STOP;
                    self.rx_clocks_left = self.rx_bit_clocks;
                }
            }
            PHASE_PARITY => {
                let ones = self.rx_shift.count_ones() as u8;
                let odd = self.rx_flags & RX_FLAG_PARITY_ODD != 0;
                let expected = ((ones & 1) ^ u8::from(odd)) != 0;
                if rx_high != expected {
                    self.rx_flags |= RX_FLAG_PARITY_ERR_CUR;
                }
                self.rx_phase = PHASE_STOP;
                self.rx_clocks_left = self.rx_bit_clocks;
            }
            PHASE_STOP => {
                let bad = !rx_high;
                if self.rx_stop_stage > 0 {
                    if bad {
                        self.rx_flags |= RX_FLAG_BAD_STOP_CUR;
                    }
                    let next_delay = if self.rx_stop_stage == 1 {
                        self.rx_bit_clocks / 2
                    } else {
                        self.rx_bit_clocks
                    };
                    self.rx_stop_stage = 0;
                    if next_delay > 0 {
                        self.rx_clocks_left = next_delay;
                        return;
                    }
                }
                // Final stop bit sample: latch RX input level, errors, and push byte.
                if rx_high {
                    self.status_flags &= !STATUS_RX_LEVEL;
                } else {
                    self.status_flags |= STATUS_RX_LEVEL;
                }
                if self.rx_flags & RX_FLAG_PARITY_ERR_CUR != 0 {
                    self.status_flags |= STATUS_PARITY_ERR;
                }
                if bad || self.rx_flags & RX_FLAG_BAD_STOP_CUR != 0 {
                    self.status_flags |= STATUS_FRAMING_ERR;
                }
                self.push_rx(self.rx_shift);
                self.clear_rx_shifter(bad);
            }
            _ => unreachable!("valid rx_phase"),
        }
    }

    fn push_rx(&mut self, byte: u8) {
        if usize::from(self.rx_count) < RECEIVE_SIZE {
            self.rx_fifo[usize::from(self.rx_count)] = byte;
            self.rx_count += 1;
        } else {
            self.status_flags |= STATUS_OVERRUN_ERR;
            self.rx_fifo[RECEIVE_SIZE - 1] = byte;
        }
    }

    fn update_request(&mut self) {
        let tx_ready = self.status_flags & STATUS_TX_WAITING == 0;
        let rx_threshold = 1_u8 << ((self.control >> 8) & 3);
        let tx_irq = self.control & CONTROL_TRANSMIT_INTERRUPT != 0 && tx_ready;
        let rx_irq = self.control & CONTROL_RECEIVE_INTERRUPT != 0 && self.rx_count >= rx_threshold;
        let dsr_irq = self.control & CONTROL_DSR_INTERRUPT != 0 && self.pins & PIN_DSR != 0;
        if tx_irq || rx_irq || dsr_irq {
            self.status_flags |= STATUS_REQUEST;
        }
    }
}
