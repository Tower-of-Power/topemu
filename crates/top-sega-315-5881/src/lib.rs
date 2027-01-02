// SPDX-License-Identifier: MPL-2.0
//! # Sega 315-5881 stream decryption and decompression
//!
//! ## Overview
//!
//! The chip sits between a cartridge and the host. The host gives it a source
//! address and a 16-bit sequence key, then reads words from one port. For
//! each stream the chip reads the source in order, deciphers every word and
//! expands the blocks that are compressed. The label of a chip (317-xxxx)
//! names the game key inside. Used on NAOMI M2 cartridges, ST-V, Model 2 and
//! Model 3.
//!
//! \[1] and \[2] are the same work, so the sections below are `single-source`
//! unless they say something else.
//!
//! ## Interface
//!
//! [`Sega315_5881::begin`] starts a stream. [`Sega315_5881::clock`] takes one
//! source word or gives one output word. The host board owns the registers,
//! the byte order of its source and the meaning of a source address. It
//! offers the word at [`State::source`]. On every known board the first byte
//! in the source is the high half of a source word.
//!
//! ## Cipher
//!
//! Counter mode over two Feistel networks of four rounds, with the structure
//! of the CPS-2 program cipher. `cipher.rs` specifies the rounds and how a key
//! selects them. `tables.rs` holds the S-boxes, the wiring of the key bits and
//! the code trees of the stream format.
//! ```text
//! seed      = first(source address bits 15..0, game key, sequence key)
//! plaintext = second(ciphertext, game key, sequence key, seed)
//! ```
//!
//! ## Stream format
//!
//! Rotate each plain word right by two bits. The stream is the result, read
//! from the top bit. Blocks follow each other until the host stops reading:
//! ```text
//! 1 bit   the block is compressed
//! 9 bits  bytes in a line, less one
//! 8 bits  lines, less one
//! ...     contents
//! ```
//! A plain block holds its bytes, eight bits each. A compressed block holds
//! a series of runs. A code gives the length of the run (1 to 8) and how to
//! fill it: with a byte that follows the code, or from the line above, in
//! the same column, one to the right or one to the left. The neighbour column
//! wraps at the line width. Each run ends within its line.
//!
//! ## Behaviour and quirks
//!
//! 1. Two output bytes make one word, the first in the high half, as in a
//!    source word. NAOMI and ST-V both get it in this order \[2,3]. The value
//!    that `do_decrypt` of \[1] returns has the halves the other way round.
//!    Power Stone on NAOMI unpacks such a stream and starts it again when a tag
//!    in it is wrong: with this order all the tags of its 0xACB0 bytes are
//!    right (`observed`).
//! 2. A block starts at a word of the source. What is left of the last word
//!    of the block before it is skipped. \[1] states the same rule through a
//!    count of remaining bits. After a compressed block and then a plain one
//!    it reuses an old count, which is not reproduced here. `choice`, U-5849.
//! 3. The code tree depends on the place in the line: the first byte, each
//!    of the last seven, or any other. \[1] finds the last seven with the low
//!    three bits of the column, which is the same for widths that are a
//!    multiple of eight. Only the distance to the end fits other widths,
//!    because then no run passes the end. `choice`, U-5849.
//! 4. The line above survives from block to block and from stream to stream
//!    \[1]. It is zero after power-on. `single-source`.
//! 5. The counter is the address of each word, so a stream that starts in
//!    the middle of another one deciphers the same way. It takes 16 bits, and
//!    boards place work RAM at a multiple of 65536 words \[1]. `single-source`.
//!
//! ## Known unknowns
//!
//! Only 30 bits of the game key are known. The part probably has 64, and the
//! others never change among the chips that were read \[1]. Two halves of
//! S-boxes are unknown for the same reason (`tables`). No known key reaches
//! them. How long the chip needs for a word is not measured. U-6052 tracks
//! its strobes and its ready flag. U-5849 has two cases of the stream format.
//!
//! ## References
//!
//! - \[1] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   `src/mame/sega/315-5881_crypt.cpp`: 202–306 (streams and keys), 307–634
//!   (S-boxes and key wiring), 663–775 (cipher), 778–845 (blocks) and
//!   848–1013 (codes and lines). Derived from the hardware by the authors
//!   named there.
//! - \[2] Flycast fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc,
//!   `core/hw/naomi/decrypt.cpp:640–816` and `naomi_cart.cpp:1040–1113`. The
//!   same work as \[1], with the byte order of NAOMI.
//! - \[3] MAME, the same commit, `src/mame/sega/naomim2.cpp:145–152`,
//!   `naomibd.cpp:145–161` and `stv.cpp:345–364`: what each host makes of the
//!   output bytes.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use cipher::Cipher;
use tables::{CODE_BITS, CODES};
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};

mod cipher;
mod tables;
#[cfg(test)]
mod tests;

/// The known bits of a game key.
pub const KEY_MASK: u32 = (1 << 30) - 1;

const LINE: usize = 512;
const WORD_BITS: u8 = 16;
const HEADER_BITS: u8 = 18;
const COMPRESSED: u32 = 1 << 17;
/// Largest block: 512 bytes in each of 256 lines.
const MAX_BLOCK: u32 = 512 * 256;

/// What the next stream bits are, or what the chip gives without any.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Stage {
    Header = 0,
    Plain = 1,
    Code = 2,
    Byte = 3,
    Run = 4,
}
pod_enum!(Stage: u8 { Header = 0, Plain = 1, Code = 2, Byte = 3, Run = 4 });

/// Where the bytes of a run come from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
enum Fill {
    Literal = 0,
    Above = 1,
    Right = 2,
    Left = 3,
}
pod_enum!(Fill: u8 { Literal = 0, Above = 1, Right = 2, Left = 3 });

/// Registers, decoder position and the two line buffers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    source: u32,
    sequence: u16,
    /// Unread stream bits from the top down, zeros below them.
    bits: u32,
    count: u8,
    stage: Stage,
    fill: Fill,
    literal: u8,
    run: u8,
    width: u16,
    column: u16,
    /// Bytes left in the block.
    remaining: u32,
    /// First half of the next output word.
    first: Option<u8>,
    /// The line being written. The other one is the line above.
    line: bool,
    lines: [[u8; LINE]; 2],
}

pod_struct!(State {
    1 => source: u32,
    2 => sequence: u16,
    3 => bits: u32,
    4 => count: u8 => 0..33,
    5 => stage: Stage,
    6 => fill: Fill,
    7 => literal: u8,
    8 => run: u8 => 0..9,
    9 => width: u16 => 1..513,
    10 => column: u16 => 0..512,
    11 => remaining: u32 => 0..131_073,
    12 => first: Option<u8>,
    13 => line: bool,
    14 => lines: [[u8; LINE]; 2],
});

enum Step {
    Starved,
    Silent,
    Byte(u8),
}

impl State {
    /// Power-on state.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            source: 0,
            sequence: 0,
            bits: 0,
            count: 0,
            stage: Stage::Header,
            fill: Fill::Literal,
            literal: 0,
            run: 0,
            width: 1,
            column: 0,
            remaining: 0,
            first: None,
            line: false,
            lines: [[0; LINE]; 2],
        }
    }

    /// Word address that the chip reads next.
    #[must_use]
    pub const fn source(&self) -> u32 {
        self.source
    }

    /// Sequence key of the stream.
    #[must_use]
    pub const fn sequence(&self) -> u16 {
        self.sequence
    }

    fn valid(&self) -> bool {
        let clean = self.count == 32 || self.bits << self.count == 0;
        let block = (1..=MAX_BLOCK).contains(&self.remaining) && self.column < self.width;
        let stage = match self.stage {
            Stage::Header => self.remaining == 0 && self.column == 0 && self.count % WORD_BITS == 0,
            Stage::Plain => block && self.column == 0,
            Stage::Code | Stage::Byte | Stage::Run => {
                // A compressed block ends together with a line.
                block && (self.remaining + u32::from(self.column)) % u32::from(self.width) == 0
            }
        };
        clean && stage && (self.run != 0) == matches!(self.stage, Stage::Byte | Stage::Run)
    }

    const fn skip(&mut self, bits: u8) {
        self.bits <<= bits;
        self.count -= bits;
    }

    fn take(&mut self, bits: u8) -> Option<u32> {
        (self.count >= bits).then(|| {
            let value = self.bits >> (32 - bits);
            self.skip(bits);
            value
        })
    }

    fn take_byte(&mut self) -> Option<u8> {
        self.take(8).map(|value| value.to_le_bytes()[0])
    }

    /// Append a plain word. Every stage asks for one only below 17 bits.
    fn feed(&mut self, plain: u16) {
        let word = u32::from(plain.rotate_right(2)) << WORD_BITS;
        self.bits |= word >> self.count;
        self.count += WORD_BITS;
        self.source = self.source.wrapping_add(1);
    }

    fn open(&mut self, header: u32) {
        let width = ((header >> 8) & 0x1ff) + 1;
        self.width = u16::try_from(width).unwrap_or(1);
        self.remaining = width * ((header & 0xff) + 1);
        self.stage = if header & COMPRESSED == 0 {
            Stage::Plain
        } else {
            Stage::Code
        };
    }

    fn close_byte(&mut self) {
        self.remaining -= 1;
        if self.remaining == 0 {
            self.stage = Stage::Header;
            self.skip(self.count % WORD_BITS);
        }
    }

    /// The code at the head of the stream. None when it is not complete yet.
    fn code(&self) -> Option<tables::Code> {
        let tree = match self.width - self.column {
            _ if self.column == 0 => 0,
            left @ 1..=7 => 9 - usize::from(left),
            _ => 1,
        };
        let window = self.bits >> (32 - CODE_BITS);
        let mut end = 0;
        CODES[tree]
            .iter()
            .find(|(length, ..)| {
                end += 1 << (CODE_BITS - length);
                window < end
            })
            .filter(|(length, ..)| *length <= self.count)
            .copied()
    }

    fn run_byte(&mut self) -> u8 {
        let column = usize::from(self.column);
        let width = usize::from(self.width);
        let above = &self.lines[usize::from(!self.line)];
        let byte = match self.fill {
            Fill::Literal => self.literal,
            Fill::Above => above[column],
            Fill::Right => above[(column + 1) % width],
            Fill::Left => above[(column + width - 1) % width],
        };
        self.lines[usize::from(self.line)][column] = byte;
        self.column += 1;
        self.run -= 1;
        if self.column == self.width {
            self.column = 0;
            self.run = 0;
            self.line = !self.line;
        }
        if self.run == 0 {
            self.stage = Stage::Code;
        }
        self.close_byte();
        byte
    }

    fn step(&mut self) -> Step {
        match self.stage {
            Stage::Header => self.take(HEADER_BITS).map_or(Step::Starved, |header| {
                self.open(header);
                Step::Silent
            }),
            Stage::Plain => self.take_byte().map_or(Step::Starved, |byte| {
                self.close_byte();
                Step::Byte(byte)
            }),
            Stage::Code => self.code().map_or(Step::Starved, |(length, fill, run)| {
                self.skip(length);
                self.fill = fill;
                self.run = run;
                self.stage = if fill == Fill::Literal {
                    Stage::Byte
                } else {
                    Stage::Run
                };
                Step::Silent
            }),
            Stage::Byte => self.take_byte().map_or(Step::Starved, |byte| {
                self.literal = byte;
                self.stage = Stage::Run;
                Step::Silent
            }),
            Stage::Run => Step::Byte(self.run_byte()),
        }
    }
}

/// One fitted chip.
#[derive(Clone, Debug)]
pub struct Sega315_5881 {
    key: u32,
    cipher: Cipher,
    state: State,
}

impl Sega315_5881 {
    /// Fit a chip with its game key, in the bit order of \[1].
    #[must_use]
    pub fn new(key: u32) -> Self {
        Self {
            key,
            cipher: Cipher::new(key, 0),
            state: State::reset(),
        }
    }

    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    pub fn power_on(&mut self) {
        *self = Self::new(self.key);
    }

    /// Start a stream at a word address. The line buffers keep their bytes.
    pub fn begin(&mut self, source: u32, sequence: u16) {
        self.cipher = Cipher::new(self.key, sequence);
        self.state = State {
            source,
            sequence,
            lines: self.state.lines,
            line: self.state.line,
            ..State::reset()
        };
    }

    /// Give the next output word, or take `word`, the one at
    /// [`State::source`], and give None.
    ///
    /// An output word can be ready without a source word. Then `word` is
    /// ignored and [`State::source`] does not move. So a board may offer a word
    /// that the chip never takes, also one past the end of its ROM.
    pub fn clock(&mut self, word: u16) -> Option<u16> {
        loop {
            match self.state.step() {
                Step::Starved => {
                    let counter = self.state.source.to_le_bytes();
                    let counter = u16::from_le_bytes([counter[0], counter[1]]);
                    self.state.feed(self.cipher.decipher(counter, word));
                    return None;
                }
                Step::Silent => {}
                Step::Byte(byte) => match self.state.first.take() {
                    None => self.state.first = Some(byte),
                    Some(first) => return Some(u16::from_be_bytes([first, byte])),
                },
            }
        }
    }
}

impl Stateful for Sega315_5881 {
    type Scalars = State;
    type Config = ();

    const CHUNK: [u8; 4] = *b"5881";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }

    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }

    fn load_scalars(&mut self, state: &State) {
        self.cipher = Cipher::new(self.key, state.sequence);
        self.state = *state;
    }

    fn validate(state: &State, (): &()) -> Result<(), StateError> {
        if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
