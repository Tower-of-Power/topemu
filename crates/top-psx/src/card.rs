// SPDX-License-Identifier: MPL-2.0
//! PlayStation memory card.
//!
//! # Used in
//!
//! - The two card slots above the controller ports. They share the serial
//!   interface of the controllers.
//!
//! # Overview
//!
//! 128 KiB in 1,024 frames of 128 bytes, read and written one frame at a time
//! with a checksum \[1]. This module is the protocol. The owner holds the
//! contents, passes them to each exchange and gives them a file.
//!
//! Evidence label: `doc (psx-spx)` \[1] unless a line says otherwise.
//!
//! # Register / port map
//!
//! Byte 0 is the address `0x81`, byte 1 the command. The answer to the
//! command is the flag byte; `0x5a` and `0x5d` follow. Then:
//!
//! | Command | Sent | Answer |
//! |---|---|---|
//! | `0x52` read | frame, high then low | `00`, the high byte |
//! | | ignored | `5c 5d`, frame, 128 bytes, checksum, `47` |
//! | `0x57` write | frame, 128 bytes, checksum | `00`, then each byte sent before |
//! | | ignored | `5c 5d`, result |
//! | `0x53` identify | ignored | `5c 5d 04 00 00 80` |
//!
//! The checksum is the exclusive or of the two frame bytes and the data. The
//! result of a write is `0x47` good, `0x4e` wrong checksum or `0xff` no such
//! frame.
//!
//! # Behaviour and quirks
//!
//! 1. The card acknowledges every byte but the last of a command. After
//!    another address or command it stays silent until the port is selected
//!    again.
//! 2. **Flag byte.** `0x08` after the card was plugged in. A good write
//!    clears it; a read does not.
//! 3. **A frame past the end.** A read answers `ff ff` as the frame and stops
//!    there. A write fails at its end.
//! 4. **Time.** The acknowledge comes about 1,500 clocks after the first bit
//!    of a byte, which is 412 after the last one at the usual rate
//!    (`inferred`). After the seventh byte of a read it takes about 31,000
//!    more.
//! 5. A written frame changes when the byte before the result has passed
//!    (`single-source (Mednafen)` \[2]).
//!
//! # Known unknowns
//!
//! - U-4550: the time of the acknowledge.
//! - U-4553: the write-error flag, and what follows an unknown command.
//!
//! # References
//!
//! 1. `psx-spx`, "Controllers and Memory Cards" (memory card commands),
//!    <https://psx-spx.consoledev.net/controllersandmemorycards/>. Community
//!    specification.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/frontio.c:5358-5630`.
//!    Read for behaviour. It has no identify command and no extra read delay.

use top_state::{MemBlock, MemClass, MemId, pod_struct};

use crate::sockets::Answer;

/// Bytes in a frame.
pub const FRAME_LEN: usize = 128;
/// Frames in a card.
pub const FRAMES: usize = 1_024;
/// Bytes in a card.
pub const CARD_LEN: usize = FRAME_LEN * FRAMES;

/// The contents of a card. The machine owns one for each slot, with or
/// without a card in it.
pub struct CardMemory(MemBlock);

impl CardMemory {
    /// Contents of zeros. `id` names them in the saved state.
    #[must_use]
    pub fn new(id: MemId) -> Self {
        Self(MemBlock::new(id, MemClass::Durable, CARD_LEN))
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.0.bytes()
    }

    /// Replaces the whole contents.
    ///
    /// # Panics
    /// Never: both sides have the length of a card.
    pub fn replace(&mut self, contents: &[u8; CARD_LEN]) {
        assert!(self.0.write(0, contents));
    }

    /// Goes back to zeros.
    ///
    /// # Panics
    /// Never: the range is the whole card.
    pub fn erase(&mut self) {
        for start in (0..CARD_LEN).step_by(FRAME_LEN) {
            assert!(self.0.write(start, &[0; FRAME_LEN]));
        }
    }

    /// The contents as the state codec sees them.
    #[must_use]
    pub const fn block(&self) -> &MemBlock {
        &self.0
    }

    #[must_use]
    pub const fn block_mut(&mut self) -> &mut MemBlock {
        &mut self.0
    }
}

const ADDRESS: u8 = 0x81;
const READ: u8 = 0x52;
const WRITE: u8 = 0x57;
const IDENTIFY: u8 = 0x53;
/// Flag bit of a card that was not written since it was plugged in.
const FLAG_NEW: u8 = 0x08;
const GOOD: u8 = 0x47;
const WRONG_CHECKSUM: u8 = 0x4e;
const NO_FRAME: u8 = 0xff;
/// Clocks from the end of a byte to the acknowledge (note 4).
const ACKNOWLEDGE_DELAY: u32 = 412;
const READ_DELAY: u32 = 31_000;
/// The phase of a card that is silent until it is selected again.
const SILENT: u8 = u8::MAX;

/// Numbers of the bytes where a part of a command starts.
const FRAME_HIGH: u8 = 4;
const FRAME_LOW: u8 = 5;
const READ_LATE: u8 = 6;
const READ_DATA: u8 = 10;
const READ_CHECKSUM: u8 = READ_DATA + FRAME_LEN as u8;
const READ_END: u8 = READ_CHECKSUM + 1;
const WRITE_DATA: u8 = 6;
const WRITE_CHECKSUM: u8 = WRITE_DATA + FRAME_LEN as u8;
const WRITE_COMMIT: u8 = WRITE_CHECKSUM + 2;
const WRITE_END: u8 = WRITE_CHECKSUM + 3;
const IDENTIFY_END: u8 = 9;

/// A memory card without its contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryCard {
    flags: u8,
    /// The number of the next byte.
    phase: u8,
    command: u8,
    frame: u16,
    checksum: u8,
    /// The byte sent before.
    previous: u8,
    result: u8,
    buffer: [u8; FRAME_LEN],
}

pod_struct!(MemoryCard {
    1 => flags: u8, 2 => phase: u8, 3 => command: u8, 4 => frame: u16, 5 => checksum: u8,
    6 => previous: u8, 7 => result: u8, 8 => buffer: [u8; FRAME_LEN],
});

impl Default for MemoryCard {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryCard {
    /// A card that was just plugged in.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            flags: FLAG_NEW,
            phase: 0,
            command: 0,
            frame: 0,
            checksum: 0,
            previous: 0,
            result: 0,
            buffer: [0; FRAME_LEN],
        }
    }

    /// The port was selected: the next byte is an address.
    pub const fn select(&mut self) {
        self.phase = 0;
    }

    /// Exchanges one byte with a card that holds `memory`.
    ///
    /// # Panics
    /// Never: a frame past the end is refused before the write.
    pub fn exchange(&mut self, sent: u8, memory: &mut CardMemory) -> Answer {
        let phase = self.phase;
        if phase == SILENT {
            return Answer::NONE;
        }
        let (data, goes_on) = match phase {
            0 => (0xff, sent == ADDRESS),
            1 => {
                self.command = sent;
                self.checksum = 0;
                (self.flags, matches!(sent, READ | WRITE | IDENTIFY))
            }
            2 => (0x5a, true),
            3 => (0x5d, true),
            _ => match self.command {
                READ => self.read(phase, sent, memory),
                WRITE => self.write(phase, sent, memory),
                _ => match phase {
                    4 => (0x5c, true),
                    5 => (0x5d, true),
                    6 => (0x04, true),
                    7 | 8 => (0x00, true),
                    _ => (0x80, phase < IDENTIFY_END),
                },
            },
        };
        self.previous = sent;
        self.phase = if goes_on { phase + 1 } else { SILENT };
        let late = self.command == READ && phase == READ_LATE;
        Answer {
            data,
            acknowledge: goes_on.then_some(ACKNOWLEDGE_DELAY + if late { READ_DELAY } else { 0 }),
        }
    }

    /// Takes one of the two frame bytes and returns the answer to it.
    fn address(&mut self, phase: u8, sent: u8) -> u8 {
        self.checksum ^= sent;
        if phase == FRAME_HIGH {
            self.frame = u16::from(sent) << 8;
            0
        } else {
            self.frame |= u16::from(sent);
            self.previous
        }
    }

    /// The first byte of the selected frame in the card, if it exists.
    fn start(&self) -> Option<usize> {
        let frame = usize::from(self.frame);
        (frame < FRAMES).then_some(frame * FRAME_LEN)
    }

    fn read(&mut self, phase: u8, sent: u8, memory: &CardMemory) -> (u8, bool) {
        let [high, low] = self.frame.to_be_bytes();
        match (phase, self.start()) {
            (FRAME_HIGH | FRAME_LOW, _) => (self.address(phase, sent), true),
            (READ_LATE, _) => (0x5c, true),
            (7, _) => (0x5d, true),
            // Note 3.
            (8, None) => (0xff, true),
            (_, None) => (0xff, false),
            (8, _) => (high, true),
            (9, _) => (low, true),
            (READ_DATA..READ_CHECKSUM, Some(start)) => {
                let data = memory.bytes()[start + usize::from(phase - READ_DATA)];
                self.checksum ^= data;
                (data, true)
            }
            (READ_CHECKSUM, _) => (self.checksum, true),
            _ => (GOOD, phase < READ_END),
        }
    }

    fn write(&mut self, phase: u8, sent: u8, memory: &mut CardMemory) -> (u8, bool) {
        match phase {
            FRAME_HIGH | FRAME_LOW => (self.address(phase, sent), true),
            WRITE_DATA..WRITE_CHECKSUM => {
                self.buffer[usize::from(phase - WRITE_DATA)] = sent;
                self.checksum ^= sent;
                (self.previous, true)
            }
            WRITE_CHECKSUM => {
                self.checksum ^= sent;
                (self.previous, true)
            }
            WRITE_COMMIT => {
                self.result = self.commit(memory);
                (0x5d, true)
            }
            WRITE_END => (self.result, false),
            _ => (0x5c, true),
        }
    }

    /// Ends a write (notes 2, 3 and 5). The checksum is zero if the sent one
    /// was right.
    fn commit(&mut self, memory: &mut CardMemory) -> u8 {
        if self.checksum != 0 {
            return WRONG_CHECKSUM;
        }
        let Some(start) = self.start() else {
            return NO_FRAME;
        };
        assert!(memory.0.write(start, &self.buffer));
        self.flags &= !FLAG_NEW;
        GOOD
    }
}
