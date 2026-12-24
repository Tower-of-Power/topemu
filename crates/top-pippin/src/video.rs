// SPDX-License-Identifier: MPL-2.0
//! Frame-buffer pixel formats and scan-out (crate header, note 4).
//!
//! The video unit has no sprites or tiles: it shows a rectangle of the
//! frame buffer. This module converts one stored line to 8-bit RGB triples. The
//! progressive 640×480 frame is the canonical picture (plan decision D12);
//! the interlaced television path and its convolution filter are not
//! written because the filter weights are unknown (U-5041).

use top_state::Pod;

/// Visible width in pixels.
pub const WIDTH: usize = 640;
/// Visible height in lines.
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
