// SPDX-License-Identifier: MPL-2.0
//! The fixed panel and the two independent handsets.

use top_state::{Pod, StateError};
use top_time::{DomainId, Time};

use crate::{Button, Inputs, Key, MAX_CUT, Player};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Contact {
    Panel(Key),
    Pad(Player, Button),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputError {
    Time,
    Full,
    State(StateError),
}

pub const INPUT_CAPACITY: usize = 64;

/// Stable file codes, ordered by port then by bit.
const CONTACTS: [Contact; 24] = {
    use Contact::{Pad, Panel};
    use Player::{One, Two};
    [
        Pad(One, Button::Sl),
        Pad(One, Button::Sr),
        Pad(One, Button::Down),
        Pad(One, Button::Left),
        Pad(One, Button::Up),
        Pad(One, Button::Right),
        Panel(Key::Enter),
        Panel(Key::Pallet),
        Panel(Key::Mode),
        Panel(Key::Monitor),
        Panel(Key::One),
        Panel(Key::Two),
        Panel(Key::ColorLeft),
        Panel(Key::ColorRight),
        Panel(Key::CursorLeft),
        Panel(Key::CursorUp),
        Panel(Key::CursorDown),
        Panel(Key::CursorRight),
        Pad(Two, Button::Sl),
        Pad(Two, Button::Sr),
        Pad(Two, Button::Down),
        Pad(Two, Button::Left),
        Pad(Two, Button::Up),
        Pad(Two, Button::Right),
    ]
};

#[derive(Clone, Copy, Eq, PartialEq, Pod)]
struct Change {
    #[id(1)]
    at: u64,
    #[id(2)]
    #[range(0..24)]
    code: u8,
    #[id(3)]
    closed: bool,
}

const UNUSED: Change = Change {
    at: 0,
    code: 0,
    closed: false,
};

#[derive(Clone, Copy, Pod)]
pub(crate) struct Queue {
    #[id(1)]
    #[range(0..65)]
    len: u8,
    #[id(2)]
    changes: [Change; INPUT_CAPACITY],
}

impl Queue {
    pub const EMPTY: Self = Self {
        len: 0,
        changes: [UNUSED; INPUT_CAPACITY],
    };

    pub fn insert(&mut self, cut: u64, change: (Time, Contact, bool)) -> Result<(), InputError> {
        let (time, contact, closed) = change;
        let at = time.edge;
        if time.domain != DomainId::Md || !(cut..MAX_CUT).contains(&at) {
            return Err(InputError::Time);
        }
        let len = usize::from(self.len);
        if len == INPUT_CAPACITY {
            return Err(InputError::Full);
        }
        let code = (0_u8..)
            .zip(CONTACTS)
            .find(|&(_, c)| c == contact)
            .expect("all contacts")
            .0;
        let pos = self.changes[..len].partition_point(|event| event.at <= at);
        self.changes.copy_within(pos..len, pos + 1);
        self.changes[pos] = Change { at, code, closed };
        self.len += 1;
        Ok(())
    }

    pub fn next(&self) -> u64 {
        if self.len == 0 {
            u64::MAX
        } else {
            self.changes[0].at
        }
    }

    pub fn apply(&mut self, at: u64, inputs: &mut Inputs, mut trace: impl FnMut(u8, bool, u8)) {
        let len = usize::from(self.len);
        let count = self.changes[..len].partition_point(|event| event.at == at);
        for (order, event) in (0_u8..).zip(&self.changes[..count]) {
            match CONTACTS[usize::from(event.code)] {
                Contact::Panel(key) => inputs.set_key(key, event.closed),
                Contact::Pad(player, button) => inputs.set_button(player, button, event.closed),
            }
            trace(event.code, event.closed, order);
        }
        self.changes.copy_within(count..len, 0);
        self.changes[len - count..len].fill(UNUSED);
        self.len -= u8::try_from(count).expect("bounded queue");
    }

    pub fn valid_at(&self, mut earliest: u64) -> bool {
        let Some((active, tail)) = self.changes.split_at_checked(usize::from(self.len)) else {
            return false;
        };
        for event in active {
            if !(earliest..MAX_CUT).contains(&event.at) || usize::from(event.code) >= CONTACTS.len()
            {
                return false;
            }
            earliest = event.at;
        }
        tail.iter().all(|&event| event == UNUSED)
    }
}
