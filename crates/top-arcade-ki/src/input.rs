// SPDX-License-Identifier: MPL-2.0
//! Active-high cabinet contacts to the active-low `U96` ports (crate note 4).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Player(pub u16);

impl Player {
    pub const UP: u16 = 0x001;
    pub const DOWN: u16 = 0x002;
    pub const LEFT: u16 = 0x004;
    pub const RIGHT: u16 = 0x008;
    pub const QUICK_PUNCH: u16 = 0x010;
    pub const MEDIUM_PUNCH: u16 = 0x020;
    pub const FIERCE_PUNCH: u16 = 0x040;
    pub const QUICK_KICK: u16 = 0x080;
    pub const MEDIUM_KICK: u16 = 0x100;
    pub const FIERCE_KICK: u16 = 0x200;
    pub const START: u16 = 0x400;

    fn contacts(self) -> u16 {
        ((self.0 & 0x3f0) >> 4) | ((self.0 & 0x0f) << 6) | (self.0 & Self::START)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inputs {
    pub players: [Player; 2],
    /// Bits 0 through 7 match the arcade cabinet switch bank.
    pub switches: u16,
    /// Raw switch levels, OFF reads high.
    pub dips: [u8; 2],
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            players: [Player::default(); 2],
            switches: 0,
            dips: [0xff; 2],
        }
    }
}

impl Inputs {
    pub const COIN1: u16 = 0x001;
    pub const COIN2: u16 = 0x002;
    pub const COIN3: u16 = 0x004;
    pub const COIN4: u16 = 0x008;
    pub const SERVICE: u16 = 0x010;
    pub const TEST: u16 = 0x040;
    pub const TILT: u16 = 0x080;
    pub const BILL: u16 = 0x100;
    pub const DOOR_OPEN: u16 = 0x200;
    pub const VOLUME_UP: u16 = 0x400;
    pub const VOLUME_DOWN: u16 = 0x800;

    fn line(self, switch: u16, bit: u8) -> u16 {
        u16::from(self.switches & switch != 0) << bit
    }

    fn door(self, switch: u16, bit: u8) -> u16 {
        if self.switches & Self::DOOR_OPEN == 0 {
            0
        } else {
            self.line(switch, bit)
        }
    }

    pub(crate) fn player(self, second: bool) -> u16 {
        let extra = if second {
            self.line(Self::COIN2, 11)
                | self.line(Self::TILT, 12)
                | self.door(Self::SERVICE, 13)
                | self.line(Self::BILL, 14)
        } else {
            self.line(Self::COIN1, 11)
                | self.door(Self::TEST, 12)
                | self.line(Self::COIN3, 13)
                | self.line(Self::COIN4, 14)
        };
        !(self.players[usize::from(second)].contacts() | extra | self.line(Self::DOOR_OPEN, 15))
    }

    pub(crate) fn volume(self, ready: bool) -> u16 {
        !(self.door(Self::VOLUME_UP, 2)
            | self.door(Self::VOLUME_DOWN, 3)
            | (u16::from(!ready) << 1))
    }
}
