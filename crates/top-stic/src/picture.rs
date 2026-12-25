// SPDX-License-Identifier: MPL-2.0
//! Drawing of the picture: background with delays, objects, collisions and
//! borders (lib.rs notes 7 to 9).
//!
//! Coordinates here are those of the displayed area: `x` 0 is the first
//! visible pixel and `y` 0 the first visible scan line. One background pixel
//! is two scan lines tall. Registers and graphics memories cannot change
//! while the chip owns the bus, so the sixteen lines of a card row are drawn
//! together, at the moment of its bus copy.

use core::ops::Range;

use crate::{
    CARD_SIZE, COLUMNS, OBJECTS, ROWS,
    background::Source,
    compose::{CardRow, Graphics, WIDTH, card_row},
    object,
    registers::{
        BORDER_COLOUR, BORDER_EXTENSION, COLLISION_BACKGROUND, COLLISION_BORDER, HORIZONTAL_DELAY,
        Mode, OBJECT_ATTRIBUTE, OBJECT_X, OBJECT_Y, Registers, VERTICAL_DELAY,
    },
    sequencer::FrameState,
};

/// Scan lines of the displayed area.
pub const HEIGHT: usize = ROWS * CARD_SIZE * 2;

/// The displayed area as colour numbers 0..=15, [`HEIGHT`] scan lines. The
/// last pixel of a line is outside the displayed area and holds the border
/// colour.
pub type Picture = [[u8; WIDTH]];

/// The border column to the right of the displayed area. The one on the left
/// is -1, and the border lines above and below are -1 and [`BELOW`].
const RIGHT: i16 = 159;
const BELOW: i16 = 192;
const _: () = assert!(WIDTH == 160 && HEIGHT == 192);

const LINES_PER_ROW: i16 = 16;
const LAST_ROW: u8 = 11;
/// Field position of the first visible pixel and row without delay.
const FIELD_ORIGIN: i16 = 8;
/// Width of the area a border extension bit hides, in pixels.
const EXTENSION: i16 = 8;

/// The parts of the registers that hold for a whole row.
struct Setup {
    border: u8,
    /// Position of the background's first pixel.
    left: i16,
    /// Line of the background's first pixel row.
    top: i16,
    /// The first pixel and line that no border extension hides.
    open_x: i16,
    open_y: i16,
}

impl Setup {
    fn new(registers: &Registers) -> Self {
        let extension = register(registers, BORDER_EXTENSION);
        Self {
            border: register(registers, BORDER_COLOUR),
            left: i16::from(register(registers, HORIZONTAL_DELAY)),
            top: i16::from(register(registers, VERTICAL_DELAY)) * 2,
            open_x: if extension & 1 == 0 { 0 } else { EXTENSION },
            open_y: if extension & 2 == 0 { 0 } else { EXTENSION * 2 },
        }
    }
}

fn register(registers: &Registers, index: u8) -> u8 {
    let [low, _] = registers.raw[usize::from(index)].to_le_bytes();
    low
}

/// One object placed on the displayed area.
#[derive(Clone, Copy)]
struct Sprite {
    x: i16,
    y: i16,
    height_shift: u8,
    /// Picture rows, leftmost pixel in bit 15, mirrored and widened.
    rows: [u16; 16],
    row_count: i16,
    interacts: bool,
    visible: bool,
    behind: bool,
    foreground: u8,
    /// Pixels inside the displayed area and the border pixel around it.
    ring: u16,
    /// Pixels inside the displayed area and the border column on its right.
    inside: u16,
    /// Pixels on the left and right border.
    edges: u16,
}

impl Sprite {
    fn new(
        number: u8,
        registers: &Registers,
        setup: &Setup,
        graphics: &Graphics<'_>,
    ) -> Option<Self> {
        let raw = |base: u8| registers.raw[usize::from(base + number)];
        let object = object::decode(raw(OBJECT_X), raw(OBJECT_Y), raw(OBJECT_ATTRIBUTE));
        if object.x == 0 || !(object.visible || object.interacts) {
            return None;
        }
        let mut card = object.card;
        if registers.mode == Mode::ForegroundBackground && object.source == Source::Grom {
            card &= 0x3f;
        }
        let mut rows = [0; 16];
        let row_count = if object.tall { 16 } else { 8 };
        let first = if object.tall { card & !1 } else { card };
        let upper = graphics.picture(object.source, first);
        let lower = graphics.picture(object.source, first | 1);
        for (row, bits) in rows.iter_mut().zip(upper.into_iter().chain(lower)) {
            let bits = if object.mirror_x {
                bits.reverse_bits()
            } else {
                bits
            };
            *row = if object.double_width {
                widen(bits)
            } else {
                u16::from(bits) << 8
            };
        }
        if object.mirror_y {
            rows[..row_count].reverse();
        }
        let x = i16::from(object.x) - FIELD_ORIGIN + setup.left;
        let left_border = span(x, -1, if setup.open_x == 0 { -1 } else { EXTENSION - 1 });
        Some(Self {
            x,
            y: (i16::from(object.y) - FIELD_ORIGIN) * 2 + setup.top,
            height_shift: object.height_shift,
            rows,
            row_count: if object.tall { 16 } else { 8 },
            interacts: object.interacts,
            visible: object.visible,
            behind: object.behind,
            foreground: object.foreground,
            ring: span(x, -1, RIGHT),
            inside: span(x, 0, RIGHT),
            edges: left_border | span(x, RIGHT, RIGHT),
        })
    }

    /// The object's pixels on a scan line, inside the border ring.
    fn line(&self, y: i16) -> u16 {
        let row = (y - self.y) >> self.height_shift;
        if (0..self.row_count).contains(&row) {
            usize::try_from(row).map_or(0, |row| self.rows[row]) & self.ring
        } else {
            0
        }
    }

    fn overlaps(&self, bits: u16, other: &Self, other_bits: u16) -> bool {
        let distance = other.x - self.x;
        let step = u32::from(distance.unsigned_abs());
        if step >= u16::BITS {
            false
        } else if distance >= 0 {
            (bits << step) & other_bits != 0
        } else {
            bits & (other_bits << step) != 0
        }
    }
}

/// Doubles every pixel of an eight-pixel row.
fn widen(bits: u8) -> u16 {
    let mut wide = 0;
    for bit in 0..8 {
        if bits & (1 << bit) != 0 {
            wide |= 0b11 << (2 * bit);
        }
    }
    wide
}

/// The pixels of a sixteen-pixel row starting at `x` that fall on the
/// columns `first..=last`.
fn span(x: i16, first: i16, last: i16) -> u16 {
    let mut mask = 0;
    for (column, bit) in (x..).zip((0..u16::BITS).rev()) {
        if (first..=last).contains(&column) {
            mask |= 1 << bit;
        }
    }
    mask
}

/// Sixteen set-pixel bits of a background line starting at pixel `start`.
fn window(set: &[u8; COLUMNS], start: i16) -> u16 {
    let column = start.div_euclid(8);
    let byte = |offset: i16| {
        usize::try_from(column + offset)
            .ok()
            .and_then(|index| set.get(index))
            .map_or(0u32, |byte| u32::from(*byte))
    };
    let bits = (byte(0) << 24) | (byte(1) << 16) | (byte(2) << 8);
    let [high, low, _, _] = (bits << start.rem_euclid(8)).to_be_bytes();
    u16::from_be_bytes([high, low])
}

impl FrameState {
    /// Draws the card row whose words are in the row buffer, with the
    /// objects over it, and records the collisions. To be called for every
    /// [`crate::sequencer::Tick::DrawRow`] after the buffer was filled.
    /// Returns the scan lines it drew. The rows of a frame draw every line
    /// once, in order.
    pub fn draw_row(
        &mut self,
        registers: &mut Registers,
        graphics: Graphics<'_>,
        picture: &mut Picture,
    ) -> Range<usize> {
        let setup = Setup::new(registers);
        let cards = card_row(&self.row_buffer, registers, &mut self.stack_index, graphics);
        let previous = core::mem::replace(&mut self.backdrop, cards.backdrop);
        let mut sprites = [None; OBJECTS];
        for (sprite, number) in sprites.iter_mut().zip(0u8..) {
            *sprite = Sprite::new(number, registers, &setup, &graphics);
        }

        let start = setup.top + i16::from(self.row) * LINES_PER_ROW;
        let first = if self.row == 0 { -1 } else { start };
        let last = if self.row == LAST_ROW {
            BELOW
        } else {
            start + LINES_PER_ROW - 1
        };
        for y in first..=last.min(BELOW) {
            let line = Line {
                y,
                cards: &cards,
                shown: usize::try_from((y - start) >> 1)
                    .ok()
                    .filter(|line| y >= start && *line < CARD_SIZE),
                blank: if y <= start { previous } else { cards.backdrop },
            };
            line.collide(&setup, &sprites, registers);
            if let Some(pixels) = usize::try_from(y)
                .ok()
                .and_then(|index| picture.get_mut(index))
            {
                line.draw(&setup, &sprites, pixels);
            }
        }
        let bound = |line: i16| usize::try_from(line).unwrap_or(0).min(HEIGHT);
        bound(first)..bound(last + 1)
    }
}

/// One scan line of the picture, or one of the border lines next to it.
struct Line<'a> {
    y: i16,
    cards: &'a CardRow,
    /// Line of the card row shown here, or none above and below the cards.
    shown: Option<usize>,
    /// Colour where the delays leave no card.
    blank: u8,
}

impl Line<'_> {
    fn background_set(&self, setup: &Setup, x: i16) -> u16 {
        self.shown
            .map_or(0, |line| window(&self.cards.set[line], x - setup.left))
    }

    fn collide(
        &self,
        setup: &Setup,
        sprites: &[Option<Sprite>; OBJECTS],
        registers: &mut Registers,
    ) {
        let on_border = self.y < setup.open_y || self.y < 0 || self.y == BELOW;
        let mut hits = [0u16; OBJECTS];
        for (number, sprite) in sprites.iter().enumerate() {
            let Some(sprite) = sprite.as_ref().filter(|sprite| sprite.interacts) else {
                continue;
            };
            let bits = sprite.line(self.y);
            if bits == 0 {
                continue;
            }
            if on_border || bits & sprite.edges != 0 {
                hits[number] |= COLLISION_BORDER;
            }
            if bits & sprite.inside & self.background_set(setup, sprite.x) != 0 {
                hits[number] |= COLLISION_BACKGROUND;
            }
            for (other_number, other) in sprites.iter().enumerate().skip(number + 1) {
                let Some(other) = other.as_ref().filter(|other| other.interacts) else {
                    continue;
                };
                if sprite.overlaps(bits, other, other.line(self.y)) {
                    hits[number] |= 1 << other_number;
                    hits[other_number] |= 1 << number;
                }
            }
        }
        for (number, bits) in (0u8..).zip(hits) {
            if bits != 0 {
                registers.collide(number, bits);
            }
        }
    }

    fn draw(&self, setup: &Setup, sprites: &[Option<Sprite>; OBJECTS], pixels: &mut [u8; WIDTH]) {
        let mut background = [self.blank; WIDTH];
        if let Some(line) = self.shown {
            let left = usize::from(setup.left.unsigned_abs());
            for (pixel, colour) in background
                .iter_mut()
                .skip(left)
                .zip(&self.cards.colours[line])
            {
                *pixel = *colour;
            }
        }
        *pixels = background;
        // The object with the lowest number covers the others, even where a
        // set background pixel then hides it.
        for sprite in sprites
            .iter()
            .rev()
            .flatten()
            .filter(|sprite| sprite.visible)
        {
            let bits = sprite.line(self.y);
            if bits == 0 {
                continue;
            }
            let hidden = if sprite.behind {
                self.background_set(setup, sprite.x)
            } else {
                0
            };
            for (x, bit) in (sprite.x..).zip((0..u16::BITS).rev()) {
                let mask = 1 << bit;
                if bits & mask == 0 {
                    continue;
                }
                let Ok(x) = usize::try_from(x) else {
                    continue;
                };
                if let Some(pixel) = pixels.get_mut(x) {
                    *pixel = if hidden & mask == 0 {
                        sprite.foreground
                    } else {
                        background[x]
                    };
                }
            }
        }
        if self.y < setup.open_y {
            *pixels = [setup.border; WIDTH];
        }
        for (x, pixel) in (0i16..).zip(pixels.iter_mut()) {
            if x < setup.open_x || x == RIGHT {
                *pixel = setup.border;
            }
        }
    }
}

/// Scan lines of a frame without the display-enable strobe.
pub fn blank(registers: &Registers, picture: &mut Picture) {
    picture.fill([register(registers, BORDER_COLOUR); WIDTH]);
}
