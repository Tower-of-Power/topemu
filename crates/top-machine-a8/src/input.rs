// SPDX-License-Identifier: MPL-2.0
//! Timestamped console inputs at the motherboard boundary (ADR-0039 §§2–3).

use top_a8::console::ConsoleKey;
use top_state::{Pod, StateError};

use crate::machine::MAX_CUT;

pub(super) const CAPACITY: u16 = 64;

/// An event admitted at an A8-local timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConsoleInput {
    pub key: ConsoleKey,
    pub pressed: bool,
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
    key: ConsoleKey,
    #[id(3)]
    pressed: bool,
}

impl Stamped {
    const EMPTY: Self = Self {
        tick: u64::MAX,
        key: ConsoleKey::Start,
        pressed: false,
    };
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

    pub(super) fn insert(&mut self, tick: u64, input: ConsoleInput) -> Result<(), InputError> {
        let len = usize::from(self.len);
        if len == self.queue.len() {
            return Err(InputError::QueueFull);
        }
        let index = self.queue[..len].partition_point(|old| old.tick <= tick);
        self.queue.copy_within(index..len, index + 1);
        self.queue[index] = Stamped {
            tick,
            key: input.key,
            pressed: input.pressed,
        };
        self.len += 1;
        Ok(())
    }

    #[inline]
    pub(super) const fn next(&self) -> u64 {
        // The vacant slots carry u64::MAX, outside the admitted clock range.
        self.queue[0].tick
    }

    pub(super) fn pop(&mut self) -> ConsoleInput {
        let len = usize::from(self.len);
        let Stamped { key, pressed, .. } = self.queue[0];
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = Stamped::EMPTY;
        self.len -= 1;
        ConsoleInput { key, pressed }
    }

    pub(super) fn valid_at(&self, cut: u64) -> bool {
        self.queue
            .split_at_checked(usize::from(self.len))
            .is_some_and(|(used, padding)| {
                used.iter().all(|item| (cut..=MAX_CUT).contains(&item.tick))
                    && used.windows(2).all(|pair| pair[0].tick <= pair[1].tick)
                    && padding.iter().all(|item| *item == Stamped::EMPTY)
            })
    }
}
