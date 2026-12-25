// SPDX-License-Identifier: MPL-2.0
//! The front sockets of the PlayStation: two controller ports, each with a
//! memory card slot.
//!
//! # Used in
//!
//! - Every console model.
//!
//! # Overview
//!
//! A controller port and the card slot above it share one select line, and
//! all four sockets share the data and acknowledge lines \[1]. Each device
//! compares the first byte with its own address, so at most one answers. This
//! module joins the devices to those lines and times the acknowledge pulse;
//! [`crate::sio0`] is the other end.
//!
//! The board calls [`FrontSockets::select`] after each write to the control
//! register, [`FrontSockets::exchange`] when a byte has ended, and
//! [`FrontSockets::step`] as time passes.
//!
//! Evidence label: `doc (psx-spx)` \[1] unless a line says otherwise.
//!
//! # Register / port map
//!
//! None. The registers are those of [`crate::sio0`].
//!
//! # Behaviour and quirks
//!
//! 1. A line that nothing drives reads one, so an empty socket answers
//!    `0xff` and never acknowledges.
//! 2. The acknowledge stays low for about 100 clocks.
//! 3. A change of the select line ends the pulse and drops one that is due
//!    (`single-source (Mednafen)` \[2]).
//!
//! # Known unknowns
//!
//! - U-4550: the time of the acknowledge, for each device.
//!
//! # References
//!
//! 1. `psx-spx`, "Controllers and Memory Cards" (port signals),
//!    <https://psx-spx.consoledev.net/controllersandmemorycards/>. Community
//!    specification.
//! 2. Mednafen `psx`:
//!    `ref: beetle-psx-libretro@afb665d0b73fe47baac70106baf85802ac0f57a2:mednafen/psx/frontio.c:900-935,991-1105`.
//!    Read for behaviour.

use top_state::pod_struct;

use crate::{
    card::{CardMemory, MemoryCard},
    pad::DigitalPad,
};

/// Clocks the acknowledge stays low (note 2).
const PULSE: u32 = 100;
/// The value of `selected` with no port selected.
const NO_PORT: u8 = 2;

/// What a device does during one byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Answer {
    /// The byte it sends.
    pub data: u8,
    /// Clocks from the end of the byte to the acknowledge, if there is one.
    pub acknowledge: Option<u32>,
}

impl Answer {
    /// A device that stays off the lines.
    pub const NONE: Self = Self {
        data: 0xff,
        acknowledge: None,
    };
}

/// The shared lines: the selected port and the acknowledge pulse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrontLines {
    selected: u8,
    /// Clocks until the acknowledge goes low, or zero.
    due: u32,
    /// Clocks until it goes high again, or zero.
    low: u32,
}

pod_struct!(FrontLines { 1 => selected: u8 => 0 .. 3, 2 => due: u32, 3 => low: u32 });

/// The four sockets and what is in them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrontSockets {
    pads: [Option<DigitalPad>; 2],
    cards: [Option<MemoryCard>; 2],
    lines: FrontLines,
}

pod_struct!(FrontSockets {
    1 => pads: [Option<DigitalPad>; 2], 2 => cards: [Option<MemoryCard>; 2],
    3 => lines: FrontLines,
});

impl Default for FrontSockets {
    fn default() -> Self {
        Self::new()
    }
}

impl FrontSockets {
    /// Four empty sockets.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pads: [None; 2],
            cards: [None; 2],
            lines: FrontLines {
                selected: NO_PORT,
                due: 0,
                low: 0,
            },
        }
    }

    /// Plugs a pad into port 0 or 1, or unplugs it.
    ///
    /// # Panics
    /// Panics for another port.
    pub fn set_pad(&mut self, port: usize, pad: Option<DigitalPad>) {
        self.pads[port] = pad;
    }

    /// Plugs a card into slot 0 or 1, or unplugs it.
    ///
    /// # Panics
    /// Panics for another slot.
    pub fn set_card(&mut self, slot: usize, card: Option<MemoryCard>) {
        self.cards[slot] = card;
    }

    /// The cards.
    #[must_use]
    pub const fn cards(&self) -> [Option<MemoryCard>; 2] {
        self.cards
    }

    /// The shared lines.
    #[must_use]
    pub const fn lines(&self) -> FrontLines {
        self.lines
    }

    /// Replaces the shared lines with saved ones.
    pub const fn set_lines(&mut self, lines: FrontLines) {
        self.lines = lines;
    }

    /// The pads.
    #[must_use]
    pub const fn pads(&self) -> [Option<DigitalPad>; 2] {
        self.pads
    }

    /// The pad in port 0 or 1.
    pub fn pad_mut(&mut self, port: usize) -> Option<&mut DigitalPad> {
        self.pads.get_mut(port)?.as_mut()
    }

    /// Follows the select lines. Returns `true` if they changed; the
    /// acknowledge line is high then (note 3).
    pub fn select(&mut self, port: Option<u8>) -> bool {
        let selected = port.unwrap_or(NO_PORT).min(NO_PORT);
        if selected == self.lines.selected {
            return false;
        }
        self.lines.selected = selected;
        self.lines.due = 0;
        self.lines.low = 0;
        let port = usize::from(selected);
        if let Some(Some(pad)) = self.pads.get_mut(port) {
            pad.select();
        }
        if let Some(Some(card)) = self.cards.get_mut(port) {
            card.select();
        }
        true
    }

    /// Exchanges one byte with the devices of the selected port. `memory`
    /// holds the contents of the two cards.
    pub fn exchange(&mut self, sent: u8, memory: &mut [CardMemory; 2]) -> u8 {
        let port = usize::from(self.lines.selected);
        let pad = match self.pads.get_mut(port) {
            Some(Some(pad)) => pad.exchange(sent),
            _ => Answer::NONE,
        };
        let card = match (self.cards.get_mut(port), memory.get_mut(port)) {
            (Some(Some(card)), Some(contents)) => card.exchange(sent, contents),
            _ => Answer::NONE,
        };
        self.lines.due = pad.acknowledge.or(card.acknowledge).unwrap_or(0);
        pad.data & card.data
    }

    /// Clocks until the acknowledge line changes.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.lines.due > 0 {
            Some(self.lines.due)
        } else if self.lines.low > 0 {
            Some(self.lines.low)
        } else {
            None
        }
    }

    /// Lets time pass, at most [`FrontSockets::wait`] at once. Returns the
    /// new state of the acknowledge line if it changed: `true` while a device
    /// pulls it low.
    pub const fn step(&mut self, clocks: u32) -> Option<bool> {
        if self.lines.due > 0 {
            self.lines.due = self.lines.due.saturating_sub(clocks);
            if self.lines.due == 0 {
                self.lines.low = PULSE;
                return Some(true);
            }
        } else if self.lines.low > 0 {
            self.lines.low = self.lines.low.saturating_sub(clocks);
            if self.lines.low == 0 {
                return Some(false);
            }
        }
        None
    }
}
