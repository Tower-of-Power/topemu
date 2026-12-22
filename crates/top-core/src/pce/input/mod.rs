// SPDX-License-Identifier: MPL-2.0
//! Controller socket and active-low digital pad, board specification note 10.

pub(super) mod memory_base;

use top_state::Pod;

pub(super) const PATH: [u8; 4] = *b"INPT";
pub(super) const CHUNK: [u8; 4] = *b"PCIO";

/// Pressed buttons in two four-bit groups, in physical D0–D3 order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PceButtons(pub u8);

impl PceButtons {
    pub const I: u8 = 0x01;
    pub const II: u8 = 0x02;
    pub const SELECT: u8 = 0x04;
    pub const RUN: u8 = 0x08;
    pub const UP: u8 = 0x10;
    pub const RIGHT: u8 = 0x20;
    pub const DOWN: u8 = 0x40;
    pub const LEFT: u8 = 0x80;
}

#[derive(Clone, Copy, Debug, Default, Pod)]
pub(super) struct PadState {
    #[id(1)]
    pub pins: u8,
    #[id(2)]
    pub pressed: u8,
}

pub(super) enum Input {
    Pad(PadState),
}

impl Input {
    pub fn read(&self, japanese: bool, expansion_present: bool) -> u8 {
        let Self::Pad(pad) = self;
        let data = match pad.pins {
            0 => !pad.pressed & 15,
            1 => !(pad.pressed >> 4) & 15,
            _ => 0,
        };
        data | 0x30 | (u8::from(japanese) << 6) | (u8::from(!expansion_present) << 7)
    }

    /// The new line levels, only when either pin changed.
    pub fn write(&mut self, data: u8) -> Option<u8> {
        let Self::Pad(pad) = self;
        let pins = data & 3;
        let changed = pad.pins != pins;
        pad.pins = pins;
        changed.then_some(pins)
    }

    pub fn press(&mut self, pressed: PceButtons) {
        let Self::Pad(pad) = self;
        pad.pressed = pressed.0;
    }

    pub fn reset(&mut self) -> Option<u8> {
        self.write(0)
    }

    pub fn save(&self) -> PadState {
        match self {
            Self::Pad(pad) => *pad,
        }
    }
}
