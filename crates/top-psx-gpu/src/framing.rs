// SPDX-License-Identifier: MPL-2.0
//! Command framing: which words of port 0 start a command and how many
//! follow (crate header, command table and note 3).

use crate::vram::Transfer;
use top_state::pod_struct;

/// The part a word plays in the stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Role {
    /// The first word of a command.
    Command,
    /// A parameter, a vertex word of a polyline or copy data.
    Parameter,
    /// The end word of a polyline.
    End,
}

/// Follows the word stream of port 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Framing {
    /// Bits 31..24 of the open command.
    command: u8,
    /// Words still expected. For a polyline, words of the open vertex.
    left: u32,
    /// Parameter words taken so far, saturating.
    taken: u8,
    /// An open polyline has its first two vertices.
    polyline: bool,
}

pod_struct!(Framing {
    1 => command: u8, 2 => left: u32, 3 => taken: u8, 4 => polyline: bool,
});

impl Framing {
    /// Nothing is open.
    pub(crate) const IDLE: Self = Self {
        command: 0,
        left: 0,
        taken: 0,
        polyline: false,
    };

    /// Fixed number of words after the first word of a command.
    #[must_use]
    pub const fn parameters(command: u8) -> u32 {
        let textured = (command >> 2 & 1) as u32;
        let shaded = (command >> 4 & 1) as u32;
        match command >> 5 {
            1 => {
                let vertices = 3 + (command >> 3 & 1) as u32;
                vertices * (1 + textured) + (vertices - 1) * shaded
            }
            2 => 2 + shaded,
            3 => 1 + textured + (command & 0x18 == 0) as u32,
            4 => 3,
            5 | 6 => 2,
            _ => {
                if command == 0x02 {
                    2
                } else {
                    0
                }
            }
        }
    }

    /// Whether the next word starts a command.
    #[must_use]
    pub const fn is_idle(self) -> bool {
        self.left == 0 && !self.polyline
    }

    /// Bits 31..24 of the open command.
    pub(crate) const fn command(self) -> u8 {
        self.command
    }

    /// Parameter words taken by the open command.
    pub(crate) const fn taken(self) -> u8 {
        self.taken
    }

    /// Whether all words of the current unit have arrived: the whole
    /// command, or one more vertex of a polyline.
    pub(crate) const fn unit_complete(self) -> bool {
        self.left == 0
    }

    /// Takes one word. The data of a copy covers at most `ROWS` lines.
    pub(crate) const fn accept<const ROWS: usize>(&mut self, word: u32) -> Role {
        if self.is_idle() {
            self.command = (word >> 24) as u8;
            self.left = Self::parameters(self.command);
            self.taken = 0;
            return Role::Command;
        }
        if self.left == 0 {
            // The first word of a further polyline vertex (note 3).
            if word & 0xf000_f000 == 0x5000_5000 {
                self.polyline = false;
                return Role::End;
            }
            self.left = 1 + (self.command >> 4 & 1) as u32;
        }
        self.left -= 1;
        self.taken = self.taken.saturating_add(1);
        if self.left == 0 {
            match self.command >> 5 {
                2 => self.polyline = self.command & 8 != 0,
                5 if self.taken == 2 => self.left = Transfer::<ROWS>::new(0, word).words(),
                _ => {}
            }
        }
        Role::Parameter
    }
}
