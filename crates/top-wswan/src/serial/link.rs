// SPDX-License-Identifier: MPL-2.0
//! # Bandai `WonderSwan` link cable
//!
//! ## Used in
//!
//! Two ASWAN, SPHINX or SPHINX2 consoles, in any combination.
//!
//! ## Overview
//!
//! Each UART has its own clock and independent send and receive buffers
//! (\[1], single-source). The cable crosses the two directions. It has no
//! clock or storage of its own. A connector value represents a complete
//! frame, with its byte in bits 0..7 and the fast rate in bit 8.
//!
//! ## Port map
//!
//! ```text
//! B1  read received byte / write byte to send
//! B3  7 enable, 6 rate (0 = 9600, 1 = 38400), write 5 clears overrun
//!     read 2 send ready, 1 overrun, 0 receive ready
//! B2/B4/B6  interrupt enable / pending / acknowledge, TX bit 0, RX bit 3
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. Start, eight data bits and stop take 3200 or 800 processor clocks.
//!    A replacement write restarts that interval (\[1]\[2], single-source
//!    for the rates, single-source `Mesen2` for replacement). The existing
//!    port countdown owns the entire interval, including across saves.
//! 2. Drive on the last crystal tick of the stop bit. One tick of bench
//!    latency places the byte at the peer on the following edge. This is
//!    an inferred ordering convention (\[3]), not a measured wire delay.
//! 3. Sample enable and speed at completion and reception. Only enabled,
//!    matching normal rates exchange bytes. A full receiver keeps the
//!    first byte and reports overrun (inferred, U-4378). The receiver
//!    asserts its level interrupt before the next processor step (\[4]).
//!
//! ## Known unknowns
//!
//! - U-4378 covers full buffers and disabled ports.
//! - U-4385 covers receive timing and changes of speed or enable in flight.
//!
//! ## References
//!
//! 1. `WSdev`, UART, <https://ws.nesdev.org/wiki/UART>.
//! 2. `Mesen2`, `ref: Mesen2@b9fa69dd:Core/WS/WsSerial.cpp:11-76`.
//! 3. ADR-0040 §2.7 C1–C5, `docs/adr/0040-multi-machine-bench.md:338-361`.
//! 4. `WSdev`, Interrupts, <https://ws.nesdev.org/wiki/Interrupts> and
//!    ADR-0051 §4, `docs/adr/0051-wonderswan-family.md:126-150`.

use super::{Baud, Control, Port};

/// One crystal tick from the last driven tick to the receive edge.
pub const LATENCY: u64 = 1;

/// A two-ended cable with independent directions, in receiving-end order.
/// The bench supplies at most one drive each from ends 0 and 1, in that order.
pub fn cross(driven: &[(u8, u64)]) -> impl Iterator<Item = (u8, u64)> {
    driven.iter().rev().map(|&(end, value)| (end ^ 1, value))
}

impl Port {
    fn link_rate(self, test: bool) -> Option<u64> {
        let control = Control(self.control());
        (control.enable() && !test).then_some(u64::from(control.baud() == Baud::B38400))
    }

    /// The frame just completed, if the transmitter drives the cable.
    #[must_use]
    pub fn frame(&self, byte: u8, test: bool) -> Option<u64> {
        self.link_rate(test).map(|rate| rate << 8 | u64::from(byte))
    }

    /// Receive a complete frame at the current cut. Reject malformed
    /// connector values even if the UART is disabled.
    pub fn receive_frame(&mut self, value: u64, test: bool) -> bool {
        let rate = value >> 8;
        if rate > 1 {
            return false;
        }
        if self.link_rate(test) == Some(rate) {
            self.receive(value.to_le_bytes()[0]);
        }
        true
    }
}
