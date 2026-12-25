// SPDX-License-Identifier: MPL-2.0
//! The registers and the data path of the decoder: queues, command intake,
//! block decoding, status and control (crate header, register map and
//! notes 1 to 3, 11 and 14 to 16).

use crate::block::{
    Planes, coefficient, first_coefficient, inverse_transform, pack_mono4, pack_mono8,
};
use crate::command::{Command, Depth};
use crate::tables::ZAGZIG;
use crate::{BEHAVIOUR_REV, BLOCK_CLOCKS, END_OF_BLOCK, STATUS_RESET};
use top_state::{StateError, pod_struct};

/// Words each of the two queues holds.
const QUEUE: usize = 32;
/// No parameter word is expected.
const NONE_LEFT: u16 = 0xffff;

/// No command is open.
const IDLE: u8 = 0;
/// A decode command is taking compressed data.
const DECODE: u8 = 1;
/// A table command is taking the luma table only.
const QUANT_LUMA: u8 = 2;
/// A table command is taking both quantisation tables.
const QUANT_BOTH: u8 = 3;
/// A scale table command is taking its values.
const SCALE: u8 = 4;

/// Status values of the current block.
const BLOCK_CR: u8 = 4;
const BLOCK_CB: u8 = 5;

/// A queue of 32 words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Queue {
    words: [u32; QUEUE],
    first: u8,
    count: u8,
}

pod_struct!(Queue { 1 => words: [u32; 32], 2 => first: u8 => 0 .. 32, 3 => count: u8 => 0 .. 33 });

impl Queue {
    const EMPTY: Self = Self {
        words: [0; QUEUE],
        first: 0,
        count: 0,
    };

    const fn is_valid(&self) -> bool {
        (self.first as usize) < QUEUE && self.count as usize <= QUEUE
    }

    const fn is_empty(&self) -> bool {
        self.count == 0
    }

    const fn is_full(&self) -> bool {
        self.count as usize == QUEUE
    }

    /// Adds a word. A full queue drops it (note 14).
    fn push(&mut self, word: u32) {
        if !self.is_full() {
            self.words[usize::from(self.first + self.count) % QUEUE] = word;
            self.count += 1;
        }
    }

    fn pop(&mut self) -> Option<u32> {
        if self.is_empty() {
            return None;
        }
        let word = self.words[usize::from(self.first)];
        self.first = (self.first + 1) % QUEUE as u8;
        self.count -= 1;
        Some(word)
    }
}

/// Every stored register of the decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub(crate) revision: u16,
    /// Command bits 28..25, shown in status bits 26..23.
    pub(crate) options: u8,
    /// The block in work, coded as in status bits 18..16.
    pub(crate) block: u8,
    /// Status bits 15..0.
    pub(crate) remaining: u16,
    /// The open command, one of the constants of this module.
    pub(crate) active: u8,
    /// Parameter words a table command has taken.
    pub(crate) received: u8,
    pub(crate) in_enable: bool,
    pub(crate) out_enable: bool,
    pub(crate) luma: [u8; 64],
    pub(crate) chroma: [u8; 64],
    pub(crate) scale: [i16; 64],
    input: Queue,
    output: Queue,
    /// The upper half of the last input word waits.
    half_waits: bool,
    half: u16,
    /// Coefficients of the open block, in raster order.
    block_values: [i16; 64],
    /// Scan position of the next value; 0 is a block boundary.
    scan: u8,
    /// Quantisation scale of the open block.
    block_scale: u8,
    cr: [i8; 64],
    cb: [i8; 64],
    /// Words of the last block on their way to the output queue.
    pixels: [u32; 48],
    pixels_first: u8,
    pixels_end: u8,
    /// System clocks until the last block is done.
    wait: u32,
    /// Output words taken since the decode command, for the reordering.
    taken: u8,
}

impl Snapshot {
    /// The state after power-on. The status is the documented reset
    /// value. The table contents at power-on are not documented; zero is
    /// a choice.
    pub(crate) const RESET: Self = Self {
        revision: BEHAVIOUR_REV,
        options: ((STATUS_RESET >> 23) & 0xf) as u8,
        block: ((STATUS_RESET >> 16) & 7) as u8,
        remaining: STATUS_RESET as u16,
        active: IDLE,
        received: 0,
        in_enable: false,
        out_enable: false,
        luma: [0; 64],
        chroma: [0; 64],
        scale: [0; 64],
        input: Queue::EMPTY,
        output: Queue::EMPTY,
        half_waits: false,
        half: 0,
        block_values: [0; 64],
        scan: 0,
        block_scale: 0,
        cr: [0; 64],
        cb: [0; 64],
        pixels: [0; 48],
        pixels_first: 0,
        pixels_end: 0,
        wait: 0,
        taken: 0,
    };

    /// The behaviour revision this state was taken with.
    #[must_use]
    pub const fn revision(&self) -> u16 {
        self.revision
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::RESET
    }
}

pod_struct!(Snapshot {
    1 => revision: u16, 2 => options: u8, 3 => block: u8, 4 => remaining: u16,
    5 => active: u8, 6 => received: u8, 7 => in_enable: bool, 8 => out_enable: bool,
    9 => luma: [u8; 64], 10 => chroma: [u8; 64], 11 => scale: [i16; 64],
    12 => input: Queue, 13 => output: Queue, 14 => half_waits: bool, 15 => half: u16,
    16 => block_values: [i16; 64], 17 => scan: u8 => 0 .. 64, 18 => block_scale: u8 => 0 .. 64,
    19 => cr: [i8; 64], 20 => cb: [i8; 64], 21 => pixels: [u32; 48],
    22 => pixels_first: u8 => 0 .. 49, 23 => pixels_end: u8 => 0 .. 49, 24 => wait: u32,
    25 => taken: u8,
});

/// The macroblock decoder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mdec {
    s: Snapshot,
}

impl Default for Mdec {
    fn default() -> Self {
        Self::new()
    }
}

impl Mdec {
    /// A decoder in its power-on state.
    #[must_use]
    pub const fn new() -> Self {
        Self { s: Snapshot::RESET }
    }

    /// The canonical state for a board snapshot.
    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.s
    }

    /// Replaces the state with a decoded snapshot. On error the live
    /// decoder is untouched.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if the behaviour revision is not this
    /// build's, or if a field holds a value the hardware field cannot.
    pub fn restore(&mut self, snapshot: Snapshot) -> Result<(), StateError> {
        if snapshot.revision != BEHAVIOUR_REV
            || snapshot.options > 0xf
            || snapshot.block > 5
            || snapshot.active > SCALE
            || !snapshot.input.is_valid()
            || !snapshot.output.is_valid()
            || snapshot.scan > 63
            || snapshot.block_scale > 63
            || snapshot.pixels_first > snapshot.pixels_end
            || snapshot.pixels_end > 48
        {
            return Err(StateError::InvalidScalar);
        }
        self.s = snapshot;
        Ok(())
    }

    /// The luma quantisation table, in scan order as loaded.
    #[must_use]
    pub const fn luma_table(&self) -> &[u8; 64] {
        &self.s.luma
    }

    /// The chroma quantisation table, in scan order as loaded.
    #[must_use]
    pub const fn chroma_table(&self) -> &[u8; 64] {
        &self.s.chroma
    }

    /// The scale table as loaded.
    #[must_use]
    pub const fn scale_table(&self) -> &[i16; 64] {
        &self.s.scale
    }

    /// A read of the status register.
    #[must_use]
    pub fn read_status(&self) -> u32 {
        let s = &self.s;
        let block = if self.depth().is_colour() {
            s.block
        } else {
            BLOCK_CR
        };
        (u32::from(s.output.is_empty()) << 31)
            | (u32::from(s.input.is_full()) << 30)
            | (u32::from(s.active != IDLE) << 29)
            | (u32::from(self.input_request()) << 28)
            | (u32::from(self.output_request()) << 27)
            | (u32::from(s.options) << 23)
            | (u32::from(block) << 16)
            | u32::from(s.remaining)
    }

    /// Whether the decoder asks for a block of 32 input words (note 15).
    #[must_use]
    pub const fn input_request(&self) -> bool {
        self.s.in_enable
            && self.s.input.is_empty()
            && self.s.active != IDLE
            && self.s.remaining != NONE_LEFT
    }

    /// Whether the decoder offers a block of 32 output words (note 15).
    #[must_use]
    pub const fn output_request(&self) -> bool {
        self.s.out_enable && self.s.output.is_full()
    }

    /// A write to the control register.
    pub fn write_control(&mut self, word: u32) {
        if word & (1 << 31) != 0 {
            // The tables survive a reset.
            self.s = Snapshot {
                luma: self.s.luma,
                chroma: self.s.chroma,
                scale: self.s.scale,
                ..Snapshot::RESET
            };
        }
        self.s.in_enable = word & (1 << 30) != 0;
        self.s.out_enable = word & (1 << 29) != 0;
    }

    /// A read of the data register. An empty queue gives zero (`choice`).
    pub fn read_data(&mut self) -> u32 {
        self.take().unwrap_or(0)
    }

    /// Gives one output word to the DMA channel, with the distance in words
    /// from the running address to the place it belongs (note 11).
    pub fn dma_read(&mut self) -> (u32, i32) {
        // Words in a row of one 8x8 block; the narrow formats are not
        // reordered.
        let row = match self.depth() {
            Depth::Mono4 | Depth::Mono8 => 0,
            Depth::Colour24 => 6,
            Depth::Colour15 => 4,
        };
        let offset = if row == 0 {
            0
        } else {
            let line = i32::from(self.s.taken) / row;
            let right = if line >= 8 { 7 * row } else { 0 };
            line % 8 * row - right
        };
        (self.read_data(), offset)
    }

    /// Takes a word from the output queue and goes on with the work.
    fn take(&mut self) -> Option<u32> {
        let word = self.s.output.pop()?;
        // Two blocks side by side repeat the pattern of the reordering.
        let pair = match self.depth() {
            Depth::Colour24 => 96,
            _ => 64,
        };
        self.s.taken = (self.s.taken + 1) % pair;
        self.work();
        Some(word)
    }

    /// A write to the command and parameter register, by the processor or
    /// by the DMA channel.
    pub fn write_data(&mut self, word: u32) {
        self.s.input.push(word);
        self.work();
    }

    /// System clocks until a block is done, if one is in work.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.s.wait == 0 {
            None
        } else {
            Some(self.s.wait)
        }
    }

    /// Lets time pass.
    pub fn step(&mut self, clocks: u32) {
        let mut left = clocks;
        while self.s.wait > 0 && left > 0 {
            let part = left.min(self.s.wait);
            left -= part;
            self.s.wait -= part;
            self.work();
        }
    }

    /// The output format of the last command.
    const fn depth(&self) -> Depth {
        Depth::from_bits((self.s.options >> 2) as u32)
    }

    /// Does everything that is possible without time passing.
    fn work(&mut self) {
        while self.s.wait == 0 {
            while self.s.pixels_first < self.s.pixels_end {
                if self.s.output.is_full() {
                    return;
                }
                let word = self.s.pixels[usize::from(self.s.pixels_first)];
                self.s.output.push(word);
                self.s.pixels_first += 1;
            }
            if self.s.half_waits {
                self.s.half_waits = false;
                self.stream(self.s.half);
                continue;
            }
            if self.s.remaining == NONE_LEFT {
                self.s.active = IDLE;
            }
            let Some(word) = self.s.input.pop() else {
                return;
            };
            if self.s.active == IDLE {
                self.start(word);
                continue;
            }
            self.s.remaining = self.s.remaining.wrapping_sub(1);
            match self.s.active {
                DECODE => {
                    self.s.half = (word >> 16) as u16;
                    self.s.half_waits = true;
                    self.stream(word as u16);
                }
                SCALE => self.load_scale(word),
                _ => self.load_quant(word),
            }
        }
    }

    fn start(&mut self, word: u32) {
        self.s.options = Command::options(word);
        self.s.received = 0;
        let (active, words) = match Command::decode(word) {
            Command::Decode { depth, words, .. } => {
                self.s.output = Queue::EMPTY;
                self.s.scan = 0;
                self.s.taken = 0;
                self.s.block = if depth.is_colour() { BLOCK_CR } else { 0 };
                (DECODE, words)
            }
            Command::SetQuant { colour: true } => (QUANT_BOTH, 32),
            Command::SetQuant { colour: false } => (QUANT_LUMA, 16),
            Command::SetScale => (SCALE, 32),
            Command::None { low } => {
                self.s.remaining = low;
                return;
            }
        };
        self.s.remaining = words.wrapping_sub(1);
        // A count of zero is treated as no parameters (U-4563).
        self.s.active = if words == 0 { IDLE } else { active };
    }

    /// Takes one half word of compressed data (notes 2 and 3).
    fn stream(&mut self, word: u16) {
        let s = &mut self.s;
        let table = if s.block >= BLOCK_CR {
            &s.chroma
        } else {
            &s.luma
        };
        if s.scan == 0 {
            if word == END_OF_BLOCK {
                return;
            }
            s.block_scale = (word >> 10) as u8;
            s.block_values = [0; 64];
            s.block_values[0] = first_coefficient(word, table[0]);
            s.scan = 1;
            return;
        }
        let at = usize::from(s.scan) + usize::from(word >> 10);
        if let Some(&raster) = ZAGZIG.get(at) {
            s.block_values[usize::from(raster)] = coefficient(word, table[at], s.block_scale);
        }
        if at < 63 {
            s.scan = at as u8 + 1;
        } else {
            s.scan = 0;
            self.finish_block();
        }
    }

    /// Transforms the block in work and prepares its pixels.
    fn finish_block(&mut self) {
        let depth = self.depth();
        let s = &mut self.s;
        let samples = inverse_transform(&s.block_values, &s.scale);
        s.wait = BLOCK_CLOCKS;
        match s.block {
            BLOCK_CR => {
                s.cr = samples;
                s.block = BLOCK_CB;
                return;
            }
            BLOCK_CB => {
                s.cb = samples;
                s.block = 0;
                return;
            }
            _ => {}
        }
        let signed = s.options & 2 != 0;
        let planes = Planes {
            cr: &s.cr,
            cb: &s.cb,
            luma: &samples,
            quadrant: s.block,
        };
        let out = &mut s.pixels;
        s.pixels_first = 0;
        s.pixels_end = match depth {
            Depth::Mono4 => pack_mono4(out, &samples, signed),
            Depth::Mono8 => pack_mono8(out, &samples, signed),
            Depth::Colour24 => planes.pack24(out, signed),
            Depth::Colour15 => planes.pack15(out, signed, s.options & 1 != 0),
        };
        if depth.is_colour() {
            // Y1 to Y4, then Cr of the next macroblock.
            s.block += 1;
        }
    }

    /// Stores four table bytes, lowest byte of the word first.
    fn load_quant(&mut self, word: u32) {
        let base = usize::from(self.s.received) * 4;
        let tables = self.s.luma.iter_mut().chain(&mut self.s.chroma);
        for (slot, byte) in tables.skip(base).zip(word.to_le_bytes()) {
            *slot = byte;
        }
        self.s.received += 1;
    }

    /// Stores two scale values, low half of the word first.
    fn load_scale(&mut self, word: u32) {
        let base = usize::from(self.s.received) * 2;
        let halves = [word as i16, (word >> 16) as i16];
        for (slot, half) in self.s.scale.iter_mut().skip(base).zip(halves) {
            *slot = half;
        }
        self.s.received += 1;
    }
}
