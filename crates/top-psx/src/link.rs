// SPDX-License-Identifier: MPL-2.0
//! Sony PlayStation two-console serial link cable (`SCPH-1040`).
//!
//! # Used in
//!
//! - Any two PlayStation consoles with a physical serial port connector
//!   (PU-7 through PU-23; excluded on PM-41 / PSone where
//!   [`crate::ConsoleProfile::serial_port`] is `false`) \[1].
//!
//! # Overview
//!
//! The `SCPH-1040` Link Cable crosses three point-to-point logic lines
//! between the two SIO1 ports: transmit data to peer receive data, request
//! to send to peer clear to send, and data terminal ready to peer data set
//! ready \[1]. Each console clocks its own SIO1 UART from its 33.8688 MHz
//! system clock; the cable neither frames bytes nor negotiates a baud rate.
//!
//! # Register / port map
//!
//! ```text
//! TXD (bit 0) -> peer RXD (bit 0)   1 = mark / idle high, 0 = space / start low
//! RTS (bit 1) -> peer CTS (bit 1)   0 = off, 1 = on (SIO_CTRL.5 -> SIO_STAT.8)
//! DTR (bit 2) -> peer DSR (bit 2)   0 = off, 1 = on (SIO_CTRL.1 -> SIO_STAT.7)
//!
//! 0x1F80_1050   SIO_DATA   TX holding write / 8-byte RX FIFO read (4-byte preview)
//! 0x1F80_1054   SIO_STAT   TX ready/idle, RX ready, sticky errors, levels, IRQ, timer
//! 0x1F80_1058   SIO_MODE   baud factor, char width, parity, stop bits
//! 0x1F80_105A   SIO_CTRL   TXEN, DTR, RXEN, TX invert, ACK, RTS, RESET, IRQ enables
//! 0x1F80_105E   SIO_BAUD   16-bit baud rate reload value
//! 0x1F80_1070   I_STAT.8   serial port interrupt (rising edge of SIO_STAT.9)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Wire encoding.** Three signals cross per direction in bits `0..=2` of
//!    the bench connector value: `TXD`/`RXD` in bit 0 (`1` idle), `RTS`/`CTS`
//!    in bit 1 (`0` off), and `DTR`/`DSR` in bit 2 (`0` off). Values above
//!    `0b111` are invalid.
//! 2. **Propagation delay.** A pin change driven at system clock `c` arrives
//!    at the peer at `c + 1` (`LATENCY_CLOCKS = 1`), before any SIO1 clock
//!    edge at `c + 1` \[2] (U-4554).
//! 3. **Same-clock coalescing.** If a timer/shifter transition and a CPU
//!    register write both change output pins on the same system clock, only
//!    the final level of that clock reaches the cable \[2].
//! 4. **Reset.** Pressing the console reset button returns local outputs to
//!    [`SerialPins::IDLE`] (`TXD = 1, RTS = 0, DTR = 0`) without disturbing
//!    the peer's transmitter or clearing the incoming pin levels.
//!
//! # Known unknowns
//!
//! - U-4552 covers empty-connector status flags, reset scope, and the
//!   internal register at `0x1F80_105C`.
//! - U-4554 covers cable propagation delay, `RXD` sample phase, mid-byte
//!   `CTS` deassertion, `TX` invert scope, 32-bit FIFO pop count, and CPU
//!   access timing relative to fetch waits.
//!
//! # References
//!
//! 1. `psx-spx`, "Serial Interfaces (SIO)" and "Pinouts — Serial I/O
//!    Pinouts", <https://psx-spx.consoledev.net/serialinterfacessio/>,
//!    <https://psx-spx.consoledev.net/pinouts/>. Community specification.
//! 2. ADR-0040 §2.7, `docs/adr/0040-multi-machine-bench.md:338-380`.

/// One system clock (`33,868,800 Hz`) between driving outputs and delivering
/// them to the peer's inputs (quirk 2, U-4554).
pub const LATENCY_CLOCKS: u64 = 1;

/// Maximum valid 3-bit wire value on the connector.
pub const MAX_WIRE: u64 = 0b111;

/// The three directional signals on one side of the `SCPH-1040` cable.
///
/// As outputs: `data = TXD`, `flow = RTS`, `ready = DTR`.
/// As inputs:  `data = RXD`, `flow = CTS`, `ready = DSR`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SerialPins {
    /// Serial data line (`TXD` / `RXD`): `true` = idle/mark high, `false` = start/space low.
    pub data: bool,
    /// Hardware flow control (`RTS` / `CTS`): `true` = on/asserted, `false` = off.
    pub flow: bool,
    /// Data-set handshake (`DTR` / `DSR`): `true` = on/asserted, `false` = off.
    pub ready: bool,
}

impl SerialPins {
    /// Idle power-on / reset state: `TXD`/`RXD` high, `RTS`/`CTS` off, `DTR`/`DSR` off.
    pub const IDLE: Self = Self {
        data: true,
        flow: false,
        ready: false,
    };

    /// Encode the three pins into bits `0..=2` of a bench connector value.
    #[must_use]
    pub const fn encode(self) -> u64 {
        (self.data as u64) | ((self.flow as u64) << 1) | ((self.ready as u64) << 2)
    }

    /// Decode a bench connector value, refusing out-of-range bits.
    #[must_use]
    pub const fn decode(value: u64) -> Option<Self> {
        if value > MAX_WIRE {
            return None;
        }
        Some(Self {
            data: value & 1 != 0,
            flow: value & 2 != 0,
            ready: value & 4 != 0,
        })
    }
}

impl Default for SerialPins {
    fn default() -> Self {
        Self::IDLE
    }
}

/// Cross the two console ends in receiving-end order. The bench supplies at
/// most one drive per end, sorted by driving end.
pub fn cross(driven: &[(u8, u64)]) -> impl Iterator<Item = (u8, u64)> {
    driven.iter().rev().map(|&(end, value)| (end ^ 1, value))
}
