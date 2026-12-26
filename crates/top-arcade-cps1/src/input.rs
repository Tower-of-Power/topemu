// SPDX-License-Identifier: MPL-2.0
//! JAMMA and home input wiring. See the board specification §4 in
//! docs/research/cps1/README.md:143-175 (single-source, U-5602).

use crate::Cps1Variant;
use top_state::Pod;

/// Pressed switches are high here. Directions are right, left, down, up
/// in bits 0..3. Action 1 is bit 0, through action 6 in bit 5.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Pad {
    #[id(1)]
    pub directions: u8,
    #[id(2)]
    pub actions: u8,
    #[id(3)]
    pub start: bool,
    #[id(4)]
    pub select: bool,
}

impl Pad {
    pub const IDLE: Self = Self {
        directions: 0,
        actions: 0,
        start: false,
        select: false,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Inputs {
    #[id(1)]
    pub pads: [Pad; 2],
    #[id(2)]
    pub coins: [bool; 2],
    #[id(3)]
    pub service: bool,
    #[id(4)]
    pub test: bool,
}

impl Inputs {
    pub const IDLE: Self = Self {
        pads: [Pad::IDLE; 2],
        coins: [false; 2],
        service: false,
        test: false,
    };

    pub(crate) fn valid(self, variant: Cps1Variant) -> bool {
        self.pads
            .iter()
            .all(|pad| pad.directions <= 15 && pad.actions <= 63)
            && (variant == Cps1Variant::Arcade
                || (!self.test && !self.service && self.coins == [false; 2]))
    }

    pub(crate) fn players(self, variant: Cps1Variant) -> u16 {
        let mask = if variant == Cps1Variant::Changer {
            15
        } else {
            7
        };
        !u16::from_le_bytes(
            self.pads
                .map(|p| (p.directions & 15) | ((p.actions & mask) << 4)),
        )
    }

    pub(crate) fn system(self, variant: Cps1Variant) -> u8 {
        let mut bits = 0;
        for (i, pad) in self.pads.iter().enumerate() {
            bits |= u8::from(pad.start) << (4 + i);
            if variant == Cps1Variant::Changer {
                bits |= ((pad.actions >> 4) & 1) << i;
                bits |= u8::from(pad.select) << (2 + i);
                bits |= ((pad.actions >> 5) & 1) << (6 + i);
            } else {
                bits |= u8::from(self.coins[i]) << i;
            }
        }
        if variant == Cps1Variant::Arcade {
            bits |= u8::from(self.service) << 2 | u8::from(self.test) << 6;
        }
        !bits
    }

    pub(crate) fn kicks(self) -> u16 {
        let [first, second] = self.pads.map(|p| (p.actions >> 3) & 7);
        !u16::from(first | second << 4)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Outputs {
    #[id(1)]
    pub counters: [u32; 2],
    #[id(2)]
    pub locked: [bool; 2],
    #[id(3)]
    meters: u8,
}

impl Outputs {
    pub(crate) const IDLE: Self = Self {
        counters: [0; 2],
        locked: [false; 2],
        meters: 0,
    };

    pub(crate) fn valid(self, variant: Cps1Variant) -> bool {
        self.meters < 4 && (variant == Cps1Variant::Arcade || self == Self::IDLE)
    }

    pub(crate) fn write(&mut self, data: u8) {
        for i in 0..2 {
            if data & !self.meters & (1 << i) != 0 {
                self.counters[i] = self.counters[i].wrapping_add(1);
            }
            self.locked[i] = data & (4 << i) == 0;
        }
        self.meters = data & 3;
    }
}
