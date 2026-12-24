// SPDX-License-Identifier: MPL-2.0
//! Interrupt priority, vector and acknowledge.
//!
//! In the order of the bits of `RR3` a higher bit has a higher priority.

use crate::{CHANNEL_A, CHANNEL_B, IP_CHANNEL_A, IP_RECEIVE, IP_TRANSMIT, Scc};

impl Scc {
    /// `RR3` of channel A: pending interrupts.
    #[must_use]
    pub const fn pending(&self) -> u8 {
        self.channels[CHANNEL_A].pending() << IP_CHANNEL_A | self.channels[CHANNEL_B].pending()
    }

    /// The interrupt output is asserted.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.requesting() != 0
    }

    /// The bit of the source that asks for an interrupt, or zero (quirks 3
    /// and 11).
    const fn requesting(&self) -> u8 {
        let source = highest(self.pending());
        if self.master & 0x08 != 0 && source > highest(self.in_service) {
            source
        } else {
            0
        }
    }

    /// Quirk 10.
    pub(crate) const fn vector_with_status(&self) -> u8 {
        let source = highest(self.pending());
        let in_b = if source > 7 {
            source >> IP_CHANNEL_A
        } else {
            source
        };
        let channel = if source > 7 { CHANNEL_A } else { CHANNEL_B };
        let kind = match in_b {
            0 => 3,
            IP_RECEIVE => 2 | self.channels[channel].special() as u8,
            IP_TRANSMIT => 0,
            _ => 1,
        };
        let code = if source > 7 { 4 | kind } else { kind };
        if self.master & 0x10 == 0 {
            (self.vector & 0xF1) | code << 1
        } else {
            let reversed = (code & 1) << 2 | (code & 2) | code >> 2;
            (self.vector & 0x8F) | reversed << 4
        }
    }

    /// An interrupt acknowledge cycle. Returns the vector, or nothing when
    /// the chip does not answer: no request, or `WR9` forbids the vector.
    pub const fn acknowledge(&mut self) -> Option<u8> {
        let source = self.requesting();
        if source == 0 {
            return None;
        }
        let vector = if self.master & 0x01 != 0 {
            self.vector_with_status()
        } else {
            self.vector
        };
        self.in_service |= source;
        if self.master & 0x02 == 0 {
            Some(vector)
        } else {
            None
        }
    }

    pub(crate) const fn reset_highest(&mut self) {
        self.in_service &= !highest(self.in_service);
    }
}

/// The highest set bit alone.
const fn highest(bits: u8) -> u8 {
    if bits == 0 {
        0
    } else {
        0x80 >> bits.leading_zeros()
    }
}
