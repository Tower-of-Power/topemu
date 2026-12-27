// SPDX-License-Identifier: MPL-2.0
//! The SPB640: a 64-entry FIFO of ten-bit words on the serial speech bus.

use top_state::{Pod, StateError};

/// Entries in the FIFO.
pub const FIFO_DECLES: u8 = 64;
const WORD_BITS: u8 = 10;
const WORD_MASK: u16 = 0x03ff;
const RESET_BIT: u16 = 0x0400;

/// What a host write did.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FifoWrite {
    /// The word was queued.
    Stored,
    /// The FIFO was full; the word was lost.
    Dropped,
    /// Bit 10 was set: the FIFO is empty now, and the board must reset the
    /// speech processor as well.
    Reset,
}

/// The FIFO and its serial output position.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Fifo {
    #[id(1)]
    words: [u16; FIFO_DECLES as usize],
    /// Index of the oldest word.
    #[id(2)]
    first: u8,
    /// Words held, 0..=64.
    #[id(3)]
    held: u8,
    /// Bits of the oldest word already sent, 0..=9.
    #[id(4)]
    sent: u8,
}

impl Fifo {
    /// The empty FIFO.
    pub const EMPTY: Self = Self {
        words: [0; FIFO_DECLES as usize],
        first: 0,
        held: 0,
        sent: 0,
    };

    /// Whether a write would be lost.
    #[must_use]
    pub const fn full(&self) -> bool {
        self.held >= FIFO_DECLES
    }

    /// Words held, counting a partly sent one.
    #[must_use]
    pub const fn held(&self) -> u8 {
        self.held
    }

    /// A host write.
    pub fn write(&mut self, word: u16) -> FifoWrite {
        if word & RESET_BIT != 0 {
            *self = Self::EMPTY;
            return FifoWrite::Reset;
        }
        if self.full() {
            return FifoWrite::Dropped;
        }
        let slot = (self.first + self.held) % FIFO_DECLES;
        self.words[usize::from(slot)] = word & WORD_MASK;
        self.held += 1;
        FifoWrite::Stored
    }

    /// The next bit, least significant first, or `None` when empty.
    pub fn bit(&mut self) -> Option<bool> {
        if self.held == 0 {
            return None;
        }
        let value = self.words[usize::from(self.first)] >> self.sent & 1 != 0;
        self.sent += 1;
        if self.sent >= WORD_BITS {
            self.advance();
        }
        Some(value)
    }

    /// A branch to the FIFO: the rest of a partly sent word is discarded.
    pub fn align(&mut self) {
        if self.sent != 0 {
            self.advance();
        }
    }

    fn advance(&mut self) {
        self.first = (self.first + 1) % FIFO_DECLES;
        self.held -= 1;
        self.sent = 0;
    }

    /// Buffered words in serial output order, including the whole of a
    /// partly transmitted word. Inspection leaves the read position alone.
    #[must_use]
    pub fn words(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        (0..self.held).map(|offset| self.words[usize::from((self.first + offset) % FIFO_DECLES)])
    }

    /// Bits already sent from the oldest word, zero for an empty queue.
    #[must_use]
    pub const fn sent(&self) -> u8 {
        self.sent
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when a counter or word is out
    /// of range.
    pub fn validate(&self) -> Result<(), StateError> {
        let counters = self.first < FIFO_DECLES
            && self.held <= FIFO_DECLES
            && self.sent < WORD_BITS
            && (self.held != 0 || self.sent == 0);
        if counters && self.words.iter().all(|word| word & !WORD_MASK == 0) {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
