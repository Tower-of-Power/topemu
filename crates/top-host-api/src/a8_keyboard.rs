// SPDX-License-Identifier: MPL-2.0
//! Default host bindings for the XEGS panel (ADR-0039 §3).

use super::{Input, Key, MatrixContact};

/// A physical position on the default host keyboard layout.
///
/// Row indices are zero-based, starting at the first number or letter on
/// the ANSI US layout. Adapters resolve platform scancodes to these positions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Position {
    NumberRow(u8),
    TopRow(u8),
    HomeRow(u8),
    BottomRow(u8),
    Space,
    Return,
    Escape,
    Tab,
    Backspace,
    Caps,
    Inverse,
    Help,
    Control,
    Shift,
    Break,
}

// Labels and contact codes from the XEGS panel table. The order within
// each row follows the host positions. Character lookup uses the labels
// directly, independent of the host layout or the active guest modifiers.
const NUMBER: &[(char, u8)] = &[
    ('1', 0x1f),
    ('2', 0x1e),
    ('3', 0x1a),
    ('4', 0x18),
    ('5', 0x1d),
    ('6', 0x1b),
    ('7', 0x33),
    ('8', 0x35),
    ('9', 0x30),
    ('0', 0x32),
    ('-', 0x0e),
    ('=', 0x0f),
];
const TOP: &[(char, u8)] = &[
    ('Q', 0x2f),
    ('W', 0x2e),
    ('E', 0x2a),
    ('R', 0x28),
    ('T', 0x2d),
    ('Y', 0x2b),
    ('U', 0x0b),
    ('I', 0x0d),
    ('O', 0x08),
    ('P', 0x0a),
    ('<', 0x36),
    ('>', 0x37),
    ('*', 0x07),
];
const HOME: &[(char, u8)] = &[
    ('A', 0x3f),
    ('S', 0x3e),
    ('D', 0x3a),
    ('F', 0x38),
    ('G', 0x3d),
    ('H', 0x39),
    ('J', 0x01),
    ('K', 0x05),
    ('L', 0x00),
    (';', 0x02),
    ('+', 0x06),
];
const BOTTOM: &[(char, u8)] = &[
    ('Z', 0x17),
    ('X', 0x16),
    ('C', 0x12),
    ('V', 0x10),
    ('B', 0x15),
    ('N', 0x23),
    ('M', 0x25),
    (',', 0x20),
    ('.', 0x22),
    ('/', 0x26),
];
const SPECIAL: &[(char, u8)] = &[
    (' ', 0x21),
    ('\r', 0x0c),
    ('\n', 0x0c),
    ('\x1b', 0x1c),
    ('\t', 0x2c),
    ('\x08', 0x34),
];

fn matrix(code: u8, pressed: bool) -> Option<Input> {
    Some(Input::Key {
        key: Key::Matrix(MatrixContact::from_scan_code(code)?),
        pressed,
    })
}

/// Map a character matching a key label to its switch event.
///
/// Letter case folds to one physical contact. Guest firmware interprets
/// modifiers and Caps. Characters without a matching contact return `None`.
#[must_use]
pub fn by_character(character: char, pressed: bool) -> Option<Input> {
    let label = character.to_ascii_uppercase();
    let &(_, code) = [NUMBER, TOP, HOME, BOTTOM, SPECIAL]
        .into_iter()
        .flatten()
        .find(|&&(key, _)| key == label)?;
    matrix(code, pressed)
}

/// Map a physical host position to its XEGS switch event.
#[must_use]
pub fn by_position(position: Position, pressed: bool) -> Option<Input> {
    let code = match position {
        Position::NumberRow(index) => NUMBER.get(usize::from(index))?.1,
        Position::TopRow(index) => TOP.get(usize::from(index))?.1,
        Position::HomeRow(index) => HOME.get(usize::from(index))?.1,
        Position::BottomRow(index) => BOTTOM.get(usize::from(index))?.1,
        Position::Space => 0x21,
        Position::Return => 0x0c,
        Position::Escape => 0x1c,
        Position::Tab => 0x2c,
        Position::Backspace => 0x34,
        Position::Caps => 0x3c,
        Position::Inverse => 0x27,
        Position::Help => 0x11,
        Position::Control => {
            return Some(Input::Key {
                key: Key::Control,
                pressed,
            });
        }
        Position::Shift => {
            return Some(Input::Key {
                key: Key::Shift,
                pressed,
            });
        }
        Position::Break => {
            return Some(Input::Key {
                key: Key::Break,
                pressed,
            });
        }
    };
    matrix(code, pressed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_mappings_emit_the_same_level_events() {
        for pressed in [false, true] {
            for (position, character, code) in [
                (Position::NumberRow(0), '1', 0x1f),
                (Position::TopRow(2), 'e', 0x2a),
                (Position::HomeRow(8), 'L', 0),
                (Position::BottomRow(3), 'v', 0x10),
                (Position::HomeRow(10), '+', 0x06),
                (Position::TopRow(12), '*', 0x07),
                (Position::Space, ' ', 0x21),
                (Position::Return, '\n', 0x0c),
            ] {
                assert_eq!(by_position(position, pressed), matrix(code, pressed));
                assert_eq!(by_character(character, pressed), matrix(code, pressed));
            }
        }
        assert_eq!(by_position(Position::HomeRow(255), true), None);
        assert_eq!(by_character('é', true), None);
        assert_eq!(by_position(Position::Help, true), matrix(0x11, true));
        assert_eq!(
            by_position(Position::Break, true),
            Some(Input::Key {
                key: Key::Break,
                pressed: true
            })
        );
    }
}
