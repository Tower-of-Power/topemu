// SPDX-License-Identifier: MPL-2.0
//! Integral stick and console switches. Each nibble holds one row of contacts.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Button {
    A = 0x01,
    StartB = 0x02,
    Pause = 0x04,
    Up = 0x10,
    Down = 0x20,
    Left = 0x40,
    Right = 0x80,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Inputs(pub(crate) u8);

impl Inputs {
    /// Closed contacts, in the bit positions of [`Button`].
    #[must_use]
    pub const fn contacts(self) -> u8 {
        self.0
    }

    pub fn set_button(&mut self, button: Button, pressed: bool) {
        if pressed {
            self.0 |= button as u8;
        } else {
            self.0 &= !(button as u8);
        }
    }

    /// Read one physical contact independently of the row driven by the MCU.
    #[must_use]
    pub const fn pressed(self, button: Button) -> bool {
        self.0 & button as u8 != 0
    }

    /// P21..24 have pull-ups. P20 retains the low mode strap.
    #[must_use]
    pub fn returns(self, p1: u8) -> u8 {
        let mut closed = 0;
        if p1 & 1 == 0 {
            closed |= self.0 & 7;
        }
        if p1 & 2 == 0 {
            closed |= self.0 >> 4;
        }
        (!closed & 15) << 1
    }
}
