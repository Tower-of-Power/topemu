// SPDX-License-Identifier: MPL-2.0
//! Video controller, "Taos": registers, pixel formats and scan-out (crate
//! header, note 4).
//!
//! The controller has no sprites or tiles: it shows a rectangle of the
//! frame buffer. This file holds the register file, the colour table and the
//! conversion of one stored line to 8-bit RGB triples. The owner keeps the
//! position of the raster and asks here for its [`Timing`].
//!
//! # Register map
//!
//! Words, by offset. A field has its highest bit in bit 31 of the word. All
//! of it is `reference` \[2], \[3].
//!
//! ```text
//! 0x00 frame-buffer address        0x38 horizontal serration
//! 0x04 row length                  0x3C HFP, end of the active pixels
//! 0x08 depth, bit 31: 16 bits      0x40 HPIX, pixels in a line
//! 0x0C scan mode, bits 31-30       0x44 horizontal sync pulse
//! 0x10 even field start            0x48 half line
//! 0x14 odd field start             0x4C vertical back porch, equalised
//! 0x18 horizontal start            0x50 vertical back porch
//! 0x1C end of the convolution      0x54 VAL, first active line
//! 0x20 control, bit 24: output on  0x58 VFP, end of the active lines
//! 0x24 test                        0x5C vertical front porch, equalised
//! 0x2C equalisation                0x60 vertical sync
//! 0x30 breezeway                   0x64 VHLINE, lines in a frame
//! 0x34 HAL, first active pixel     0x68 pins, read
//! 0x6C pin directions  0x70 pins, written  0x74 pin interrupts
//! 0x78 interrupt levels  0x7C enables  0x80 clear  0x90 set
//! 0x8C version, 0xA5     0x94 horizontal early blank
//! ```
//!
//! Pins, from bit 31 down: 0 to 2 are the output switch, active low, for
//! PAL, NTSC and VGA; 4 is high with the disc tray closed; 6 is low in the
//! vertical blank.
//!
//! # Behaviour and quirks
//!
//! 1. **Registers.** Each reads back what was written, but for the pins, the
//!    version and those of note 4 (`reference`). An offset that no source names is refused.
//! 2. **Timing.** The numbers of the timing registers count from the start
//!    of the line and of the frame, and only the six with a name in capitals
//!    shape the picture (`reference`, U-5040). They take effect at a write
//!    of the control register (`reference`).
//! 3. **Scan mode.** Only the progressive mode exists here. The other three
//!    are for a television, and the weights of their filter are not known
//!    (U-5041), so the output does not turn on with them.
//! 4. **Interrupts.** The start of the vertical blank sets bit 21 of the
//!    levels, enabled or not. It stays until software writes a one to that
//!    bit of the clear register: no read and no end of the blank clears it.
//!    The set register sets bits. The interrupt line is active while a level
//!    is set and enabled. Writes to the levels do nothing, and the clear and
//!    set registers read as zero (\[5], the only source; U-5023). Bit 29, which
//!    \[3] calls the vertical blank, is set by nothing but software.

use top_ppc::Size;
use top_state::Pod;

/// Usual width in pixels.
pub const WIDTH: usize = 640;
/// Usual height in lines.
pub const HEIGHT: usize = 480;

/// Stored pixel format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Pod)]
#[repr(u8)]
pub enum Depth {
    /// One byte per pixel, an index into the colour table.
    Indexed8 = 0,
    /// Two bytes per pixel, big-endian: bit 15 unused, then five bits each
    /// of red, green and blue.
    Direct15 = 1,
}

impl Depth {
    /// Bytes one pixel occupies.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Indexed8 => 1,
            Self::Direct15 => 2,
        }
    }
}

/// Byte offset of the first pixel, from the frame-buffer address register.
/// The scale is that of the reference: the top eight bits, in units of two
/// bytes (U-5043).
#[must_use]
pub const fn first_pixel(register: u32) -> usize {
    (register >> 24) as usize * 2
}

/// Bytes from one stored line to the next, from the row length register.
#[must_use]
pub const fn row_bytes(register: u32) -> usize {
    (register >> 20) as usize
}

/// The 256-entry colour table: 8 bits each of red, green and blue, in the
/// top three bytes of a register word (U-5042).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct ColourTable {
    #[id(1)]
    pub entry: [[u8; 3]; 256],
}

impl ColourTable {
    /// A table of black entries.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entry: [[0; 3]; 256],
        }
    }
}

impl Default for ColourTable {
    fn default() -> Self {
        Self::new()
    }
}

/// Convert a 16-bit direct-colour pixel. Each 5-bit component selects one of
/// the first 32 table entries and takes its own colour from it, so software
/// loads the table with a ramp (U-5042).
#[must_use]
pub fn direct15_to_rgb(pixel: u16, table: &ColourTable) -> [u8; 3] {
    let entry = |shift: u32| table.entry[usize::from(pixel >> shift & 0x1F)];
    [entry(10)[0], entry(5)[1], entry(0)[2]]
}

/// Convert one stored line that starts at byte `offset` of `memory` into
/// `out`, one triple per pixel. Returns `false`, leaving `out` untouched,
/// when the line is not wholly inside `memory`.
#[must_use]
pub fn scan_out_line(
    memory: &[u8],
    offset: usize,
    depth: Depth,
    table: &ColourTable,
    out: &mut [[u8; 3]],
) -> bool {
    let Some(len) = out.len().checked_mul(depth.bytes_per_pixel()) else {
        return false;
    };
    let Some(line) = offset
        .checked_add(len)
        .and_then(|end| memory.get(offset..end))
    else {
        return false;
    };
    match depth {
        Depth::Indexed8 => {
            for (pixel, &index) in out.iter_mut().zip(line) {
                *pixel = table.entry[usize::from(index)];
            }
        }
        Depth::Direct15 => {
            for (pixel, pair) in out.iter_mut().zip(line.chunks_exact(2)) {
                *pixel = direct15_to_rgb(u16::from_be_bytes([pair[0], pair[1]]), table);
            }
        }
    }
    true
}

const ADDRESS: usize = 0x00;
const ROW: usize = 0x01;
const DEPTH: usize = 0x02;
const SCAN: usize = 0x03;
const CONTROL: usize = 0x08;
const HAL: usize = 0x0D;
const HFP: usize = 0x0F;
const HPIX: usize = 0x10;
const VAL: usize = 0x15;
const VFP: usize = 0x16;
const VHLINE: usize = 0x19;
const PINS: usize = 0x1A;
const LEVELS: usize = 0x1E;
const ENABLES: usize = 0x1F;
const CLEAR: usize = 0x20;
const VERSION: usize = 0x23;
const SET: usize = 0x24;
/// Words with a register.
const REGISTERS: usize = 0x26;

/// Control bit that turns the output on.
const OUTPUT_ON: u32 = 1 << 24;
/// Level of the vertical blank (U-5023).
const VERTICAL_BLANK: u32 = 1 << 21;
const VERSION_WORD: u32 = 0xA500_0000;
/// The output switch at VGA.
const PINS_VGA: u32 = 0b110 << 29;
const PIN_TRAY_CLOSED: u32 = 1 << 27;
const PIN_NO_BLANK: u32 = 1 << 25;

/// What the pins of the controller show of the board.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pins {
    /// The raster is in the vertical blank.
    pub blank: bool,
    /// The tray of the disc drive is open.
    pub tray_open: bool,
}

/// Something that is not modelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unmodelled {
    /// No source names a register there, or none describes an access of
    /// this size.
    Register,
    /// A scan mode for a television.
    Interlaced,
    /// Timing registers that do not describe a frame.
    Timing,
}

/// The frame that the timing registers describe, in pixels and lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Timing {
    /// Pixels in a line, with its blank.
    #[id(1)]
    pub pixels: u16,
    /// Lines in a frame, with its blank.
    #[id(2)]
    pub lines: u16,
    /// First shown pixel, and the first after the shown ones.
    #[id(3)]
    pub left: u16,
    #[id(4)]
    pub right: u16,
    /// First shown line, and the first after the shown ones.
    #[id(5)]
    pub top: u16,
    #[id(6)]
    pub bottom: u16,
}

impl Timing {
    /// Whether a frame can have this shape.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.left < self.right
            && self.right <= self.pixels
            && self.pixels < 1 << 12
            && self.top < self.bottom
            && self.bottom <= self.lines
            && self.lines < 1 << 12
    }

    /// Whether `line` shows a part of the frame buffer.
    #[must_use]
    pub const fn shows(&self, line: u16) -> bool {
        self.top <= line && line < self.bottom
    }
}

/// The register file and the colour table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct VideoController {
    #[id(1)]
    registers: [u32; REGISTERS],
    #[id(2)]
    table: ColourTable,
}

impl Default for VideoController {
    fn default() -> Self {
        Self::new()
    }
}

/// Distance of an access from the low end of its word and its mask there.
fn lanes(offset: u32, size: Size) -> Option<(u32, u32)> {
    let end = (offset & 3) + size.bytes();
    (end <= 4).then(|| (8 * (4 - end), u32::MAX >> (32 - 8 * size.bytes())))
}

/// The word with the lanes of an access replaced.
fn merge(word: u32, offset: u32, size: Size, value: u32) -> Option<u32> {
    let (shift, mask) = lanes(offset, size)?;
    Some(word & !(mask << shift) | (value & mask) << shift)
}

/// The register at an offset, if a source names it.
fn register(offset: u32) -> Option<usize> {
    let index = (offset >> 2) as usize;
    (index < REGISTERS && !matches!(index, 0x0A | 0x21 | 0x22)).then_some(index)
}

impl VideoController {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            registers: [0; REGISTERS],
            table: ColourTable::new(),
        }
    }

    /// Whether the output is on.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.registers[CONTROL] & OUTPUT_ON != 0
    }

    /// The raster enters the vertical blank.
    pub const fn enter_blank(&mut self) {
        self.registers[LEVELS] |= VERTICAL_BLANK;
    }

    /// Level of the interrupt line.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.registers[LEVELS] & self.registers[ENABLES] != 0
    }

    /// Whether software can have left these values, for a saved state.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.registers[CLEAR] == 0 && self.registers[SET] == 0
    }

    /// Reads a register or a part of it.
    #[must_use]
    pub fn read(&self, offset: u32, size: Size, pins: Pins) -> Option<u32> {
        let (shift, mask) = lanes(offset, size)?;
        let word = match register(offset)? {
            VERSION => VERSION_WORD,
            PINS => {
                let tray = if pins.tray_open { 0 } else { PIN_TRAY_CLOSED };
                let blank = if pins.blank { 0 } else { PIN_NO_BLANK };
                PINS_VGA | tray | blank
            }
            index => self.registers[index],
        };
        Some(word >> shift & mask)
    }

    /// Writes a register or a part of it. Returns whether the write may
    /// change the raster: the owner then asks for [`Self::timing`].
    ///
    /// # Errors
    /// Refuses what is not modelled and changes nothing then.
    pub fn write(&mut self, offset: u32, size: Size, value: u32) -> Result<bool, Unmodelled> {
        let index = register(offset).ok_or(Unmodelled::Register)?;
        let word = merge(self.registers[index], offset, size, value).ok_or(Unmodelled::Register)?;
        // The clear and set registers hold zero, so `word` has only the
        // lanes of this access.
        match index {
            LEVELS => return Ok(false),
            CLEAR => {
                self.registers[LEVELS] &= !word;
                return Ok(false);
            }
            SET => {
                self.registers[LEVELS] |= word;
                return Ok(false);
            }
            _ => {}
        }
        let before = core::mem::replace(&mut self.registers[index], word);
        let fault = if !self.is_on() {
            None
        } else if self.registers[SCAN] >> 30 != 0 {
            Some(Unmodelled::Interlaced)
        } else if index == CONTROL && !self.programmed_timing().is_valid() {
            Some(Unmodelled::Timing)
        } else {
            None
        };
        if let Some(fault) = fault {
            self.registers[index] = before;
            return Err(fault);
        }
        Ok(index == CONTROL)
    }

    /// The frame that the registers describe now, or `None` while the output
    /// is off.
    #[must_use]
    pub fn timing(&self) -> Option<Timing> {
        self.is_on().then(|| self.programmed_timing())
    }

    /// Timing fields as written, even while incomplete or waiting for the
    /// next control write. Only the running raster requires valid bounds.
    #[must_use]
    pub fn programmed_timing(&self) -> Timing {
        let field = |register: usize| (self.registers[register] >> 20) as u16;
        Timing {
            pixels: field(HPIX),
            lines: field(VHLINE),
            left: field(HAL),
            right: field(HFP),
            top: field(VAL),
            bottom: field(VFP),
        }
    }

    /// Reads an entry of the colour table, a whole word.
    #[must_use]
    pub fn read_colour(&self, offset: u32, size: Size) -> Option<u32> {
        let entry = self.table.entry.as_slice().get((offset >> 2) as usize)?;
        let [red, green, blue] = *entry;
        whole(offset, size).then(|| u32::from_be_bytes([red, green, blue, 0]))
    }

    /// Writes an entry of the colour table, a whole word. Returns `false`
    /// for another access.
    pub fn write_colour(&mut self, offset: u32, size: Size, value: u32) -> bool {
        let Some(entry) = self.table.entry.get_mut((offset >> 2) as usize) else {
            return false;
        };
        if whole(offset, size) {
            let [red, green, blue, _] = value.to_be_bytes();
            *entry = [red, green, blue];
        }
        whole(offset, size)
    }

    /// First byte, row stride in bytes and format used at the next scan-out.
    #[must_use]
    pub const fn layout(&self) -> (usize, usize, Depth) {
        let depth = if self.registers[DEPTH] >> 31 == 0 {
            Depth::Indexed8
        } else {
            Depth::Direct15
        };
        let first = first_pixel(self.registers[ADDRESS]);
        (first, row_bytes(self.registers[ROW]), depth)
    }

    /// The DAC entries in RGB order.
    #[must_use]
    pub const fn colours(&self) -> &[[u8; 3]; 256] {
        &self.table.entry
    }

    /// Converts shown line `line`, counted from the first shown one, into
    /// `out`. Returns `false` when the frame buffer does not hold all of it.
    #[must_use]
    pub fn scan_out(&self, memory: &[u8], line: u16, out: &mut [[u8; 3]]) -> bool {
        let (first, stride, depth) = self.layout();
        let offset = first + usize::from(line) * stride;
        scan_out_line(memory, offset, depth, &self.table, out)
    }
}

fn whole(offset: u32, size: Size) -> bool {
    size == Size::Word && offset % 4 == 0
}

#[cfg(test)]
#[path = "video_tests.rs"]
mod tests;
