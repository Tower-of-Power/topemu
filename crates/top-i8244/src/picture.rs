// SPDX-License-Identifier: MPL-2.0
//! Picture evaluation: which objects cover a half dot, its colour and the
//! collisions. Note numbers refer to the crate header.
//!
//! Colours are four-bit indices: bit 0 red, bit 1 green, bit 2 blue,
//! bit 3 bright (note 8).

use crate::{
    CHARACTERS, CharacterRom, GRID_COLUMNS, GRID_ROWS, Model, QUADS, Registers, SPRITES,
    regs::{collision, colour, control, sprite},
    vdc::LAST_PICTURE_LINE,
};

/// First dot of the grid (note 6).
const GRID_X: u16 = 13;
/// First line of the grid.
const GRID_Y: u16 = 24;
/// Dots from one vertical grid line to the next.
const CELL_WIDTH: u16 = 16;
/// Lines from one horizontal grid line to the next.
const CELL_HEIGHT: u16 = 24;
/// Dots of a vertical grid line and of a grid dot.
const GRID_LINE_WIDTH: u16 = 2;
/// Lines of a horizontal grid line and of a grid dot.
const GRID_LINE_HEIGHT: u16 = 3;
/// Dots between an object's X register and its first dot.
const OBJECT_X: u16 = 5;
/// Dots from one character of a quad to the next.
const QUAD_PITCH: u16 = 16;
/// The 8244 does not draw characters with a smaller Y (note 6).
const FIRST_CHARACTER_Y_8244: u8 = 0x0e;
/// Bright bit of a colour index.
const BRIGHT: u8 = 0x08;
/// Both grid classes: they never collide with each other.
const GRID: u8 = collision::VERTICAL_GRID | collision::HORIZONTAL_GRID;

/// The part of one object that lies on the current line.
#[derive(Clone, Copy)]
struct Span {
    /// First half dot.
    start: u16,
    /// Half dots per pixel, as a shift.
    scale: u8,
    /// Eight pixels, bit 0 leftmost.
    pixels: u8,
    /// Colour index.
    colour: u8,
    /// Collision bit.
    class: u8,
}

impl Span {
    const EMPTY: Self = Self {
        start: 0,
        scale: 0,
        pixels: 0,
        colour: 0,
        class: 0,
    };

    /// `None` outside the eight pixels, else whether the pixel is lit.
    fn at(self, half_dot: u16) -> Option<bool> {
        let pixel = half_dot.checked_sub(self.start)? >> self.scale;
        (pixel < 8).then(|| self.pixels >> pixel & 1 != 0)
    }
}

const CHARACTER_SPANS: usize = CHARACTERS + 4 * QUADS;

/// The objects of one line, derived from the registers. Not state: it is
/// rebuilt when the line or an object register changes.
pub(crate) struct LineObjects {
    line: Option<u16>,
    characters: [Span; CHARACTER_SPANS],
    character_count: usize,
    sprites: [Span; SPRITES],
    sprite_count: usize,
}

impl LineObjects {
    pub(crate) const fn new() -> Self {
        Self {
            line: None,
            characters: [Span::EMPTY; CHARACTER_SPANS],
            character_count: 0,
            sprites: [Span::EMPTY; SPRITES],
            sprite_count: 0,
        }
    }

    /// Forgets the line, after a register change.
    pub(crate) const fn invalidate(&mut self) {
        self.line = None;
    }

    /// Makes the spans those of `line`.
    pub(crate) fn prepare(&mut self, s: &Registers, rom: &CharacterRom, line: u16) {
        if self.line == Some(line) {
            return;
        }
        self.line = Some(line);
        self.character_count = 0;
        self.sprite_count = 0;
        if s.control & control::FOREGROUND == 0 || line > LAST_PICTURE_LINE {
            return;
        }
        // Where two characters overlap the first span wins (note 9): quads
        // before characters, higher numbers before lower ones.
        for quad in (0..QUADS).rev() {
            let base = 0x40 + 16 * quad;
            // The fourth character decides the height of all four.
            let end_pointer = s.file[base + 14];
            let mut x = u16::from(s.file[base + 1]);
            for character in 0..4 {
                let entry = base + 4 * character;
                self.add_character(s, rom, line, [s.file[base], end_pointer], x, entry);
                x += QUAD_PITCH;
            }
        }
        for character in (0..CHARACTERS).rev() {
            let entry = 0x10 + 4 * character;
            let x = u16::from(s.file[entry + 1]);
            self.add_character(s, rom, line, [s.file[entry], s.file[entry + 2]], x, entry);
        }
        // Lower sprites are drawn over higher ones.
        for number in 0..SPRITES {
            self.add_sprite(s, line, number);
        }
    }

    /// Adds a character whose pointer and colour bytes are at `entry`
    /// (note 6). The first line is `y`; the height ends where the low
    /// three bits of `end_pointer` plus the line count wrap.
    fn add_character(
        &mut self,
        s: &Registers,
        rom: &CharacterRom,
        line: u16,
        [y, end_pointer]: [u8; 2],
        x: u16,
        entry: usize,
    ) {
        if matches!(s.model, Model::I8244) && y < FIRST_CHARACTER_Y_8244 {
            return;
        }
        let Some(below) = line.checked_sub(u16::from(y)) else {
            return;
        };
        let rows = match 7 - ((y >> 1).wrapping_add(end_pointer) & 7) {
            0 => 8,
            rows => rows,
        };
        if below >> 1 >= u16::from(rows) {
            return;
        }
        let attributes = s.file[entry + 3];
        let pointer = u16::from_le_bytes([
            s.file[entry + 2],
            attributes & sprite::CHARACTER_POINTER_HIGH,
        ]);
        let address = usize::from((pointer + (line >> 1)) & 0x1ff);
        let colour = (attributes & sprite::CHARACTER_COLOUR_MASK) >> sprite::CHARACTER_COLOUR_SHIFT;
        self.characters[self.character_count] = Span {
            start: 2 * (x + OBJECT_X),
            scale: 1,
            // The ROM keeps the leftmost dot in bit 7.
            pixels: rom.0[address].reverse_bits(),
            colour: BRIGHT | colour,
            class: collision::CHARACTERS,
        };
        self.character_count += 1;
    }

    /// Adds sprite `number` (note 6).
    fn add_sprite(&mut self, s: &Registers, line: u16, number: usize) {
        let entry = 4 * number;
        let Some(below) = line.checked_sub(u16::from(s.file[entry])) else {
            return;
        };
        let attributes = s.file[entry + 2];
        let scale = if attributes & sprite::DOUBLE == 0 {
            1
        } else {
            2
        };
        let row = usize::from(below >> scale);
        if row >= 8 {
            return;
        }
        let even_shift = attributes & sprite::EVEN_SHIFT != 0 && row & 1 == 0;
        let shifted = (attributes & sprite::HALF_SHIFT != 0) != even_shift;
        let shift = if shifted { 1 << (scale - 1) } else { 0 };
        self.sprites[self.sprite_count] = Span {
            start: 2 * (u16::from(s.file[entry + 1]) + OBJECT_X) + shift,
            scale,
            pixels: s.file[0x80 + 8 * number + row],
            colour: BRIGHT | ((attributes & sprite::COLOUR_MASK) >> sprite::COLOUR_SHIFT),
            class: 1 << number,
        };
        self.sprite_count += 1;
    }
}

/// What one half dot shows.
pub(crate) struct Dot {
    /// Colour index.
    pub colour: u8,
    /// Collision bits of everything lit here.
    pub classes: u8,
    /// The sprites among them that are not double size.
    pub small_sprites: u8,
    /// Two characters cover this half dot, lit or not.
    pub overlap: bool,
}

/// Evaluates one half dot. `objects` is prepared for the current line.
pub(crate) fn dot(s: &Registers, objects: &LineObjects, half_dot: u16) -> Dot {
    let mut result = Dot {
        colour: swap_red_blue((s.colour & colour::BACKGROUND_MASK) >> colour::BACKGROUND_SHIFT),
        classes: 0,
        small_sprites: 0,
        overlap: false,
    };
    let grid = grid_classes(s, half_dot >> 1);
    if grid != 0 {
        result.classes = grid;
        result.colour = swap_red_blue(s.colour & colour::GRID_MASK);
        if s.colour & colour::GRID_BRIGHT != 0 {
            result.colour |= BRIGHT;
        }
    }
    let mut covered = false;
    for span in &objects.characters[..objects.character_count] {
        let Some(lit) = span.at(half_dot) else {
            continue;
        };
        result.overlap |= covered;
        covered = true;
        if lit && result.classes & collision::CHARACTERS == 0 {
            result.classes |= span.class;
            result.colour = span.colour;
        }
    }
    let mut sprite_shown = false;
    for span in &objects.sprites[..objects.sprite_count] {
        if span.at(half_dot) == Some(true) {
            result.classes |= span.class;
            if span.scale == 1 {
                result.small_sprites |= span.class;
            }
            if !sprite_shown {
                result.colour = span.colour;
                sprite_shown = true;
            }
        }
    }
    result
}

/// The grid and background fields hold blue in the low bit (note 8).
const fn swap_red_blue(bits: u8) -> u8 {
    (bits & 2) | ((bits & 1) << 2) | ((bits >> 2) & 1)
}

/// The grid classes lit at a dot of the current line (note 6).
fn grid_classes(s: &Registers, dot: u16) -> u8 {
    if s.control & control::GRID == 0 {
        return 0;
    }
    let (Some(x), Some(y)) = (dot.checked_sub(GRID_X), s.line.checked_sub(GRID_Y)) else {
        return 0;
    };
    let (column, dot_in_cell) = (usize::from(x / CELL_WIDTH), x % CELL_WIDTH);
    let (row, line_in_cell) = (usize::from(y / CELL_HEIGHT), y % CELL_HEIGHT);
    let on_vertical = dot_in_cell < GRID_LINE_WIDTH;
    let mut classes = 0;
    if row <= GRID_ROWS && line_in_cell < GRID_LINE_HEIGHT {
        // A segment also covers the first two dots of the next cell.
        let segment = |column: usize| {
            column < GRID_COLUMNS
                && if row < 8 {
                    s.file[0xc0 + column] >> row & 1 != 0
                } else {
                    s.file[0xd0 + column] & 1 != 0
                }
        };
        let dots = s.control & control::DOT_GRID != 0 && column <= GRID_COLUMNS;
        if segment(column) || (on_vertical && (dots || (column > 0 && segment(column - 1)))) {
            classes |= collision::HORIZONTAL_GRID;
        }
    }
    if row < GRID_ROWS
        && column <= GRID_COLUMNS
        && (on_vertical || s.control & control::GRID_FILL != 0)
        && s.file[0xe0 + column] >> row & 1 != 0
    {
        classes |= collision::VERTICAL_GRID;
    }
    classes
}

/// The collision bits set by a half dot, given the classes of the half
/// dot before it (note 11).
pub(crate) fn collisions(mask: u8, dot: &Dot, previous: u8) -> u8 {
    let mut met = 0;
    for bit in 0..8 {
        let class = 1 << bit;
        if dot.classes & class == 0 {
            continue;
        }
        // Everything else that is lit here, except grid against grid.
        let mut others = dot.classes & !class;
        if class & GRID != 0 {
            others &= !GRID;
        }
        if mask & others != 0 {
            met |= class;
        }
    }
    // Characters also meet what is lit just to their left, and small
    // sprites meet the grid there.
    let characters = dot.classes & collision::CHARACTERS;
    met |= pair(mask, characters, previous & !collision::CHARACTERS);
    met |= pair(mask, dot.small_sprites, previous & GRID);
    met
}

/// Two sets that touch: each one reports if the mask selects the other.
const fn pair(mask: u8, a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    let mut met = 0;
    if mask & b != 0 {
        met |= a;
    }
    if mask & a != 0 {
        met |= b;
    }
    met
}
