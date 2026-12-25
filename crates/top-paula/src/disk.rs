// SPDX-License-Identifier: MPL-2.0
//! The disk controller with no drive connected.
//!
//! ```text
//! DSKLEN   15 DMAEN  14 WRITE  13-0 words
//! DSKBYTR  15 DSKBYT, a byte has come since the last read
//!          14 DMAON  13 copy of WRITE  12 WORDEQUAL  7-0 the byte
//! DSKSYNC  the word to look for
//! ADKCON   10 WORDSYNC, a read waits for DSKSYNC  8 FAST, 2 us per bit
//! ```
//!
//! (Official \[1], appendix A.)
//!
//! # Behaviour and quirks
//!
//! 1. The controller has no input from a drive that says whether there is one.
//!    It takes a bit from the read line at its own rate all the time, and with
//!    no drive all bits are 0. (Consensus \[4]\[5]. `WinUAE` calls the level a
//!    property of the board and has 0 for this console; `U-4992`.)
//! 2. DMA starts when `DSKLEN` is written twice in a row with `DMAEN` set, and
//!    stops at once when it is written with that bit clear. (Official \[1].)
//!    It runs without a drive as well: the words are 0 and `DSKBLK` is raised
//!    after the last. (Consensus \[4]\[5].) A length of zero raises it at once.
//!    (Consensus \[4]\[5].)
//! 3. With `WORDSYNC` a read waits for a word equal to `DSKSYNC`. Without a
//!    drive none comes unless the register is 0. So the usual start of a read
//!    never ends, and raises nothing. (Follows from quirk 1.)
//! 4. `DSKSYN` is raised when the word read becomes equal to `DSKSYNC`, not
//!    while it stays so. (Single source \[4].) Without a drive only a write to
//!    the register can do this.
//!
//! 5. Paula tells Alice once in a line which of the three disk slots it wants.
//!    A word that is ready takes the last slot, two words take the last two and
//!    three take all. (Single source \[6], a capture of a read on an A500.) A
//!    write is assumed to be the same (`U-4992`).
//!
//! The bit rate is 7 colour clocks for 2 microseconds and 14 for 4. The real
//! controller follows the drive, so the rate without one is approximate.
//!
//! References are numbered in the crate header.

use top_state::pod_struct;

/// `DSKLEN`: DMA enable.
pub const DSKLEN_DMAEN: u16 = 0x8000;
/// `DSKLEN`: write to the disk.
pub const DSKLEN_WRITE: u16 = 0x4000;
/// The data word of every read without a drive (quirk 1).
pub const NO_DRIVE_DATA: u16 = 0;

/// [`Disk::mode`]: no DMA.
const OFF: u8 = 0;
/// [`Disk::mode`]: a read that waits for the sync word.
const WAIT: u8 = 1;
/// [`Disk::mode`]: a read.
const READ: u8 = 2;
/// [`Disk::mode`]: a write.
const WRITE: u8 = 3;

/// Words that the controller holds for Alice.
const FIFO_WORDS: u8 = 3;

/// A word that Alice moves for the controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskWord {
    /// Write [`NO_DRIVE_DATA`] to memory.
    ToMemory,
    /// Read a word from memory; it is lost.
    FromMemory,
}

/// State of the controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Disk {
    /// `DSKLEN` as last written.
    pub length: u16,
    /// `DSKSYNC`.
    pub sync: u16,
    /// Words left of the transfer.
    left: u16,
    /// Kind of transfer, a private number.
    mode: u8,
    /// Words ready for Alice.
    words: u8,
    /// Colour clocks since the last byte.
    clock: u16,
    /// One byte of the next word is there.
    half_word: bool,
    /// A byte has come since the last read of `DSKBYTR`.
    byte_ready: bool,
    /// The word read is equal to `DSKSYNC`.
    matched: bool,
}

pod_struct!(Disk {
    1 => length: u16,
    2 => sync: u16,
    3 => left: u16 => 0..0x4000,
    4 => mode: u8 => 0..4,
    5 => words: u8 => 0..4,
    6 => clock: u16 => 0..112,
    7 => half_word: bool,
    8 => byte_ready: bool,
    9 => matched: bool,
});

impl Disk {
    /// No transfer. `DSKSYNC` is 0 and so equal to the word read, but no
    /// interrupt is raised for this.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            length: 0,
            sync: 0,
            left: 0,
            mode: OFF,
            words: 0,
            clock: 0,
            half_word: false,
            byte_ready: false,
            matched: true,
        }
    }

    /// A write to `DSKLEN`; `word_sync` is `WORDSYNC` of `ADKCON`. True when
    /// `DSKBLK` is raised (quirk 2).
    pub const fn write_length(&mut self, value: u16, word_sync: bool) -> bool {
        let both = self.length & value;
        self.length = value;
        if value & DSKLEN_DMAEN == 0 {
            self.mode = OFF;
            return false;
        }
        if both & DSKLEN_DMAEN == 0 {
            return false;
        }
        self.left = value & 0x3FFF;
        self.words = 0;
        self.half_word = false;
        self.mode = if self.left == 0 {
            OFF
        } else if both & DSKLEN_WRITE != 0 {
            WRITE
        } else if word_sync && !self.matched {
            WAIT
        } else {
            READ
        };
        self.left == 0
    }

    /// A write to `DSKSYNC`. True when `DSKSYN` is raised (quirk 4).
    pub const fn write_sync(&mut self, value: u16) -> bool {
        self.sync = value;
        let edge = value == NO_DRIVE_DATA && !self.matched;
        self.matched = value == NO_DRIVE_DATA;
        if edge && self.mode == WAIT {
            self.mode = READ;
        }
        edge
    }

    /// Lets `clocks` pass; `fast` is `FAST` of `ADKCON`.
    pub fn pass(&mut self, clocks: u32, fast: bool) {
        let byte_clocks = if fast { 56 } else { 112 };
        let total = u32::from(self.clock) + clocks;
        let bytes = total / byte_clocks;
        self.clock = ((total % byte_clocks) & 0x7F) as u16;
        if bytes == 0 {
            return;
        }
        if self.length & (DSKLEN_DMAEN | DSKLEN_WRITE) != DSKLEN_WRITE {
            self.byte_ready = true;
        }
        if self.mode == READ || self.mode == WRITE {
            let halves = u32::from(self.half_word) + bytes;
            self.half_word = halves & 1 != 0;
            let words = u32::from(self.words) + halves / 2;
            self.words = u8::try_from(words).map_or(FIFO_WORDS, |words| words.min(FIFO_WORDS));
        }
    }

    /// The disk slots wanted in a line, bit 0 for the first of the three
    /// (quirk 5). It never asks for more words than the transfer has left.
    #[must_use]
    pub const fn slots_wanted(&self) -> u8 {
        if self.mode != READ && self.mode != WRITE {
            return 0;
        }
        match (self.words, self.left) {
            (0, _) | (_, 0) => 0b000,
            (1, _) | (_, 1) => 0b100,
            (2, _) | (_, 2) => 0b110,
            _ => 0b111,
        }
    }

    /// The word Alice can move, and whether it was the last one: then
    /// `DSKBLK` is raised.
    pub const fn take_word(&mut self) -> Option<(DiskWord, bool)> {
        if self.words == 0 || (self.mode != READ && self.mode != WRITE) {
            return None;
        }
        let word = if self.mode == READ {
            DiskWord::ToMemory
        } else {
            DiskWord::FromMemory
        };
        self.words -= 1;
        self.left -= 1;
        let last = self.left == 0;
        if last {
            self.mode = OFF;
        }
        Some((word, last))
    }

    /// Reads `DSKBYTR`; `dma` is the disk enable of `DMACON` with the master
    /// enable. The byte is always 0.
    pub const fn read_byte(&mut self, dma: bool) -> u16 {
        let mut value = 0;
        if self.byte_ready {
            value |= 0x8000;
        }
        if dma && self.mode != OFF {
            value |= 0x4000;
        }
        if self.length & DSKLEN_WRITE != 0 {
            value |= 0x2000;
        }
        if self.matched {
            value |= 0x1000;
        }
        self.byte_ready = false;
        value
    }
}
