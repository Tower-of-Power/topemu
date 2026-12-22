// SPDX-License-Identifier: MPL-2.0
//! The physical 32-halfword host and macro FIFO (quirks 4 and 24).

use top_state::pod_struct;

pub(crate) const CAPACITY: u8 = 32;

#[derive(Clone, Copy, Default)]
pub(crate) struct Fifo {
    words: [u16; CAPACITY as usize],
    head: u8,
    len: u8,
}

pod_struct!(Fifo {
    1 => words: [u16; CAPACITY as usize],
    2 => head: u8 => 0..32,
    3 => len: u8 => 0..33,
});

impl Fifo {
    pub fn free(&self) -> u8 {
        CAPACITY - self.len
    }

    pub fn debug_words(&self) -> [u16; CAPACITY as usize] {
        core::array::from_fn(|index| {
            if index < usize::from(self.len) {
                self.words[(usize::from(self.head) + index) & (usize::from(CAPACITY) - 1)]
            } else {
                0
            }
        })
    }

    pub fn push(&mut self, word: u16) -> bool {
        if self.len == CAPACITY {
            return false;
        }
        let tail = (self.head + self.len) & (CAPACITY - 1);
        self.words[usize::from(tail)] = word;
        self.len += 1;
        true
    }

    pub fn pop(&mut self) -> Option<u16> {
        if self.len == 0 {
            return None;
        }
        let word = self.words[usize::from(self.head)];
        self.head = (self.head + 1) & (CAPACITY - 1);
        self.len -= 1;
        Some(word)
    }
}
