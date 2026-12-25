// SPDX-License-Identifier: MPL-2.0
//! The STIC for the debugger's pages: its registers, the background table,
//! the character memories and the frame sequence.

use alloc::vec::Vec;

use top_core::intv::{
    Board,
    stic::{
        BACKGROUND_WORDS, CARD_SIZE, COLUMNS, GRAM_BYTES, GROM_BYTES, OBJECTS, ROWS,
        background::{Backdrop, Cell, Source, colour_stack, foreground_background},
        compose::{WIDTH, card_row},
        object,
        palette::NTSC,
        registers::{
            BORDER_COLOUR, BORDER_EXTENSION, COLOUR_STACK, HORIZONTAL_DELAY, Mode,
            OBJECT_ATTRIBUTE, OBJECT_COLLISION, OBJECT_X, OBJECT_Y, Registers, VERTICAL_DELAY,
        },
        timing::Window,
    },
};
use top_host_api::{
    DebugError, INTV_COLUMNS, INTV_FIRST_RAM_CARD, INTV_ROWS, IntvCell, IntvCellView,
    IntvFrameView, IntvObjectView, IntvProbeExt, IntvSoundView, IntvSticView, IntvSticWindow,
};

use super::IntvSession;

/// Bus address of the background table.
const BACKGROUND_TABLE: u16 = 0x0200;
const ROM_CARDS: usize = GROM_BYTES / CARD_SIZE;
const RAM_CARDS: usize = GRAM_BYTES / CARD_SIZE;
const _: () = assert!(ROM_CARDS == INTV_FIRST_RAM_CARD as usize);
const _: () = assert!(COLUMNS == INTV_COLUMNS && ROWS == INTV_ROWS);

/// The low byte of a register.
fn low(registers: &Registers, index: u8) -> u8 {
    registers.raw[usize::from(index)].to_le_bytes()[0]
}

fn card_number(source: Source, index: u8) -> u16 {
    match source {
        Source::Grom => index.into(),
        Source::Gram => INTV_FIRST_RAM_CARD + u16::from(index),
    }
}

/// The words of the table with the background colour each one gets.
/// `stack_index` is the entry of the colour stack before the first word.
fn cells(words: &[u16], registers: &Registers, mut stack_index: u8) -> Vec<IntvCellView> {
    words
        .iter()
        .map(|&word| {
            let decoded = match registers.mode {
                Mode::ColourStack => colour_stack(word),
                Mode::ForegroundBackground => foreground_background(word),
            };
            let mut own = None;
            let cell = match decoded {
                Cell::Card {
                    source,
                    index,
                    foreground,
                    backdrop,
                } => {
                    let advances = backdrop == Backdrop::Stack { advance: true };
                    stack_index = (stack_index + u8::from(advances)) & 3;
                    if let Backdrop::Colour(colour) = backdrop {
                        own = Some(colour);
                    }
                    IntvCell::Card {
                        card: card_number(source, index),
                        foreground,
                        advances,
                    }
                }
                Cell::Squares(colours) => IntvCell::Squares(colours),
            };
            IntvCellView {
                word,
                cell,
                background: own.unwrap_or_else(|| low(registers, COLOUR_STACK + stack_index)),
            }
        })
        .collect()
}

fn object_view(registers: &Registers, number: u8) -> IntvObjectView {
    let raw = |base: u8| registers.raw[usize::from(base + number)];
    let object = object::decode(raw(OBJECT_X), raw(OBJECT_Y), raw(OBJECT_ATTRIBUTE));
    let mut index = object.card;
    if registers.mode == Mode::ForegroundBackground {
        index &= 0x3f;
    }
    if object.tall {
        index &= !1;
    }
    IntvObjectView {
        x: object.x,
        y: object.y,
        visible: object.visible,
        interacts: object.interacts,
        double_width: object.double_width,
        row_lines: 1 << object.height_shift,
        mirror_x: object.mirror_x,
        mirror_y: object.mirror_y,
        behind: object.behind,
        colour: object.foreground,
        card: card_number(object.source, index),
        tall: object.tall,
        collisions: raw(OBJECT_COLLISION),
    }
}

fn frame_view(board: &Board) -> IntvFrameView {
    let registers = board.stic();
    let (frame, timing) = (board.frame(), board.timing());
    let first = timing.first_row_request(
        low(registers, HORIZONTAL_DELAY),
        low(registers, VERTICAL_DELAY),
    );
    let mut rows = [first; INTV_ROWS];
    for (row, number) in rows.iter_mut().zip(0..) {
        *row += number * timing.cycles_per_row();
    }
    IntvFrameView {
        cycle: frame.cycle,
        cycles_per_frame: timing.cycles_per_frame(),
        cycles_per_line: timing.cycles_per_line,
        window: match frame.window(timing) {
            Window::Registers => IntvSticWindow::Registers,
            Window::Graphics => IntvSticWindow::Graphics,
            Window::Display => IntvSticWindow::Display,
        },
        registers_end: timing.register_window.into(),
        graphics_end: timing.graphics_window.into(),
        rows,
        row_request: timing.row_request_hold,
        requested: registers.display_enable || frame.enabled,
        picture: frame.enabled,
        interrupt: frame.interrupt,
        request_left: frame.request_left,
        granted: frame.granted,
        row: frame.row,
        table_row: frame.table_row,
        stack_index: frame.stack_index,
        words: frame.row_buffer,
    }
}

fn view(board: &Board) -> IntvSticView {
    let registers = board.stic();
    let graphics = board.graphics();
    let words: Vec<u16> = (BACKGROUND_TABLE..)
        .take(BACKGROUND_WORDS)
        .map(|address| board.peek(address))
        .collect();
    let mut background = Vec::with_capacity(BACKGROUND_WORDS * CARD_SIZE * CARD_SIZE);
    let mut stack_index = 0;
    let rows = words.chunks_exact(COLUMNS);
    for row in rows.filter_map(|row| <&[u16; COLUMNS]>::try_from(row).ok()) {
        let lines = card_row(row, registers, &mut stack_index, graphics).colours;
        background.extend_from_slice(lines.as_flattened());
    }
    debug_assert_eq!(background.len(), WIDTH * ROWS * CARD_SIZE);
    let memory = |source, count: usize| {
        (0u8..=u8::MAX)
            .take(count)
            .map(move |index| graphics.picture(source, index))
    };
    let extension = low(registers, BORDER_EXTENSION);
    let mut number = 0..;
    IntvSticView {
        palette: NTSC,
        cards: memory(Source::Grom, ROM_CARDS)
            .chain(memory(Source::Gram, RAM_CARDS))
            .collect(),
        cells: cells(&words, registers, 0),
        background,
        two_colours: registers.mode == Mode::ForegroundBackground,
        stack: [0, 1, 2, 3].map(|entry| low(registers, COLOUR_STACK + entry)),
        border: low(registers, BORDER_COLOUR),
        delay: [HORIZONTAL_DELAY, VERTICAL_DELAY].map(|index| low(registers, index)),
        extended: [extension & 1 != 0, extension & 2 != 0],
        objects: [(); OBJECTS].map(|()| object_view(registers, number.next().unwrap_or(0))),
        frame: frame_view(board),
    }
}

impl IntvProbeExt for IntvSession {
    fn intv_stic(&self) -> Result<IntvSticView, DebugError> {
        Ok(view(self.machine().board()))
    }

    fn intv_sound(&self) -> Result<IntvSoundView, DebugError> {
        Ok(super::sound_view::view(self.machine().board()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_takes_its_background_from_the_stack_or_from_itself() {
        let mut registers = Registers::COLD;
        registers.raw[usize::from(COLOUR_STACK)..][..4].copy_from_slice(&[1, 2, 3, 15]);
        // Card 1 of the ROM, a RAM card that advances, squares, another advance.
        let words = [0x000e, 0x2000 | 0x1800 | 0x0015, 0x3000 | 0x0207, 0x2000];
        let seen = cells(&words, &registers, 2);
        assert_eq!(
            seen.iter().map(|cell| cell.background).collect::<Vec<_>>(),
            [3, 15, 15, 1]
        );
        let card = |card, foreground, advances| IntvCell::Card {
            card,
            foreground,
            advances,
        };
        assert_eq!(seen[0].cell, card(1, 6, false));
        assert_eq!(seen[1].cell, card(258, 13, true));
        assert_eq!(seen[2].cell, IntvCell::Squares([7, 0, 0, 5]));

        registers.mode = Mode::ForegroundBackground;
        let seen = cells(&[0x3000 | 0x0800 | 0x0600 | 0x000a], &registers, 0);
        assert_eq!(seen[0].cell, card(257, 2, false));
        assert_eq!(seen[0].background, 15);
    }

    #[test]
    fn an_object_view_unpacks_its_registers() {
        let mut registers = Registers::COLD;
        registers.raw[3] = 0x0700 | 0x20;
        registers.raw[0x0b] = 0x0800 | 0x0200 | 0x0080 | 0x31;
        registers.raw[0x13] = 0x3000 | (0x7d << 3) | 5;
        registers.collide(3, 0x0301);
        let object = object_view(&registers, 3);
        let expected = IntvObjectView {
            x: 0x20,
            y: 0x31,
            visible: true,
            interacts: true,
            double_width: true,
            row_lines: 4,
            mirror_x: false,
            mirror_y: true,
            behind: true,
            colour: 13,
            card: 0x7c,
            tall: true,
            collisions: 0x0301,
        };
        assert_eq!(object, expected);
        // Only 64 cards of the ROM remain in this mode.
        registers.mode = Mode::ForegroundBackground;
        assert_eq!(object_view(&registers, 3).card, 0x3c);
    }
}
