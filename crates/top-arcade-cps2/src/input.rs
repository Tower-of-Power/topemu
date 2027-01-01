// SPDX-License-Identifier: MPL-2.0
//! JAMMA and expansion contacts, docs/research/cps2/README.md:161-188,
//! 206-218. Digital wiring is cross-checked. Two-player cabinets with two
//! or three buttons leave the higher action contacts open on both primary
//! bytes (single-source, MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//! src/mame/capcom/cps2.cpp:1636-1654,1676-1682). Volume stepping and linear
//! gain follow the single-source model (U-5661).
//!
//! The panels of single games are single-source: the same file, lines
//! 1147-1194 (control selector and lockout polarity), 1258-1268 (count
//! selector) and 1606-1620, 1656-1663, 1686-1692, 1703-1800 (contacts).
//! No rotary encoder is connected. `OneButtonPaddle` therefore reads two
//! counts at rest while its selector asks for them. The spinner cabinets
//! use `ThreeButton`, where the open contact at 804010 bit 4 tells the
//! program that there is no spinner (U-5670).

use crate::Board;
use top_bus::AsyncIn;
use top_state::Pod;

/// The value of a panel is part of the board state. Add new ones at the end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Panel {
    Jamma = 1,
    SixButton,
    ThreePlayer,
    FourPlayer,
    TwoButton,
    ThreeButton,
    OneButton,
    /// One button, on a cabinet whose coin lockouts work the other way.
    OneButtonReversedLock,
    /// One button and a stick, with a paddle in place of the stick when
    /// the second meter output is low.
    OneButtonPaddle,
    FourPlayerTwoButton,
    SoloTwoButton,
    /// One player with two coin slots.
    SoloThreeButton,
    /// The kick harness with only its first button, which is action 4.
    FourButtonHarness,
    /// Four buttons per player on the contacts of the stick. There is no
    /// stick.
    FourSwitch,
    /// The six-button panel next to a ticket dispenser that is not empty.
    SixButtonTicket,
}

impl Panel {
    fn players(self) -> usize {
        match self {
            Self::SoloTwoButton | Self::SoloThreeButton => 1,
            Self::ThreePlayer => 3,
            Self::FourPlayer | Self::FourPlayerTwoButton => 4,
            _ => 2,
        }
    }

    fn coin_slots(self) -> usize {
        match self {
            Self::SoloThreeButton => 2,
            _ => self.players(),
        }
    }

    fn actions(self) -> u8 {
        match self {
            Self::OneButton | Self::OneButtonReversedLock | Self::OneButtonPaddle => 1,
            Self::TwoButton | Self::FourPlayerTwoButton | Self::SoloTwoButton => 3,
            Self::ThreeButton | Self::ThreePlayer | Self::SoloThreeButton => 7,
            Self::Jamma | Self::FourPlayer | Self::FourButtonHarness | Self::FourSwitch => 15,
            Self::SixButton | Self::SixButtonTicket => 63,
        }
    }

    fn directions(self) -> u8 {
        match self {
            Self::FourSwitch => 0,
            _ => 15,
        }
    }

    /// Actions 4 to 6 leave the primary bytes for the kick harness.
    fn kick_harness(self) -> bool {
        matches!(
            self,
            Self::SixButton | Self::SixButtonTicket | Self::FourButtonHarness
        )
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
        for (i, pad) in self.pads.iter_mut().enumerate() {
            let coin = pad.coin && i < panel.coin_slots();
            if i >= panel.players() {
                *pad = Pad::IDLE;
            }
            pad.directions &= panel.directions();
            pad.actions &= panel.actions();
            pad.coin = coin;
        }
        self
    }

    pub(super) fn players(self, panel: Panel, auxiliary: bool) -> u16 {
        let mask = if panel.kick_harness() {
            if auxiliary {
                let first = self.pads[0].actions >> 3;
                let second = (self.pads[1].actions >> 3) & 3;
                let supply = u16::from(panel == Panel::SixButtonTicket) << 13;
                return !(u16::from(first | second << 4) | supply);
            }
            7
        } else {
            15
        };
        let start = if auxiliary { 2 } else { 0 };
        !u16::from_le_bytes([start, start + 1].map(|i| {
            let pad = self.pads[i];
            if panel == Panel::FourSwitch {
                pad.actions.reverse_bits() >> 4
            } else {
                pad.directions | (pad.actions & mask) << 4
            }
        }))
    }

    pub(super) fn system(self, panel: Panel, data_out: bool) -> u16 {
        let mut contacts =
            u16::from(!data_out) | u16::from(self.test) << 1 | u16::from(self.service) << 2;
        for (index, pad) in self.pads.iter().enumerate() {
            contacts |= u16::from(pad.start) << (8 + index);
            contacts |= u16::from(pad.coin) << (12 + index);
        }
        if panel.kick_harness() {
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
    pub fn locked(self, panel: Panel) -> [bool; 4] {
        let open = panel != Panel::OneButtonReversedLock;
        [0x10, 0x20, 0x40, 0x80].map(|bit| (self.latch & bit != 0) != open)
    }

    /// Whether 804000 shows the rotary counts in place of the switches.
    pub(super) fn counts_selected(self, panel: Panel) -> bool {
        panel == Panel::OneButtonPaddle && self.latch & 2 == 0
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
        // The second meter output is the control selector of this panel.
        let meters = match self.config.panel {
            Panel::OneButtonPaddle => 1,
            _ => 3,
        };
        let output = &mut self.regs.outputs;
        let low = data.to_le_bytes()[0];
        let rising = low & !output.latch & meters;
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
