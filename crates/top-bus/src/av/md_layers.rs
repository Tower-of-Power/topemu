// SPDX-License-Identifier: MPL-2.0
//! Opt-in observations for an MD presentation compositor (ADR-0005 §§7.2, 8.2).
//!
//! The native run decides every pixel. These facts let a compositor outside
//! the machine follow Mega CD stamp output into VRAM and repeat the layer mux
//! with replacement pixels. Producers erase the call sites for observers that
//! do not subscribe.
use super::{Fetch, PixelCode, Position};

/// Inputs of the layer mux for one active dot. Each layer byte holds the
/// pattern nibble in bits 0–3, the palette line in bits 4–5 and the priority
/// in bit 6.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MuxDot {
    pub at: Position,
    /// Display column, from the left edge of the active area.
    pub x: u16,
    /// Dots in the active area of this line, 256 or 320.
    pub columns: u16,
    pub plane_a: u8,
    pub plane_b: u8,
    pub sprite: u8,
    /// CRAM index of the backdrop.
    pub backdrop: u8,
    pub shadow_highlight: bool,
    /// Canonical output of the mux for this dot.
    pub code: PixelCode,
}

#[derive(Clone, Copy, Debug)]
pub enum MdLayerEvent<'a> {
    /// A Mode 5 pattern fetch and the whole pattern it addressed, words in
    /// low-byte-first order.
    Fetch(Fetch, &'a [u8]),
    /// CRAM (big-endian words) at a line start or after a palette commit.
    Palette(&'a [u8]),
    /// One dot that the ordinary mux decided. Other dots are not reported.
    Dot(MuxDot),
}

/// Registers and Word RAM of one Mega CD graphics operation.
#[derive(Clone, Copy, Debug)]
pub struct StampJob<'a> {
    /// `false` before the first vector read, `true` after the last write.
    pub finished: bool,
    /// Stamp data size register: RPT, STS and SMS in bits 0–2.
    pub size: u16,
    /// Byte address of the stamp map, after the size mask.
    pub map: u32,
    /// Byte address of the image buffer.
    pub image: u32,
    /// Height of the image buffer in cells.
    pub cells: u16,
    /// First dot (0–7) and line (0–7) inside the first cell.
    pub offset: [u16; 2],
    pub width: u16,
    pub lines: u16,
    /// Byte address of the first trace vector.
    pub trace: u32,
    /// Word RAM priority mode (PM1–PM0) at this instant.
    pub priority: u8,
    /// The physical 256 KiB Word RAM in 2M order.
    pub word_ram: &'a [u8],
}
