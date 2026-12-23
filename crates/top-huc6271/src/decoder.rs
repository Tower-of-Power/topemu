// SPDX-License-Identifier: MPL-2.0
use top_bus::Size;
use top_state::{
    MemBlock, MemClass, MemId, StateError, Stateful, file::Schema, pod_enum, pod_struct,
};

use crate::jpeg::{Jpeg, Output};
use crate::{
    BLOCK_JPEG, BLOCK_JPEG_TABLES, BLOCK_RLE_FIRST, CONTROL_ENABLE, CONTROL_ENDLESS_SCROLL,
    HEADER_SCAN_LIMIT, STRIP_HEIGHT, STRIP_WIDTH,
};

const ROWS: u8 = 16;
const FRAME_STRIPS: usize = 16;
const PIXELS: usize = STRIP_HEIGHT * STRIP_WIDTH;
const STRIP_BYTES: usize = 3 * PIXELS;
const STRIPS: MemId = MemId {
    path: *b"RBOW",
    key: 1,
};
const FRAME: MemId = MemId {
    path: *b"RBOW",
    key: 2,
};

/// Output to the mixer, before palette lookup, chroma key or blending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pixel {
    #[default]
    Transparent,
    Palette(u8),
    Yuv {
        y: u8,
        u: u8,
        v: u8,
    },
}

/// A 256-pixel line at the RAINBOW output.
pub type Line = [Pixel; STRIP_WIDTH];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Invalid,
    Palette,
    Yuv,
}
pod_enum!(Kind: u8 { Invalid = 0, Palette = 1, Yuv = 2 });

/// Byte sink phase for debugger inspection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Search,
    Marker,
    SizeHigh,
    SizeLow,
    SkipTables,
    Tables,
    Rle,
    Jpeg,
    Complete,
    Malformed,
    Disabled,
    NoHeader,
    Underrun,
}
pod_enum!(Phase: u8 {
    Idle = 0, Search = 1, Marker = 2, SizeHigh = 3, SizeLow = 4,
    SkipTables = 5, Tables = 6, Rle = 7, Jpeg = 8, Complete = 9,
    Malformed = 10, Disabled = 11, NoHeader = 12, Underrun = 13
});

impl Phase {
    fn takes_input(self) -> bool {
        matches!(
            self,
            Self::Search
                | Self::Marker
                | Self::SizeHigh
                | Self::SizeLow
                | Self::SkipTables
                | Self::Tables
                | Self::Rle
                | Self::Jpeg
        )
    }

    fn searching(self) -> bool {
        matches!(
            self,
            Self::Search | Self::Marker | Self::SizeHigh | Self::SizeLow | Self::SkipTables
        )
    }
}

/// Side-effect-free register readback for the debugger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registers {
    pub hscroll: u16,
    pub control: u16,
    pub null_yuv: [u16; 3],
    pub hsync: u16,
}

impl Registers {
    const RESET: Self = Self {
        // Reset clears HSCROLL, CONTROL and the three null registers (crate
        // header, "Register map"), so decoding starts disabled.
        hscroll: 0,
        control: 0,
        null_yuv: [0; 3],
        // The spec gives no reset value for HSYNC. It has no known effect and
        // the port is write only, so no program can see this zero.
        hsync: 0,
    };
}

impl Default for Registers {
    fn default() -> Self {
        Self::RESET
    }
}

pod_struct!(Registers {
    1 => hscroll: u16, 2 => control: u16, 3 => null_yuv: [u16; 3], 4 => hsync: u16,
});

/// Snapshot of the live decoder counters and byte sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecoderView {
    pub registers: Registers,
    pub phase: Phase,
    pub window_remaining: u8,
    pub read_row: u8,
    pub block_type: u8,
    pub stored_bytes_remaining: u16,
    pub header_bytes_scanned: u16,
    pub no_header: bool,
    pub marker_restart: bool,
    pub rle_pixels: u16,
    pub jpeg_column: u8,
    pub jpeg_block: u8,
    pub jpeg_bits: u8,
}

#[derive(Clone, Copy)]
struct Decode {
    phase: Phase,
    block_type: u8,
    size_high: u8,
    remaining: u16,
    scanned: u16,
    table_at: u8,
    incoming_tables: [[u8; 64]; 2],
    escaped: bool,
    restarted: bool,
    rle_at: u16,
    rle_index: u8,
    rle_extended: bool,
    jpeg: Jpeg,
    null: [u8; 3],
}

impl Default for Decode {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            block_type: 0,
            size_high: 0,
            remaining: 0,
            scanned: 0,
            table_at: 0,
            incoming_tables: [[0; 64]; 2],
            escaped: false,
            restarted: false,
            rle_at: 0,
            rle_index: 0,
            rle_extended: false,
            jpeg: Jpeg::default(),
            null: [0; 3],
        }
    }
}

pod_struct!(Decode {
    1 => phase: Phase, 2 => block_type: u8, 3 => size_high: u8, 4 => remaining: u16,
    5 => scanned: u16, 6 => table_at: u8, 7 => incoming_tables: [[u8; 64]; 2],
    8 => escaped: bool, 9 => restarted: bool, 10 => rle_at: u16, 11 => rle_index: u8,
    12 => rle_extended: bool, 13 => jpeg: Jpeg, 14 => null: [u8; 3],
});

/// Scalar state for the RBOW chunk. Pixel memory uses its own state blocks.
#[derive(Clone, Copy)]
pub struct RainbowState {
    registers: Registers,
    base: [[u8; 64]; 2],
    quant: [[u8; 64]; 2],
    kind: [Kind; 2],
    frame_kind: [Kind; FRAME_STRIPS],
    frame_count: u8,
    front: bool,
    read_row: u8,
    window: u8,
    no_header: bool,
    next_marker: Option<u8>,
    decode: Decode,
}

impl Default for RainbowState {
    fn default() -> Self {
        Self {
            registers: Registers::default(),
            base: [[0; 64]; 2],
            quant: [[0; 64]; 2],
            kind: [Kind::Invalid; 2],
            frame_kind: [Kind::Invalid; FRAME_STRIPS],
            frame_count: 0,
            front: false,
            read_row: 0,
            window: 0,
            no_header: false,
            next_marker: None,
            decode: Decode::default(),
        }
    }
}
pod_struct!(RainbowState {
    1 => registers: Registers, 2 => base: [[u8; 64]; 2], 3 => quant: [[u8; 64]; 2],
    4 => kind: [Kind; 2], 5 => frame_kind: [Kind; FRAME_STRIPS], 6 => frame_count: u8,
    7 => front: bool, 8 => read_row: u8, 9 => window: u8, 10 => no_header: bool,
    11 => next_marker: Option<u8>, 12 => decode: Decode,
});

/// File schema for the `HuC6271` scalar chunk.
pub const SCHEMA: Schema<RainbowState> = Schema {
    tag: Rainbow::CHUNK,
    version: Rainbow::VERSION,
    previous: None,
};

/// Board-independent `HuC6271` decoder with two timed strip buffers.
pub struct Rainbow {
    state: RainbowState,
    strips: MemBlock,
    frame: MemBlock,
}

impl Default for Rainbow {
    fn default() -> Self {
        Self::new()
    }
}

impl Rainbow {
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: RainbowState::default(),
            strips: MemBlock::new(STRIPS, MemClass::Volatile, 2 * STRIP_BYTES),
            frame: MemBlock::new(FRAME, MemClass::Volatile, FRAME_STRIPS * STRIP_BYTES),
        }
    }

    /// Scalar continuation, separate from the decoded pixel blocks.
    #[must_use]
    pub const fn state(&self) -> RainbowState {
        self.state
    }

    pub fn reset(&mut self) {
        self.state = RainbowState::default();
        let _ = self.strips.fill(0, self.strips.len(), 0);
        let _ = self.frame.fill(0, self.frame.len(), 0);
    }

    /// The board routes the port range; the chip sees mirrored low address bits.
    #[must_use]
    pub const fn peek_port(&self, _address: u32) -> u16 {
        0
    }

    #[must_use]
    pub const fn read_port(&self, address: u32) -> u16 {
        self.peek_port(address)
    }

    /// Writes a little-endian bus value packed into its low size bytes.
    pub fn write_port(&mut self, address: u32, data: u32, size: Size) {
        let lane = (address & 3) as usize;
        let bytes = data.to_le_bytes();
        let registers = &mut self.state.registers;
        let target = match address & 0x1c {
            0 => {
                let mut scroll = registers.hscroll.to_le_bytes();
                scroll[lane / 2] = bytes[0];
                registers.hscroll = u16::from_le_bytes(scroll) & 0x1ff;
                return;
            }
            4 => &mut registers.control,
            8 => &mut registers.null_yuv[0],
            12 => &mut registers.null_yuv[1],
            16 => &mut registers.null_yuv[2],
            20 => &mut registers.hsync,
            _ => return,
        };
        let mut current = target.to_le_bytes();
        for (dst, src) in current
            .iter_mut()
            .skip(lane)
            .zip(bytes.into_iter().take(size as usize))
        {
            *dst = src;
        }
        *target = u16::from_le_bytes(current);
    }

    /// Advances one ordinary raster before KING schedules a new strip.
    /// The board skips this call and `take_line` on raster 262.
    pub fn advance_raster(&mut self) {
        if self.state.window == 0 {
            return;
        }
        self.state.window -= 1;
        if self.state.window != 0 {
            return;
        }
        if self.state.decode.phase.takes_input() {
            self.state.decode.phase = Phase::Underrun;
        }
        self.state.front = !self.state.front;
        self.state.read_row = 0;
        self.capture_strip();
    }

    /// Starts a KING transfer at a window boundary. Resets the header latch,
    /// retained marker and decoded frame capture. Returns whether it started.
    pub fn begin_transfer(&mut self) -> bool {
        if self.state.window != 0 {
            return false;
        }
        self.state.no_header = false;
        self.state.next_marker = None;
        self.state.frame_count = 0;
        self.state.frame_kind = [Kind::Invalid; FRAME_STRIPS];
        let _ = self.frame.fill(0, self.frame.len(), 0);
        true
    }

    /// Opens a 16-raster strip window. Returns false if a window is already open.
    /// An accepted window can be transparent and request no bytes.
    pub fn begin_strip(&mut self) -> bool {
        if self.state.window != 0 {
            return false;
        }
        self.state.window = ROWS;
        let back = usize::from(!self.state.front);
        self.state.kind[back] = Kind::Invalid;
        let _ = self.strips.fill(back * STRIP_BYTES, STRIP_BYTES, 0);
        let mut decode = Decode {
            null: self
                .state
                .registers
                .null_yuv
                .map(|v| v.to_le_bytes()[0].wrapping_add(128)),
            ..Decode::default()
        };
        decode.phase = if self.state.registers.control & CONTROL_ENABLE == 0 {
            Phase::Disabled
        } else if self.state.no_header {
            Phase::NoHeader
        } else {
            Phase::Search
        };
        if decode.phase == Phase::Search {
            if let Some(marker) = self.state.next_marker.take() {
                decode.accept_marker(marker);
                decode.scanned = 2;
            }
        }
        self.state.decode = decode;
        true
    }

    /// Reports whether a byte will be accepted now, without advancing decoding.
    #[must_use]
    pub fn wants_byte(&self) -> bool {
        self.state.window != 0 && self.state.decode.phase.takes_input()
    }

    /// Accepts one stored stream byte from KING, returning false if it was refused.
    /// The sender advances its stream position only on acceptance.
    pub fn push_byte(&mut self, byte: u8) -> bool {
        if !self.wants_byte() {
            return false;
        }
        self.consume(byte);
        true
    }

    fn consume(&mut self, byte: u8) {
        let back = usize::from(!self.state.front);
        let decode = &mut self.state.decode;
        if decode.phase.searching() {
            decode.scan(byte);
            self.state.no_header = decode.phase == Phase::NoHeader;
            return;
        }
        let block = back * STRIP_BYTES;
        match decode.phase {
            Phase::Tables => {
                decode.remaining -= 1;
                let at = usize::from(decode.table_at);
                decode.incoming_tables[at / 64][at % 64] = byte;
                decode.table_at += 1;
                if decode.table_at == 128 {
                    self.state.base = decode.incoming_tables;
                    self.state.quant = decode.incoming_tables;
                    decode.phase = Phase::Jpeg;
                }
                if decode.remaining == 0 {
                    decode.phase = Phase::Malformed;
                }
            }
            Phase::Rle => {
                decode.rle(byte, &mut self.strips, block);
                if decode.phase == Phase::Complete {
                    self.state.kind[back] = Kind::Palette;
                }
            }
            Phase::Jpeg => {
                if let Some(marker) = decode.jpeg_byte(
                    byte,
                    &self.state.base,
                    &mut self.state.quant,
                    &mut self.strips,
                    block,
                ) {
                    if decode.restarted {
                        self.state.next_marker = Some(marker);
                        decode.phase = Phase::Malformed;
                    } else {
                        let null = decode.null;
                        *decode = Decode {
                            null,
                            restarted: true,
                            scanned: 2,
                            ..Decode::default()
                        };
                        decode.accept_marker(marker);
                        let _ = self.strips.fill(block, STRIP_BYTES, 0);
                    }
                }
                if decode.phase == Phase::Complete {
                    self.state.kind[back] = Kind::Yuv;
                }
            }
            _ => {}
        }
    }

    /// Reads the current output row using the current scroll registers.
    #[must_use]
    pub fn peek_line(&self) -> Line {
        let front = usize::from(self.state.front);
        let kind = self.state.kind[front];
        let registers = self.state.registers;
        let row = usize::from(self.state.read_row);
        let scroll = usize::from(registers.hscroll);
        let mask = if registers.control & CONTROL_ENDLESS_SCROLL == 0 {
            0x1ff
        } else {
            0xff
        };
        let data = &self.strips.bytes()[front * STRIP_BYTES..][..STRIP_BYTES];
        core::array::from_fn(|x| pixel(data, kind, row, (x + scroll) & mask))
    }

    /// Takes the output for this raster and advances the read row. Call once
    /// after `advance_raster` and any KING dispatch for this raster.
    #[must_use]
    pub fn take_line(&mut self) -> Line {
        let line = self.peek_line();
        self.advance_output();
        line
    }

    /// Retires the raster's output row when no downstream mixer is mounted.
    pub fn advance_output(&mut self) {
        self.state.read_row = (self.state.read_row + 1) & (ROWS - 1);
        if self.state.read_row == 0 {
            self.state.kind[usize::from(self.state.front)] = Kind::Invalid;
        }
    }

    /// The decoded height in the current transfer, including transparent strips.
    #[must_use]
    pub fn decoded_height(&self) -> usize {
        usize::from(self.state.frame_count) * STRIP_HEIGHT
    }

    /// Inspect an unscrolled row of the current decoded frame. A strip enters
    /// the frame at its promotion edge, even if it is transparent.
    #[must_use]
    pub fn peek_decoded_line(&self, y: usize) -> Option<Line> {
        if y >= self.decoded_height() {
            return None;
        }
        let strip = y / STRIP_HEIGHT;
        let data = &self.frame.bytes()[strip * STRIP_BYTES..][..STRIP_BYTES];
        let kind = self.state.frame_kind[strip];
        Some(core::array::from_fn(|x| {
            pixel(data, kind, y % STRIP_HEIGHT, x)
        }))
    }

    #[must_use]
    pub fn decoder_view(&self) -> DecoderView {
        let s = &self.state;
        let d = &s.decode;
        DecoderView {
            registers: s.registers,
            phase: d.phase,
            window_remaining: s.window,
            read_row: s.read_row,
            block_type: d.block_type,
            stored_bytes_remaining: d.remaining,
            header_bytes_scanned: d.scanned,
            no_header: s.no_header,
            marker_restart: d.restarted,
            rle_pixels: d.rle_at,
            jpeg_column: d.jpeg.column,
            jpeg_block: d.jpeg.block,
            jpeg_bits: d.jpeg.bit_count,
        }
    }

    fn capture_strip(&mut self) {
        let slot = usize::from(self.state.frame_count);
        if slot == FRAME_STRIPS {
            return;
        }
        let front = usize::from(self.state.front);
        let kind = self.state.kind[front];
        if kind != Kind::Invalid {
            let from = front * STRIP_BYTES;
            let _ = self.frame.write(
                slot * STRIP_BYTES,
                &self.strips.bytes()[from..][..STRIP_BYTES],
            );
        }
        self.state.frame_kind[slot] = kind;
        self.state.frame_count += 1;
    }
}

impl Decode {
    fn accept_marker(&mut self, byte: u8) {
        self.phase = match byte {
            BLOCK_RLE_FIRST..=0xf3 | BLOCK_JPEG | BLOCK_JPEG_TABLES => {
                self.block_type = byte;
                Phase::SizeHigh
            }
            _ => Phase::Search,
        };
    }

    fn scan(&mut self, byte: u8) {
        self.scanned += 1;
        match self.phase {
            Phase::Search if byte == 0xff => self.phase = Phase::Marker,
            Phase::Marker => self.accept_marker(byte),
            Phase::SizeHigh => {
                self.size_high = byte;
                self.phase = Phase::SizeLow;
            }
            Phase::SizeLow => self.accept_size(i16::from_be_bytes([self.size_high, byte])),
            Phase::SkipTables => {
                self.remaining -= 1;
                if self.remaining == 0 {
                    self.phase = Phase::Search;
                }
            }
            _ => {}
        }
        if self.phase.searching() && u32::from(self.scanned) == HEADER_SCAN_LIMIT {
            self.phase = Phase::NoHeader;
        }
    }

    fn accept_size(&mut self, size: i16) {
        if size <= 2 {
            self.phase = Phase::Search;
            if self.block_type == BLOCK_JPEG_TABLES {
                self.remaining = 128;
                self.phase = Phase::SkipTables;
            }
        } else {
            self.remaining = size.unsigned_abs();
            self.phase = match self.block_type {
                BLOCK_JPEG_TABLES => Phase::Tables,
                BLOCK_JPEG => Phase::Jpeg,
                _ => Phase::Rle,
            };
        }
    }

    fn rle(&mut self, byte: u8, strips: &mut MemBlock, block: usize) {
        self.remaining -= 1;
        if self.escaped {
            self.escaped = false;
        } else if self.rle_extended || self.remaining >= 2 {
            self.escaped = byte == 0xff;
            if self.rle_extended {
                self.rle_extended = false;
                self.run(u16::from(byte) + 1, strips, block);
            } else {
                let shift = 4 - (self.block_type & 3);
                self.rle_index = byte >> shift;
                let count = byte & ((1 << shift) - 1);
                self.rle_extended = count == 0;
                self.run(u16::from(count), strips, block);
            }
        }
        if self.remaining == 0 {
            self.phase = Phase::Complete;
        }
    }

    fn run(&mut self, count: u16, strips: &mut MemBlock, block: usize) {
        let end = (usize::from(self.rle_at) + usize::from(count)).min(PIXELS);
        let start = usize::from(self.rle_at);
        let _ = strips.fill(block + start, end - start, self.rle_index);
        self.rle_at = u16::try_from(end).unwrap_or(self.rle_at);
    }

    fn jpeg_byte(
        &mut self,
        byte: u8,
        base: &[[u8; 64]; 2],
        quant: &mut [[u8; 64]; 2],
        strips: &mut MemBlock,
        block: usize,
    ) -> Option<u8> {
        // A marker may straddle the declared boundary. Its second byte is
        // look-ahead, and contributes no data bits if it lies outside the block.
        let in_block = self.remaining != 0;
        self.remaining = self.remaining.saturating_sub(1);
        let data = if self.escaped {
            self.escaped = false;
            if byte != 0 {
                return Some(byte);
            }
            in_block.then_some(0xff)
        } else {
            self.escaped = byte == 0xff;
            (!self.escaped).then_some(byte)
        };
        if let Some(data) = data {
            let null = self.null;
            self.jpeg.feed(data, base, quant, |output| {
                write_jpeg(strips, block, null, output);
            });
        }
        if self.remaining == 0 && !self.escaped {
            self.phase = if self.jpeg.complete() {
                Phase::Complete
            } else {
                Phase::Malformed
            };
        }
        None
    }

    fn valid(&self) -> bool {
        u32::from(self.scanned) <= HEADER_SCAN_LIMIT
            && (!self.phase.searching() || u32::from(self.scanned) < HEADER_SCAN_LIMIT)
            && (self.phase != Phase::SkipTables || self.remaining > 0)
            && (self.phase != Phase::Tables || (self.remaining > 0 && self.table_at < 128))
            && (self.phase != Phase::Rle || self.remaining > 0)
            && (self.phase != Phase::Jpeg || self.remaining > 0 || self.escaped)
            && usize::from(self.rle_at) <= PIXELS
            && self.rle_index < 128
            && self.jpeg.valid()
    }
}

fn write_jpeg(strips: &mut MemBlock, strip: usize, null: [u8; 3], output: &Output) {
    match *output {
        Output::Null { start, end } => {
            for (plane, value) in null.into_iter().enumerate() {
                for row in 0..STRIP_HEIGHT {
                    let _ = strips.fill(
                        strip + plane * PIXELS + row * STRIP_WIDTH + start * 16,
                        (end - start) * 16,
                        value,
                    );
                }
            }
        }
        Output::Samples {
            column,
            block,
            samples,
        } => {
            for (y, samples) in samples.into_iter().enumerate() {
                if block < 4 {
                    let row = (block % 2) * 8 + y;
                    let x = column * 16 + (block / 2) * 8;
                    let _ = strips.write(strip + row * STRIP_WIDTH + x, &samples);
                } else {
                    let row = core::array::from_fn::<_, 16, _>(|x| samples[x / 2]);
                    let at = strip + (block - 3) * PIXELS + y * 2 * STRIP_WIDTH + column * 16;
                    let _ = strips.write(at, &row);
                    let _ = strips.write(at + STRIP_WIDTH, &row);
                }
            }
        }
    }
}

fn pixel(data: &[u8], kind: Kind, row: usize, x: usize) -> Pixel {
    if x >= STRIP_WIDTH {
        return Pixel::Transparent;
    }
    let at = row * STRIP_WIDTH + x;
    match kind {
        Kind::Invalid => Pixel::Transparent,
        Kind::Palette => match data[at] & 127 {
            0 => Pixel::Transparent,
            index => Pixel::Palette(index),
        },
        Kind::Yuv => Pixel::Yuv {
            y: data[at],
            u: data[at + PIXELS],
            v: data[at + PIXELS * 2],
        },
    }
}

impl Stateful for Rainbow {
    type Scalars = RainbowState;
    type Config = ();
    const CHUNK: [u8; 4] = *b"RBOW";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &()
    }
    fn save_scalars(&self, out: &mut RainbowState) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &RainbowState) {
        self.state = *src;
    }

    fn validate(s: &RainbowState, (): &()) -> Result<(), StateError> {
        if s.registers.hscroll > 0x1ff
            || s.read_row >= ROWS
            || s.window > ROWS
            || (s.window == 0 && s.decode.phase.takes_input())
            || usize::from(s.frame_count) > FRAME_STRIPS
            || !s.decode.valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    top_state::ordered_blocks!(strips => STRIPS, frame => FRAME);
}
