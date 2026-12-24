// SPDX-License-Identifier: MPL-2.0
//! Timestamped console and keyboard inputs at the motherboard boundary (ADR-0039 §§2–3).

use top_a8::{
    console::ConsoleKey,
    keyboard::{Key, Modifier},
};
use top_state::{Pod, StateError};

use crate::machine::MAX_CUT;

pub(super) const CAPACITY: u16 = 64;

/// An event admitted at an A8-local timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConsoleInput {
    pub key: ConsoleKey,
    pub pressed: bool,
}

/// A keyboard connection change or physical switch level.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardInput {
    Connected(bool),
    Key { key: Key, pressed: bool },
    Modifier { modifier: Modifier, pressed: bool },
}

#[derive(Clone, Copy)]
pub(super) enum PanelInput {
    Console(ConsoleInput),
    Keyboard(KeyboardInput),
}

/// Rejection at the timestamped input boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputError {
    Time,
    QueueFull,
    /// The board has no such controller jack.
    Port,
    State(StateError),
}

impl From<StateError> for InputError {
    fn from(error: StateError) -> Self {
        Self::State(error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Stamped {
    #[id(1)]
    tick: u64,
    #[id(2)]
    contact: u8,
    #[id(3)]
    pressed: bool,
}

impl Stamped {
    const EMPTY: Self = Self {
        tick: u64::MAX,
        contact: Self::START,
        pressed: false,
    };

    // Matrix codes retain their six scan bits. The extra values belong only
    // to the A8IO continuation, independently of the host wire tags.
    const CONTROL: u8 = 64;
    const SHIFT: u8 = 65;
    const BREAK: u8 = 66;
    const CONNECTED: u8 = 67;
    const START: u8 = 68;
    const SELECT: u8 = 69;
    const OPTION: u8 = 70;
    const RESET: u8 = 71;

    const fn new(tick: u64, input: PanelInput) -> Self {
        let (contact, pressed) = match input {
            PanelInput::Console(ConsoleInput { key, pressed }) => {
                let contact = match key {
                    ConsoleKey::Start => Self::START,
                    ConsoleKey::Select => Self::SELECT,
                    ConsoleKey::Option => Self::OPTION,
                    ConsoleKey::Reset => Self::RESET,
                };
                (contact, pressed)
            }
            PanelInput::Keyboard(KeyboardInput::Connected(present)) => (Self::CONNECTED, present),
            PanelInput::Keyboard(KeyboardInput::Key { key, pressed }) => (key as u8, pressed),
            PanelInput::Keyboard(KeyboardInput::Modifier { modifier, pressed }) => {
                let contact = match modifier {
                    Modifier::Control => Self::CONTROL,
                    Modifier::Shift => Self::SHIFT,
                    Modifier::Break => Self::BREAK,
                };
                (contact, pressed)
            }
        };
        Self {
            tick,
            contact,
            pressed,
        }
    }

    fn input(self) -> Option<PanelInput> {
        let pressed = self.pressed;
        let console = |key| PanelInput::Console(ConsoleInput { key, pressed });
        let modifier =
            |modifier| PanelInput::Keyboard(KeyboardInput::Modifier { modifier, pressed });
        Some(match self.contact {
            Self::START => console(ConsoleKey::Start),
            Self::SELECT => console(ConsoleKey::Select),
            Self::OPTION => console(ConsoleKey::Option),
            Self::RESET => console(ConsoleKey::Reset),
            Self::CONNECTED => PanelInput::Keyboard(KeyboardInput::Connected(pressed)),
            Self::CONTROL => modifier(Modifier::Control),
            Self::SHIFT => modifier(Modifier::Shift),
            Self::BREAK => modifier(Modifier::Break),
            code => PanelInput::Keyboard(KeyboardInput::Key {
                key: Key::from_scan_code(code)?,
                pressed,
            }),
        })
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct Inputs {
    #[id(1)]
    queue: [Stamped; CAPACITY as usize],
    #[id(2)]
    len: u16,
    #[id(3)]
    pub(super) reset_pending: bool,
}

impl Inputs {
    pub(super) const COLD: Self = Self {
        queue: [Stamped::EMPTY; CAPACITY as usize],
        len: 0,
        reset_pending: false,
    };

    pub(super) fn insert(&mut self, tick: u64, input: PanelInput) -> Result<(), InputError> {
        let len = usize::from(self.len);
        if len == self.queue.len() {
            return Err(InputError::QueueFull);
        }
        let index = self.queue[..len].partition_point(|old| old.tick <= tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = Stamped::new(tick, input);
        self.len += 1;
        Ok(())
    }

    #[inline]
    pub(super) const fn next(&self) -> u64 {
        // The vacant slots carry u64::MAX, outside the admitted clock range.
        self.queue[0].tick
    }

    pub(super) fn pop(&mut self) -> PanelInput {
        let len = usize::from(self.len);
        let input = self.queue[0].input().expect("validated panel input");
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = Stamped::EMPTY;
        self.len -= 1;
        input
    }

    /// Whether a release of `key` waits in the queue.
    pub(super) fn releases(&self, key: ConsoleKey) -> bool {
        self.queue[..usize::from(self.len)].iter().any(|item| {
            matches!(
                item.input(),
                Some(PanelInput::Console(ConsoleInput { key: queued, pressed: false }))
                    if queued == key
            )
        })
    }

    pub(super) fn valid_at(&self, cut: u64) -> bool {
        self.queue
            .split_at_checked(usize::from(self.len))
            .is_some_and(|(used, padding)| {
                used.iter()
                    .all(|item| (cut..=MAX_CUT).contains(&item.tick) && item.input().is_some())
                    && used.windows(2).all(|pair| pair[0].tick <= pair[1].tick)
                    && padding.iter().all(|item| *item == Stamped::EMPTY)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unfitted_and_out_of_range_queued_contacts() {
        let mut inputs = Inputs::COLD;
        for contact in [3, 255] {
            inputs.queue[0] = Stamped {
                tick: 0,
                contact,
                pressed: true,
            };
            inputs.len = 1;
            assert!(!inputs.valid_at(0));
        }
    }
}
