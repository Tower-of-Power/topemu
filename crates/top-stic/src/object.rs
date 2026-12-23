// SPDX-License-Identifier: MPL-2.0
//! Moving-object register fields (lib.rs register map and note 7).

use crate::background::Source;

/// One moving object, decoded from its X, Y and attribute registers.
#[allow(clippy::struct_excessive_bools, reason = "independent register bits")]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Object {
    /// Horizontal position; 8 is the first visible pixel, 0 hides the object.
    pub x: u8,
    /// Takes part in collision detection.
    pub interacts: bool,
    /// Is drawn.
    pub visible: bool,
    /// Pixels are two wide.
    pub double_width: bool,
    /// Vertical position in full pixels; 8 is the first visible row.
    pub y: u8,
    /// Sixteen rows (two consecutive cards) instead of eight.
    pub tall: bool,
    /// Height scale as a shift: rows are `1 << height_shift` scan lines tall.
    pub height_shift: u8,
    pub mirror_x: bool,
    pub mirror_y: bool,
    /// Foreground colour, 0..=15.
    pub foreground: u8,
    pub source: Source,
    /// Card number: eight bits for GROM, six for GRAM.
    pub card: u8,
    /// Drawn behind set background pixels.
    pub behind: bool,
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the value is masked to at most eight bits"
)]
const fn field(word: u16, shift: u32, mask: u16) -> u8 {
    ((word >> shift) & mask & 0x00ff) as u8
}

/// Decodes the three registers of one object.
#[must_use]
pub const fn decode(x: u16, y: u16, attribute: u16) -> Object {
    let gram = attribute & 0x0800 != 0;
    Object {
        x: field(x, 0, 0xff),
        interacts: x & 0x0100 != 0,
        visible: x & 0x0200 != 0,
        double_width: x & 0x0400 != 0,
        y: field(y, 0, 0x7f),
        tall: y & 0x0080 != 0,
        height_shift: field(y, 8, 3),
        mirror_x: y & 0x0400 != 0,
        mirror_y: y & 0x0800 != 0,
        foreground: field(attribute, 0, 7) | if attribute & 0x1000 != 0 { 8 } else { 0 },
        source: if gram { Source::Gram } else { Source::Grom },
        card: field(attribute, 3, if gram { 0x3f } else { 0xff }),
        behind: attribute & 0x2000 != 0,
    }
}
