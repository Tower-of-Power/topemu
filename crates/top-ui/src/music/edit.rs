// SPDX-License-Identifier: MPL-2.0
use egui::Key;
use top_music::{Effect, Id, Note, Row, Subsong};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Field {
    #[default]
    Note,
    Instrument,
    Volume,
    Effect(usize),
}

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Note(Note, Option<Id>),
    Instrument(Option<Id>),
    Volume(Option<u8>),
    Effect(usize, Option<Effect>),
}

pub(super) fn pattern(sub: &Subsong, order: usize, channel: usize) -> &[Row] {
    &sub.patterns[channel][&sub.orders[order][channel]]
}

pub(super) fn row_count(sub: &Subsong, order: usize) -> usize {
    (0..top_music::CHANNELS)
        .map(|channel| pattern(sub, order, channel).len())
        .max()
        .unwrap_or(1)
}

pub(super) fn links(sub: &Subsong, channel: usize) -> [u16; 256] {
    let mut counts = [0; 256];
    for order in &sub.orders {
        counts[usize::from(order[channel].0)] += 1;
    }
    counts
}

impl Edit {
    pub fn row(self, mut row: Row) -> Row {
        match self {
            Edit::Note(note, instrument) => {
                row.note = note;
                if instrument.is_some() {
                    row.instrument = instrument;
                }
            }
            Edit::Instrument(value) => row.instrument = value,
            Edit::Volume(value) => row.volume = value,
            Edit::Effect(slot, value) => {
                if slot >= row.effects.len() && value.is_some() {
                    row.effects.resize(slot + 1, None);
                }
                if let Some(effect) = row.effects.get_mut(slot) {
                    *effect = value;
                }
            }
        }
        row
    }
}

pub(super) fn apply(
    sub: &mut Subsong,
    order: usize,
    channel: usize,
    index: usize,
    row: Row,
    clone: bool,
) -> Result<bool, &'static str> {
    let id = sub.orders[order][channel];
    if sub.patterns[channel][&id]
        .get(index)
        .map_or_else(|| row == Row::default(), |old| *old == row)
    {
        return Ok(false);
    }
    let table = &mut sub.patterns[channel];
    let id = if clone {
        let next = (0..=u8::MAX)
            .map(Id)
            .find(|id| !table.contains_key(id))
            .ok_or("All pattern IDs on this channel are in use")?;
        table.insert(next, table[&id].clone());
        sub.orders[order][channel] = next;
        next
    } else {
        id
    };
    let rows = table.get_mut(&id).unwrap();
    if index >= rows.len() {
        rows.resize_with(index + 1, Row::default);
    }
    rows[index] = row;
    Ok(true)
}

pub(super) fn piano(key: Option<Key>, octave: u8) -> Option<Note> {
    let offset = match key? {
        Key::Z => 0,
        Key::S => 1,
        Key::X => 2,
        Key::D => 3,
        Key::C => 4,
        Key::V => 5,
        Key::G => 6,
        Key::B => 7,
        Key::H => 8,
        Key::N => 9,
        Key::J => 10,
        Key::M => 11,
        Key::Comma | Key::Q => 12,
        Key::L | Key::Num2 => 13,
        Key::Period | Key::W => 14,
        Key::Num3 => 15,
        Key::E => 16,
        Key::R => 17,
        Key::Num5 => 18,
        Key::T => 19,
        Key::Num6 => 20,
        Key::Y => 21,
        Key::Num7 => 22,
        Key::U => 23,
        Key::I => 24,
        Key::Num9 => 25,
        Key::O => 26,
        Key::Num0 => 27,
        Key::P => 28,
        Key::Equals => return Some(Note::Off),
        _ => return None,
    };
    let pitch = octave * 12 + offset;
    (pitch < 120).then_some(Note::Pitch(pitch))
}

pub(super) fn hex(key: Key) -> Option<char> {
    let label = key.name();
    (label.len() == 1)
        .then(|| label.chars().next())
        .flatten()
        .filter(char::is_ascii_hexdigit)
}

pub(super) fn hex_edit(field: Field, digits: &str, enter: bool) -> Option<Edit> {
    let byte = |s: &str| u8::from_str_radix(s, 16).ok();
    match field {
        Field::Instrument if digits.len() == 2 => Some(Edit::Instrument(byte(digits).map(Id))),
        Field::Volume if digits.len() == 2 => Some(Edit::Volume(byte(digits))),
        Field::Effect(slot) => {
            let extended = matches!(
                digits.get(..2),
                Some(
                    "09" | "10"
                        | "11"
                        | "12"
                        | "13"
                        | "14"
                        | "15"
                        | "17"
                        | "18"
                        | "20"
                        | "61"
                        | "EC"
                        | "ED"
                )
            );
            if digits.len() < 3 || (!enter && extended && digits.len() == 3) {
                return None;
            }
            let (command, value) = digits.split_at(digits.len() - 2);
            Some(Edit::Effect(
                slot,
                Some(Effect {
                    command: byte(command)?,
                    value: byte(value)?,
                }),
            ))
        }
        _ => None,
    }
}
