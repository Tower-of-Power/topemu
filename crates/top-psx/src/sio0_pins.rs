// SPDX-License-Identifier: MPL-2.0
//! The clock and data lines of serial interface 0, one edge at a time.
//!
//! # Used in
//!
//! - Arcade boards that wire bit-serial devices to the interface, such as
//!   the Sony ZN boards with their input controller and CAT702 chips \[2].
//! - No console needs it: a pad and a memory card take and give whole bytes
//!   ([`crate::sockets`]).
//!
//! # Overview
//!
//! [`crate::sio0`] has the registers and gives the time of a whole byte.
//! [`ByteShift`] runs beside it while a byte moves and gives the edges
//! inside that byte. The registers work the same with and without it.
//!
//! 1. [`crate::ControllerPort::start`] returns a byte. The board makes a
//!    [`ByteShift`] from it and from the bit time at that moment.
//! 2. The board passes time up to [`ByteShift::wait`], then takes each edge
//!    that is due with [`ByteShift::edge`], and shows it to the devices.
//! 3. On a rising edge the board gives the level of the data input to
//!    [`ByteShift::sample`].
//! 4. When the port says that the byte has ended, the board hands
//!    [`ByteShift::received`] to [`crate::ControllerPort::finish`].
//!
//! The other lines need nothing new. The select lines follow
//! [`crate::ControllerPort::selected`], and the DSR input is
//! [`crate::ControllerPort::set_acknowledge`].
//!
//! # Register / port map
//!
//! None. The registers are those of [`crate::sio0`].
//!
//! # Behaviour and quirks
//!
//! 1. The clock is high when idle. It falls at the start of a bit and rises
//!    in the middle \[1].
//! 2. The interface changes its output on the falling edge and reads its
//!    input on the rising edge \[1]. The lowest bit goes first \[1].
//! 3. The first edge comes with the start of the byte, and the last one half
//!    a bit before its end (`choice`; \[1] does not time the edges).
//! 4. A data input that nothing drives reads one.
//! 5. The bit time is fixed at the start, as in [`crate::sio0`], note 5.
//!
//! # Known unknowns
//!
//! - U-6000: when the devices of a ZN board drive the shared lines.
//!
//! # References
//!
//! 1. `psx-spx`, "Controllers and Memory Cards" (port signals) and "Serial
//!    Interfaces (SIO)",
//!    <https://psx-spx.consoledev.net/controllersandmemorycards/> and
//!    <https://psx-spx.consoledev.net/serialinterfacessio/>. Community
//!    specification.
//! 2. `docs/research/psx-arcade/README.md`, section 5.

use top_state::pod_struct;

/// Edges of the clock in one byte.
const EDGES: u8 = 16;

/// An edge of the serial clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClockEdge {
    /// The data output changes to this level.
    Fall { data: bool },
    /// The data input is read.
    Rise,
}

/// One byte on its way through the pins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ByteShift {
    sent: u8,
    received: u8,
    /// Edges that have happened.
    edges: u8,
    bit_clocks: u32,
    /// Clocks until the next edge.
    left: u32,
}

pod_struct!(ByteShift {
    1 => sent: u8,
    2 => received: u8,
    3 => edges: u8 => 0..17,
    4 => bit_clocks: u32,
    5 => left: u32,
});

impl ByteShift {
    /// A byte that starts now, with this many system clocks per bit
    /// ([`crate::ControllerPort::clocks_per_bit`]).
    #[must_use]
    pub const fn new(byte: u8, bit_clocks: u32) -> Self {
        Self {
            sent: byte,
            received: 0xff,
            edges: 0,
            bit_clocks,
            left: 0,
        }
    }

    /// Clocks until the next edge, or `None` after the last one.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.edges < EDGES {
            Some(self.left)
        } else {
            None
        }
    }

    /// Lets time pass. A step must not be longer than [`ByteShift::wait`].
    pub const fn step(&mut self, clocks: u32) {
        self.left = self.left.saturating_sub(clocks);
    }

    /// Takes the edge that is due now, if there is one. Two edges can be due
    /// at the same clock when a bit takes one clock.
    pub const fn edge(&mut self) -> Option<ClockEdge> {
        if self.edges >= EDGES || self.left > 0 {
            return None;
        }
        let half = self.bit_clocks / 2;
        let bit = self.edges / 2;
        let falls = self.edges.is_multiple_of(2);
        self.edges += 1;
        Some(if falls {
            self.left = half;
            ClockEdge::Fall {
                data: (self.sent >> bit) & 1 != 0,
            }
        } else {
            self.left = self.bit_clocks - half;
            ClockEdge::Rise
        })
    }

    /// The level of the clock line: high when idle (quirk 1).
    #[must_use]
    pub const fn clock_high(&self) -> bool {
        self.edges.is_multiple_of(2)
    }

    /// Reads the data input. The board calls it once for each
    /// [`ClockEdge::Rise`], with `true` for a line that nothing drives
    /// (quirk 4).
    pub fn sample(&mut self, level: bool) {
        self.received = (self.received >> 1) | (u8::from(level) << 7);
    }

    /// The byte that came in, complete after the last edge.
    #[must_use]
    pub const fn received(&self) -> u8 {
        self.received
    }
}
