// SPDX-License-Identifier: MPL-2.0
//! Stateless operations for the four standard legacy picture modes.
//! The caller decodes table bases and masks, supplies logical VRAM reads,
//! and owns the mode latches, sprite selection and timing.

pub(crate) const MULTICOLOR_BITS: u8 = 0xf0;

pub(crate) fn name_address(base: usize, columns: u16, y: u16, column: u16) -> usize {
    base + usize::from(y / 8 * columns + column)
}

pub(crate) fn pattern_row_address(base: usize, name: u8, row: u16) -> usize {
    base + usize::from(name) * 8 + usize::from(row)
}

pub(crate) fn graphics_i_colour_address(base: usize, name: u8) -> usize {
    base + usize::from(name / 8)
}

pub(crate) fn graphics_ii_row_address(base: usize, mask: usize, name: u8, y: u16) -> usize {
    let offset = pattern_row_address(usize::from(y / 64) * 0x800, name, y % 8);
    base | (offset & mask)
}

pub(crate) fn multicolor_row_address(base: usize, name: u8, y: u16) -> usize {
    pattern_row_address(base, name, y / 4 % 8)
}

pub(crate) fn glyph_pixel(bits: u8, colours: u8, offset: u16) -> u8 {
    if bits & (0x80 >> offset) != 0 {
        colours >> 4
    } else {
        colours & 15
    }
}

pub(crate) fn sprite_row(y: u8, raw_y: u8, large: bool, zoom: bool) -> Option<u8> {
    let row = y.wrapping_sub(raw_y.wrapping_add(1)) >> u8::from(zoom);
    (row < if large { 16 } else { 8 }).then_some(row)
}

pub(crate) fn sprite_row_bits(
    read: impl Fn(usize) -> u8,
    base: usize,
    pattern: u8,
    row: u8,
    large: bool,
) -> u16 {
    let name = if large { pattern & !3 } else { pattern };
    let address = pattern_row_address(base, name, u16::from(row));
    let right = if large { read(address + 16) } else { 0 };
    u16::from_be_bytes([read(address), right])
}

pub(crate) fn sprite_covers(bits: u16, x: i16, origin: i16, zoom: bool) -> bool {
    let offset = (x - origin) >> u8::from(zoom);
    (0..16).contains(&offset) && bits & (0x8000 >> offset) != 0
}
