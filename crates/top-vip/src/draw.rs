// SPDX-License-Identifier: MPL-2.0
//! The drawing pass of the VIP: worlds and objects into a frame buffer.
//!
//! # Overview
//!
//! The chip builds the picture in blocks of 8 rows. For each block it
//! starts from the backdrop level and draws the worlds from 31 down to 0
//! over it, for each eye. A world with END set ends the block; a world with
//! LON and RON clear is skipped. Hardware composes each unit of 1 by 8
//! pixels completely before it writes it, so no intermediate state is
//! visible, and this file composes a whole block \[1].
//!
//! # Behaviour and quirks
//!
//! 1. **Backgrounds** are `2^SCX` by `2^SCY` maps of 64 by 64 cells. Maps
//!    follow each other along a row, then row by row. The base map is rounded
//!    down to a multiple of the number of maps. With more than 8 maps the
//!    chip uses the widest arrangement of 8 maps with that height and repeats
//!    it to the right.
//! 2. **Overplane.** Outside the background the maps repeat, or with OVER
//!    set the cell at halfword `Overplane Character` of the map area is used.
//! 3. **H-bias.** One pair of halfwords per row is added to the source
//!    column, the second one for the right eye. The chip selects the second
//!    by setting address bit 1, so an odd halfword base gives both eyes the
//!    same offset.
//! 4. **Affine.** Eight halfwords per row: source column and row in 13.3
//!    fixed point, steps in 7.9, and a parallax that counts output columns:
//!    a negative one moves the left eye only, another one the right eye only.
//!    Fields are selected by setting address bits, not by adding. The chip
//!    also writes to halfwords 5 to 7; the values are not known and are not
//!    written here (U-4130).
//! 5. **Parameter addresses** wrap inside `0x2_0000..0x4_0000`.
//! 6. **Objects.** An object world draws the group a counter selects; the
//!    counter starts at 3 and steps down, from 0 back to 3. A group runs from
//!    its `SPT` index down to one past the index of the group below, through
//!    0 to 1,023 if needed. LON and RON of the world do not select the eyes.
//!
//! Project choices (U-4130): a world of zero or negative width or height
//! draws nothing.
//!
//! # References
//!
//! 1. Guy Perfect, *Virtual Boy Sacred Tech Scroll*, sections "Drawing
//!    Procedure" to "Object Worlds", read on 2026-12-24.

use crate::{
    BACKGROUND, BLOCK_ROWS, COLUMN_BYTES, Cell, HEIGHT, LEFT_FRAME_BUFFER, RIGHT_FRAME_BUFFER, Vip,
    WIDTH, World, WorldMode,
    origin::{Dot, Placed, Texel, Trace},
    palette_level, signed,
};

/// The 8 rows of a block for one eye.
type Block<D> = [[D; WIDTH as usize]; BLOCK_ROWS];

/// The two's complement bits of a position.
const fn bits(position: i32) -> u32 {
    u32::from_le_bytes(position.to_le_bytes())
}

/// Fraction bits of the affine source position while it is stepped.
const FRACTION: u32 = 9;

impl Vip {
    /// Draw block `block` (0..28) of both eyes into the pair that is not
    /// shown.
    pub(crate) fn draw_block(&mut self, block: u8, trace: &mut impl Trace) {
        debug_assert!(u16::from(block) * 8 < HEIGHT);
        trace.draw(self, block);
    }

    pub(crate) fn compose<D: Dot>(&self, block: u8, right: bool) -> Block<D> {
        let mut rows = [[D::backdrop(self.state.backdrop); WIDTH as usize]; BLOCK_ROWS];
        let top = i32::from(block) * 8;
        let mut group = 3;
        for index in (0..32).rev() {
            let world = self.world(index);
            if world.end() {
                break;
            }
            if !world.left() && !world.right() {
                continue;
            }
            if world.mode() == WorldMode::Object {
                self.draw_group(index, group, right, top, &mut rows);
                group = (group + 3) & 3;
            } else if (right && world.right()) || (!right && world.left()) {
                self.draw_background(index, &world, right, top, &mut rows);
            }
        }
        rows
    }

    /// Pack a block into the frame buffer.
    pub(crate) fn store<D: Copy>(
        &mut self,
        block: u8,
        right: bool,
        rows: &Block<D>,
        level: impl Fn(D) -> u8,
    ) {
        let buffers = if right {
            RIGHT_FRAME_BUFFER
        } else {
            LEFT_FRAME_BUFFER
        };
        let hidden = usize::from(self.state.shown ^ 1);
        let mut at = buffers[hidden] as usize + usize::from(block) * 2;
        for x in 0..usize::from(WIDTH) {
            let mut packed = 0_u16;
            for row in rows.iter().rev() {
                packed = (packed << 2) | u16::from(level(row[x]));
            }
            self.store_memory(at, &packed.to_le_bytes());
            at += COLUMN_BYTES as usize;
        }
    }

    fn draw_background<D: Dot>(
        &self,
        number: u8,
        world: &World,
        right: bool,
        top: i32,
        rows: &mut Block<D>,
    ) {
        let left = world.display_x(right);
        let edge = |x: i32| x.clamp(0, i32::from(WIDTH)).unsigned_abs() as usize;
        let first = left.max(0);
        let columns = edge(left)..edge(left + world.width());
        for (y, row) in (top..).zip(rows) {
            let line = y - world.display_y();
            if line < 0 || line >= world.height() {
                continue;
            }
            let source = self.row_source(world, right, line);
            // The columns that are on the display, and the first one's number.
            let Some(mut rest) = row.get_mut(columns.clone()) else {
                continue;
            };
            let mut x = first - left;
            while !rest.is_empty() {
                let [u, v] = source.at(x);
                // One cell gives all dots up to its edge if the source steps
                // from pixel to pixel.
                let run = if source.step == [1 << FRACTION, 0] {
                    8 - (u & 7)
                } else {
                    1
                };
                let (dots, after) = rest.split_at_mut(rest.len().min(run.unsigned_abs() as usize));
                let texels = self.background_line(world, u, v);
                let palette = self.state.gplt[usize::from(texels.cell.palette())];
                for (column, dot) in (bits(u) & 7..).zip(dots) {
                    let texel = texels.texel(column);
                    dot.cover(palette_level(palette, texel.value), number, &texel);
                }
                x += run;
                rest = after;
            }
        }
    }

    /// Where row `line` of a world takes its pixels from (behaviours 3
    /// to 5).
    fn row_source(&self, world: &World, right: bool, line: i32) -> RowSource {
        let base = u32::from(world.0[World::PARAM_BASE]);
        let row = bits(line);
        let parameter = |halfword: u32| self.memory_halfword(BACKGROUND + (halfword & 0xffff) * 2);
        if world.mode() == WorldMode::Affine {
            let at = base.wrapping_add(row.wrapping_mul(8));
            let parallax = signed(parameter(at | 1), 16);
            let ahead = if right {
                parallax.max(0)
            } else {
                -parallax.min(0)
            };
            let step = [parameter(at | 3), parameter(at | 4)].map(|step| signed(step, 16));
            let start = [parameter(at), parameter(at | 2)].map(|start| signed(start, 16) << 6);
            return RowSource {
                start: [start[0] + step[0] * ahead, start[1] + step[1] * ahead],
                step,
            };
        }
        let mut u = world.source_x(right);
        if world.mode() == WorldMode::HBias {
            let at = base.wrapping_add(row.wrapping_mul(2)) | u32::from(right);
            u += signed(parameter(at), 13);
        }
        RowSource {
            start: [u << FRACTION, (world.source_y() + line) << FRACTION],
            step: [1 << FRACTION, 0],
        }
    }

    /// The character row of a background position (behaviours 1 and 2).
    fn background_line(&self, world: &World, u: i32, v: i32) -> Line {
        let [scale_x, scale_y] = world.map_scale().map(u32::from);
        let outside = |at: i32, scale: u32| at < 0 || at >= 512 << scale;
        let cell_at = if world.overplane() && (outside(u, scale_x) || outside(v, scale_y)) {
            u32::from(world.0[World::OVERPLANE])
        } else {
            let (u, v) = (bits(u), bits(v));
            // At most 8 maps are distinct.
            let scale_x = scale_x.min(3 - scale_y);
            let map_x = (u >> 9) & ((1 << scale_x) - 1);
            let map_y = (v >> 9) & ((1 << scale_y) - 1);
            let count = 1 << (scale_x + scale_y);
            let base = u32::from(world.map_base()) & !(count - 1);
            let map = base + (map_y << scale_x) + map_x;
            map * 0x1000 + ((v >> 3) & 63) * 64 + ((u >> 3) & 63)
        };
        let cell = Cell(self.memory_halfword(BACKGROUND + cell_at * 2));
        let [low, high, ..] = cell_at.to_le_bytes();
        self.line(cell, v, Placed::Map(u16::from_le_bytes([low, high])))
    }

    /// The character row under the low three bits of a position.
    fn line(&self, cell: Cell, v: i32, placed: Placed) -> Line {
        let row = (bits(v) & 7) ^ if cell.flip_vertical() { 7 } else { 0 };
        let character = u32::from(cell.character());
        let table = 0x6000 + (character >> 9) * 0x8000;
        Line {
            cell,
            row,
            flip: if cell.flip_horizontal() { 7 } else { 0 },
            values: self.memory_halfword(table + (character & 0x1ff) * 16 + row * 2),
            placed,
        }
    }

    /// Draw one object group (behaviour 6).
    fn draw_group<D: Dot>(
        &self,
        number: u8,
        group: usize,
        right: bool,
        top: i32,
        rows: &mut Block<D>,
    ) {
        /// Object numbers have ten bits.
        const LAST: u16 = 0x3ff;
        let first = match group.checked_sub(1) {
            Some(below) => (self.state.spt[below] + 1) & LAST,
            None => 0,
        };
        let mut index = self.state.spt[group];
        loop {
            self.draw_object(number, index, right, top, rows);
            if index == first {
                break;
            }
            index = index.wrapping_sub(1) & LAST;
        }
    }

    fn draw_object<D: Dot>(
        &self,
        number: u8,
        index: u16,
        right: bool,
        top: i32,
        rows: &mut Block<D>,
    ) {
        let object = self.object(index);
        if !(if right { object.right() } else { object.left() }) {
            return;
        }
        let cell = object.cell();
        let palette = self.state.jplt[usize::from(cell.palette())];
        let left = object.display_x(right);
        for (y, row) in (top..).zip(rows) {
            let v = y - object.display_y();
            if !(0..8).contains(&v) {
                continue;
            }
            let line = self.line(cell, v, Placed::Object(index));
            for (x, column) in (left..).zip(0..8) {
                let dot = usize::try_from(x).ok().and_then(|x| row.get_mut(x));
                if let Some(dot) = dot {
                    let texel = line.texel(column);
                    dot.cover(palette_level(palette, texel.value), number, &texel);
                }
            }
        }
    }
}

/// One row of a character where a cell or an object places it.
struct Line {
    cell: Cell,
    /// Row of the character as memory holds it.
    row: u32,
    /// Exclusive-ored with a column.
    flip: u32,
    values: u16,
    placed: Placed,
}

impl Line {
    /// The pixel in column `column` (0..8) of the picture.
    #[inline]
    fn texel(&self, column: u32) -> Texel {
        let column = column ^ self.flip;
        Texel {
            cell: self.cell,
            pixel: (self.row * 8 + column).to_le_bytes()[0],
            value: (self.values >> (column * 2)).to_le_bytes()[0] & 3,
            placed: self.placed,
        }
    }
}

/// The source positions of one row, with [`FRACTION`] fraction bits.
struct RowSource {
    start: [i32; 2],
    step: [i32; 2],
}

impl RowSource {
    /// The source column and row of output column `column`.
    const fn at(&self, column: i32) -> [i32; 2] {
        [
            (self.start[0] + self.step[0] * column) >> FRACTION,
            (self.start[1] + self.step[1] * column) >> FRACTION,
        ]
    }
}
