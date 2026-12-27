// SPDX-License-Identifier: MPL-2.0
//! JAMMA and expansion contacts, docs/research/cps2/README.md:161-188,
//! 206-218. Digital wiring is cross-checked. Two-player cabinets with two
//! or three buttons leave the higher action contacts open on both primary
//! bytes (single-source, MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//! src/mame/capcom/cps2.cpp:1636-1654,1676-1682). Volume stepping and linear
//! gain follow the single-source model (U-5661). Special panels and
//! reversed lockouts are outside these wiring profiles (U-5670).

use crate::Board;
use top_bus::AsyncIn;
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Panel {
    Jamma = 1,
    SixButton,
    ThreePlayer,
    FourPlayer,
    TwoButton,
    ThreeButton,
}

impl Panel {
    fn players(self) -> usize {
        match self {
            Self::Jamma | Self::TwoButton | Self::ThreeButton | Self::SixButton => 2,
            Self::ThreePlayer => 3,
            Self::FourPlayer => 4,
        }
    }

    fn actions(self) -> u8 {
        match self {
            Self::SixButton => 63,
            Self::TwoButton => 3,
            Self::ThreeButton | Self::ThreePlayer => 7,
            Self::Jamma | Self::FourPlayer => 15,
        }
    }
}

/// Pressed directions in bits 0..3 (right, left, down, up). Action 1 is bit 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Pad {
    #[id(1)]
    pub directions: u8,
    #[id(2)]
    pub actions: u8,
    #[id(3)]
    pub start: bool,
    #[id(4)]
    pub coin: bool,
}

impl Pad {
    pub const IDLE: Self = Self {
        directions: 0,
        actions: 0,
        start: false,
        coin: false,
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Inputs {
    #[id(1)]
    pub pads: [Pad; 4],
    #[id(2)]
    pub test: bool,
    #[id(3)]
    pub service: bool,
    #[id(4)]
    /// Volume up and down, respectively.
    pub volume: [bool; 2],
}

impl Inputs {
    pub const IDLE: Self = Self {
        pads: [Pad::IDLE; 4],
        test: false,
        service: false,
        volume: [false; 2],
    };

    pub(super) fn connected(mut self, panel: Panel) -> Self {
        self.pads[panel.players()..].fill(Pad::IDLE);
        for pad in &mut self.pads {
            pad.directions &= 15;
            pad.actions &= panel.actions();
        }
        self
    }

    pub(super) fn players(self, panel: Panel, auxiliary: bool) -> u16 {
        let mask = if panel == Panel::SixButton {
            if auxiliary {
                let first = self.pads[0].actions >> 3;
                let second = (self.pads[1].actions >> 3) & 3;
                return !u16::from(first | second << 4);
            }
            7
        } else {
            15
        };
        let start = if auxiliary { 2 } else { 0 };
        !u16::from_le_bytes([start, start + 1].map(|i| {
            let pad = self.pads[i];
            pad.directions | (pad.actions & mask) << 4
        }))
    }

    pub(super) fn system(self, panel: Panel, data_out: bool) -> u16 {
        let mut contacts =
            u16::from(!data_out) | u16::from(self.test) << 1 | u16::from(self.service) << 2;
        for (index, pad) in self.pads.iter().enumerate() {
            contacts |= u16::from(pad.start) << (8 + index);
            contacts |= u16::from(pad.coin) << (12 + index);
        }
        if panel == Panel::SixButton {
            contacts |= u16::from(self.pads[1].actions & 0x20) << 9;
        }
        !contacts
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Outputs {
    #[id(1)]
    pub counters: [u32; 2],
    #[id(2)]
    pub volume: u8,
    #[id(3)]
    latch: u8,
}

impl Outputs {
    pub(super) const POWER: Self = Self {
        counters: [0; 2],
        volume: 39,
        latch: 0xf8,
    };

    #[must_use]
    pub fn locked(self) -> [bool; 4] {
        [0x10, 0x20, 0x40, 0x80].map(|bit| self.latch & bit == 0)
    }

    #[must_use]
    pub const fn sound_reset(self) -> bool {
        self.latch & 8 == 0
    }

    pub(super) fn reset_latch(&mut self) {
        self.latch = Self::POWER.latch;
    }

    pub(super) fn volume_pins(self) -> u16 {
        0xe000 | (0x1000 >> (self.volume / 5)) | (0x10 >> (self.volume % 5))
    }

    pub(super) fn adjust(&mut self, input: Inputs) {
        match input.volume {
            [true, false] => self.volume = (self.volume + 1).min(39),
            [false, true] => self.volume = self.volume.saturating_sub(1),
            _ => {}
        }
    }

    pub(super) fn gain(self, pair: [i16; 2]) -> [i16; 2] {
        pair.map(|v| i16::try_from(i32::from(v) * i32::from(self.volume) / 39).unwrap_or_default())
    }
}

impl Board {
    pub(super) fn write_io(&mut self, data: u16, mask: u16) {
        let [upper, lower] = mask.to_be_bytes();
        if upper != 0 {
            self.eeprom.drive(
                self.tick(),
                data & 0x4000 != 0,
                data & 0x2000 != 0,
                data & 0x1000 != 0,
            );
        }
        if lower == 0 {
            return;
        }
        let edge = self.tick().div_ceil(crate::DOT_TICKS);
        let output = &mut self.regs.outputs;
        let low = data.to_le_bytes()[0];
        let rising = low & !output.latch;
        for (i, counter) in output.counters.iter_mut().enumerate() {
            *counter = counter.wrapping_add(u32::from(rising & (1 << i) != 0));
        }
        let held = output.sound_reset();
        output.latch = low;
        let reset = &mut self.regs.reset;
        if held != output.sound_reset() {
            if held {
                reset.level = 0;
                reset.released = Some(edge);
            } else {
                *reset = AsyncIn {
                    level: 1,
                    edge_id: reset.edge_id.wrapping_add(1),
                    since: edge,
                    released: None,
                };
            }
        }
    }
}
