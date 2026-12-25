// SPDX-License-Identifier: MPL-2.0
//! Composition of one card row of the background (lib.rs notes 5 and 6).

use crate::{
    CARD_SIZE, COLUMNS,
    background::{Backdrop, Cell, Source, colour_stack, foreground_background},
    registers::{COLOUR_STACK, Mode, Registers},
};

/// Pixels per line of the background.
pub const WIDTH: usize = COLUMNS * CARD_SIZE;

/// Colour that shows the current stack entry in a squares cell.
const SQUARE_BACKDROP: u8 = 7;

/// The character memories, eight bytes per card, leftmost pixel in bit 7.
#[derive(Clone, Copy, Debug)]
pub struct Graphics<'a> {
    pub grom: &'a [u8],
    pub gram: &'a [u8],
}

impl Graphics<'_> {
    /// The eight lines of a card. Lines past the end of the memory are blank.
    #[must_use]
    pub fn picture(&self, source: Source, index: u8) -> [u8; CARD_SIZE] {
        let memory = match source {
            Source::Grom => self.grom,
            Source::Gram => self.gram,
        };
        let start = usize::from(index) * CARD_SIZE;
        let mut lines = [0; CARD_SIZE];
        for (line, byte) in lines.iter_mut().zip(memory.iter().skip(start)) {
            *line = *byte;
        }
        lines
    }
}

/// Eight pixel lines of background, before scrolling and borders.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CardRow {
    /// Colour of every pixel, 0..=15.
    pub colours: [[u8; WIDTH]; CARD_SIZE],
    /// The pixels that hide objects placed behind the background and that
    /// objects collide with, one byte per card, leftmost pixel in bit 7.
    pub set: [[u8; COLUMNS]; CARD_SIZE],
    /// Background colour of the last card.
    pub backdrop: u8,
}

/// Composes the row held in `words`. `stack_index` is the current entry of
/// the colour stack; it carries over from row to row and restarts with the
/// frame ([`crate::sequencer::FrameState::stack_index`]).
#[must_use]
pub fn card_row(
    words: &[u16; COLUMNS],
    registers: &Registers,
    stack_index: &mut u8,
    graphics: Graphics<'_>,
) -> CardRow {
    let mut row = CardRow {
        colours: [[0; WIDTH]; CARD_SIZE],
        set: [[0; COLUMNS]; CARD_SIZE],
        backdrop: 0,
    };
    for (column, word) in words.iter().enumerate() {
        let cell = match registers.mode {
            Mode::ColourStack => colour_stack(*word),
            Mode::ForegroundBackground => foreground_background(*word),
        };
        match cell {
            Cell::Card {
                source,
                index,
                foreground,
                backdrop,
            } => {
                let behind = match backdrop {
                    Backdrop::Colour(colour) => colour,
                    Backdrop::Stack { advance } => {
                        if advance {
                            *stack_index = (*stack_index + 1) & 3;
                        }
                        stack_colour(registers, *stack_index)
                    }
                };
                row.backdrop = behind;
                let picture = graphics.picture(source, index);
                for (line, bits) in picture.into_iter().enumerate() {
                    row.put(line, column, bits, [foreground; 2], behind);
                }
            }
            Cell::Squares([top_left, top_right, bottom_left, bottom_right]) => {
                let behind = stack_colour(registers, *stack_index);
                row.backdrop = behind;
                let top = [top_left, top_right];
                let bottom = [bottom_left, bottom_right];
                for line in 0..CARD_SIZE {
                    let colours = if line < CARD_SIZE / 2 { top } else { bottom };
                    row.put(line, column, square_bits(colours), colours, behind);
                }
            }
        }
    }
    row
}

fn stack_colour(registers: &Registers, index: u8) -> u8 {
    let [colour, _] = registers.raw[usize::from(COLOUR_STACK + (index & 3))].to_le_bytes();
    colour
}

/// The set pixels of one line of a squares cell.
fn square_bits([left, right]: [u8; 2]) -> u8 {
    let left = if left == SQUARE_BACKDROP { 0 } else { 0xf0 };
    let right = if right == SQUARE_BACKDROP { 0 } else { 0x0f };
    left | right
}

impl CardRow {
    /// Draws one line of one card. Set bits take the colour of their half,
    /// clear bits the colour `behind`.
    fn put(&mut self, line: usize, column: usize, bits: u8, halves: [u8; 2], behind: u8) {
        self.set[line][column] = bits;
        let start = column * CARD_SIZE;
        for (x, pixel) in self.colours[line][start..start + CARD_SIZE]
            .iter_mut()
            .enumerate()
        {
            *pixel = if bits & (0x80 >> x) == 0 {
                behind
            } else {
                halves[x / (CARD_SIZE / 2)]
            };
        }
    }
}
