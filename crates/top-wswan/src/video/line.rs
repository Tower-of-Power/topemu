// SPDX-License-Identifier: MPL-2.0
//! Composition of one visible line from the register file, the internal RAM
//! and the latched sprite table.
//!
//! It has two halves, because the chip does them at different times:
//! [`compose_layers`] picks the palette and colour index of every dot of a
//! line at once, and [`dot_colour`] turns one dot into a colour when it is
//! shown, a line later. [`super::beam`] has the schedule.
//!
//! Citation numbers are those of the crate header.

use super::{
    DisplayControl, Registers, ScreenCell, SpriteEntry, VideoMode, Window, cell_address,
    colour_palette_address, is_transparent, mono_palette_entry, screen2_visible, select_line,
    shade, sprite_visible,
    tile::{TileFormat, flip_row, packed4_row, planar2_row, planar4_row},
};

/// Visible dots of a line \[2].
pub const LINE_DOTS: usize = 224;

/// Size of the internal RAM address space.
pub const RAM_BYTES: usize = 0x1_0000;

/// A dot of one layer: palette number and colour index, or nothing where the
/// layer is transparent or absent.
pub type LayerDot = Option<(u8, u8)>;

fn byte(ram: &[u8; RAM_BYTES], address: u16) -> u8 {
    ram[usize::from(address)]
}

fn word(ram: &[u8; RAM_BYTES], address: u16) -> u16 {
    u16::from_le_bytes([byte(ram, address), byte(ram, address.wrapping_add(1))])
}

/// The eight colour indexes of one tile row, left to right, flips applied.
fn tile_row(
    ram: &[u8; RAM_BYTES],
    format: TileFormat,
    tile: u16,
    row: u8,
    horizontal_flip: bool,
    vertical_flip: bool,
) -> [u8; 8] {
    let at = format.row_address(tile, row, vertical_flip);
    let dots = match format {
        TileFormat::Planar2 => planar2_row([byte(ram, at), byte(ram, at.wrapping_add(1))]),
        TileFormat::Planar4 => planar4_row([
            byte(ram, at),
            byte(ram, at.wrapping_add(1)),
            byte(ram, at.wrapping_add(2)),
            byte(ram, at.wrapping_add(3)),
        ]),
        TileFormat::Packed4 => packed4_row([
            byte(ram, at),
            byte(ram, at.wrapping_add(1)),
            byte(ram, at.wrapping_add(2)),
            byte(ram, at.wrapping_add(3)),
        ]),
    };
    if horizontal_flip {
        flip_row(dots)
    } else {
        dots
    }
}

/// One line of a screen: 32 x 32 cells that wrap at 256 dots \[11].
fn screen_line(
    ram: &[u8; RAM_BYTES],
    mode: VideoMode,
    map: u16,
    scroll: (u8, u8),
    line: u8,
    out: &mut [LayerDot; LINE_DOTS],
) {
    let format = mode.tile_format();
    let y = scroll.1.wrapping_add(line);
    let mut cached: Option<(u8, ScreenCell, [u8; 8])> = None;
    for (dot, slot) in out.iter_mut().enumerate() {
        let x = scroll.0.wrapping_add(dot as u8);
        let cell_x = x >> 3;
        let (cell, row) = match cached {
            Some((at, cell, row)) if at == cell_x => (cell, row),
            _ => {
                let cell = ScreenCell(word(ram, cell_address(map, cell_x, y >> 3)));
                let row = tile_row(
                    ram,
                    format,
                    cell.tile(mode.is_colour()),
                    y & 7,
                    cell.horizontal_flip(),
                    cell.vertical_flip(),
                );
                cached = Some((cell_x, cell, row));
                (cell, row)
            }
        };
        let index = row[usize::from(x & 7)];
        let palette = cell.palette();
        *slot = if is_transparent(mode, palette, index) {
            None
        } else {
            Some((palette, index))
        };
    }
}

/// The sprites of one line. At most 32 are chosen in table order by their
/// rows alone; they are drawn from the last chosen to the first, so earlier
/// table entries end up on top \[12]. A dot the sprite window hides is not
/// drawn, which lets a sprite underneath show there. `single-source
/// (Mesen2)`: `ref: Mesen2@b9fa69dd:Core/WS/WsPpu.cpp:148-176`.
fn sprite_line(
    ram: &[u8; RAM_BYTES],
    mode: VideoMode,
    regs: &Registers,
    table: &[u8; 512],
    line: u8,
    out: &mut [Option<(u8, u8, bool)>; LINE_DOTS],
) {
    let control = DisplayControl(regs.control);
    let window = Window::from_ports(regs.sprite_window);
    let format = mode.tile_format();
    let chosen = select_line(table, regs.sprite_count, line);
    for slot in (0..usize::from(chosen.len)).rev() {
        let at = usize::from(chosen.indexes[slot]) * 4;
        let sprite =
            SpriteEntry::from_bytes([table[at], table[at + 1], table[at + 2], table[at + 3]]);
        let Some(row) = sprite.row_on(line) else {
            continue;
        };
        let dots = tile_row(
            ram,
            format,
            sprite.tile(),
            row,
            sprite.horizontal_flip(),
            sprite.vertical_flip(),
        );
        let palette = sprite.palette();
        for (offset, index) in (0u8..).zip(dots) {
            let x = sprite.x.wrapping_add(offset);
            if usize::from(x) >= LINE_DOTS
                || is_transparent(mode, palette, index)
                || !sprite_visible(control, window, sprite, x, line)
            {
                continue;
            }
            out[usize::from(x)] = Some((palette, index, sprite.priority()));
        }
    }
}

/// The light of a panel shade, 0 lightest to 15 darkest, as a grey in the form
/// of a colour word.
#[must_use]
pub const fn grey(shade: u8) -> u16 {
    (15 - (shade & 0x0F) as u16) * 0x111
}

/// The colour a dot shows, a 12-bit `0x0RGB` word; mono shades are greys.
/// `None` is a dot no layer covers: it takes the background, a shade-table
/// entry in mono mode, a palette and index in the colour modes \[9]\[10].
#[must_use]
pub fn dot_colour(regs: &Registers, mode: VideoMode, ram: &[u8; RAM_BYTES], dot: LayerDot) -> u16 {
    if mode.is_colour() {
        let (palette, index) = dot.unwrap_or((regs.back_colour >> 4, regs.back_colour & 0x0F));
        word(ram, colour_palette_address(palette, index)) & 0x0FFF
    } else {
        let entry = match dot {
            Some((palette, index)) => {
                mono_palette_entry(regs.mono_palettes[usize::from(palette & 0x0F)], index)
            }
            None => regs.back_colour & 0x07,
        };
        grey(shade(regs.shade_table, entry))
    }
}

/// Compose visible line `line` (0..=143) into `out`.
///
/// `table` is the latched copy of the sprite table, first drawn entry first.
/// Layer order, front to back: sprites with the priority bit, screen 2, other
/// sprites, screen 1, background \[9].
pub fn compose_layers(
    regs: &Registers,
    mode: VideoMode,
    ram: &[u8; RAM_BYTES],
    table: &[u8; 512],
    line: u8,
    out: &mut [LayerDot; LINE_DOTS],
) {
    let control = DisplayControl(regs.control);
    let colour = mode.is_colour();
    let mut lower = [None; LINE_DOTS];
    let mut upper = [None; LINE_DOTS];
    let mut sprites = [None; LINE_DOTS];
    if control.screen1() {
        let scroll = (regs.scroll[0], regs.scroll[1]);
        screen_line(
            ram,
            mode,
            regs.screen1_map(colour),
            scroll,
            line,
            &mut lower,
        );
    }
    if control.screen2() {
        let scroll = (regs.scroll[2], regs.scroll[3]);
        screen_line(
            ram,
            mode,
            regs.screen2_map(colour),
            scroll,
            line,
            &mut upper,
        );
    }
    if control.sprites() {
        sprite_line(ram, mode, regs, table, line, &mut sprites);
    }
    let window = Window::from_ports(regs.screen2_window);
    for (dot, value) in out.iter_mut().enumerate() {
        let x = dot as u8;
        let second = if screen2_visible(control, window, x, line) {
            upper[dot]
        } else {
            None
        };
        *value = match (sprites[dot], second) {
            (Some((palette, index, true)), _) | (Some((palette, index, false)), None) => {
                Some((palette, index))
            }
            (_, Some(layer)) => Some(layer),
            (None, None) => lower[dot],
        };
    }
}
