// SPDX-License-Identifier: MPL-2.0
//! Connector signals. The board owns slot priority and open-bus resolution.

use alloc::boxed::Box;
use top_time::Time;

use super::{Cartridge, RTime8};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Select {
    Lower,
    Upper,
    Control,
}

impl Select {
    /// Decode the cartridge apertures and the offset within the selected one.
    #[must_use]
    pub const fn decode(address: u16) -> Option<(Self, u16)> {
        match address {
            0x8000..=0x9fff => Some((Self::Lower, address - 0x8000)),
            0xa000..=0xbfff => Some((Self::Upper, address - 0xa000)),
            0xd500..=0xd5ff => Some((Self::Control, address - 0xd500)),
            _ => None,
        }
    }
}

/// A real bus strobe, including dummy CPU and ANTIC reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CartEdge {
    pub time: Time,
    pub address: u16,
}

/// Cartridge claims sampled before selecting L/H, and again after the strobe.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Claims {
    pub rd4: bool,
    pub rd5: bool,
}

impl Claims {
    pub(crate) const NONE: Self = Self::new(false, false);

    pub(crate) const fn new(rd4: bool, rd5: bool) -> Self {
        Self { rd4, rd5 }
    }
}

/// A read's contribution to the bus. The host resolves the remaining bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Driven {
    pub value: u8,
    pub mask: u8,
}

impl Driven {
    pub const OPEN: Self = Self { value: 0, mask: 0 };

    #[must_use]
    pub const fn byte(value: u8) -> Self {
        Self { value, mask: 0xff }
    }
}

/// A physical cartridge connector. An SDX cartridge owns one of these.
#[derive(Clone, Debug, Default)]
pub enum Slot {
    #[default]
    Empty,
    Mounted(Cartridge),
    Clock(Box<RTime8>),
}

impl Slot {
    #[must_use]
    pub fn claims(&self) -> Claims {
        match self {
            Self::Empty => Claims::NONE,
            Self::Mounted(cart) => cart.claims(),
            Self::Clock(clock) => clock.claims(),
        }
    }

    pub fn advance(&mut self, time: Time) {
        match self {
            Self::Empty => {}
            Self::Mounted(cart) => cart.advance(time),
            Self::Clock(clock) => clock.advance(time),
        }
    }

    pub fn read(&mut self, edge: CartEdge) -> Driven {
        match self {
            Self::Empty => Driven::OPEN,
            Self::Mounted(cart) => cart.read(edge),
            Self::Clock(clock) => clock.read(edge),
        }
    }

    pub fn write(&mut self, edge: CartEdge, value: u8) {
        match self {
            Self::Empty => {}
            Self::Mounted(cart) => cart.write(edge, value),
            Self::Clock(clock) => clock.write(edge, value),
        }
    }

    #[must_use]
    pub fn peek(&self, address: u16) -> Driven {
        match self {
            Self::Empty => Driven::OPEN,
            Self::Mounted(cart) => cart.peek(address),
            Self::Clock(clock) => clock.peek(address),
        }
    }
}
