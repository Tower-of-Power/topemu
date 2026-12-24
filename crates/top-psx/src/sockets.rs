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

/// The four sockets and what is in them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrontSockets {
    pads: [Option<DigitalPad>; 2],
    cards: [Option<MemoryCard>; 2],
    selected: u8,
    /// Clocks until the acknowledge goes low, or zero.
    due: u32,
    /// Clocks until it goes high again, or zero.
    low: u32,
}

pod_struct!(FrontSockets {
    1 => pads: [Option<DigitalPad>; 2], 2 => cards: [Option<MemoryCard>; 2],
    3 => selected: u8 => 0 .. 3, 4 => due: u32, 5 => low: u32,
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
            selected: NO_PORT,
            due: 0,
            low: 0,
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

    /// The pad in port 0 or 1.
    pub fn pad_mut(&mut self, port: usize) -> Option<&mut DigitalPad> {
        self.pads.get_mut(port)?.as_mut()
    }

    /// Follows the select lines. Returns `true` if they changed; the
    /// acknowledge line is high then (note 3).
    pub fn select(&mut self, port: Option<u8>) -> bool {
        let selected = port.unwrap_or(NO_PORT).min(NO_PORT);
        if selected == self.selected {
            return false;
        }
        self.selected = selected;
        self.due = 0;
        self.low = 0;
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
    /// holds the contents of the two cards; a card without contents does not
    /// answer.
    pub fn exchange(&mut self, sent: u8, memory: [Option<&mut CardMemory>; 2]) -> u8 {
        let port = usize::from(self.selected);
        let pad = match self.pads.get_mut(port) {
            Some(Some(pad)) => pad.exchange(sent),
            _ => Answer::NONE,
        };
        let contents = memory.into_iter().nth(port).flatten();
        let card = match (self.cards.get_mut(port), contents) {
            (Some(Some(card)), Some(contents)) => card.exchange(sent, contents),
            _ => Answer::NONE,
        };
        self.due = pad.acknowledge.or(card.acknowledge).unwrap_or(0);
        pad.data & card.data
    }

    /// Clocks until the acknowledge line changes.
    #[must_use]
    pub const fn wait(&self) -> Option<u32> {
        if self.due > 0 {
            Some(self.due)
        } else if self.low > 0 {
            Some(self.low)
        } else {
            None
        }
    }

    /// Lets time pass, at most [`FrontSockets::wait`] at once. Returns the
    /// new state of the acknowledge line if it changed: `true` while a device
    /// pulls it low.
    pub const fn step(&mut self, clocks: u32) -> Option<bool> {
        if self.due > 0 {
            self.due = self.due.saturating_sub(clocks);
            if self.due == 0 {
                self.low = PULSE;
                return Some(true);
            }
        } else if self.low > 0 {
            self.low = self.low.saturating_sub(clocks);
            if self.low == 0 {
                return Some(false);
            }
        }
        None
    }
}
