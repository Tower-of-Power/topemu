// SPDX-License-Identifier: MPL-2.0
//! Standard controller (`doc-verified` \[1]; the button bits, which the page
//! gives as a picture, follow the field order
//! of \[3], first field in the most significant bit; `RESET` is quirk 9).

use top_state::pod_struct;

use crate::PAK_BLOCK_BYTES;
use crate::check::{NO_PAK_CRC, address_valid, data_crc};
use crate::command::{Command, controller_status, identifier};
use crate::frame::Reply;

/// Button bits of the first two bytes of the controller state, as one
/// big-endian 16-bit value.
pub mod button {
    pub const A: u16 = 1 << 15;
    pub const B: u16 = 1 << 14;
    pub const Z: u16 = 1 << 13;
    pub const START: u16 = 1 << 12;
    pub const D_UP: u16 = 1 << 11;
    pub const D_DOWN: u16 = 1 << 10;
    pub const D_LEFT: u16 = 1 << 9;
    pub const D_RIGHT: u16 = 1 << 8;
    /// Set by the controller when L, R and Start are held together; the
    /// stick origin is then reset and Start reads released.
    pub const RESET: u16 = 1 << 7;
    pub const L: u16 = 1 << 5;
    pub const R: u16 = 1 << 4;
    pub const C_UP: u16 = 1 << 3;
    pub const C_DOWN: u16 = 1 << 2;
    pub const C_LEFT: u16 = 1 << 1;
    pub const C_RIGHT: u16 = 1 << 0;
}

/// The buttons of the recentre combination.
const RECENTRE: u16 = button::L | button::R | button::START;

/// State of a standard controller. The stick axes are two's-complement
/// bytes; a real stick reaches roughly two thirds of the 8-bit range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Controller {
    pub buttons: u16,
    pub stick_x: u8,
    pub stick_y: u8,
    /// Position that the controller reports as the centre.
    pub origin: [u8; 2],
    /// A pak is in the connector.
    pub pak_present: bool,
    /// The pak was inserted and no info command has announced it yet.
    pub pak_new: bool,
    /// The last pak command had a wrong address check.
    pub check_error: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Self::blank()
    }
}

impl Controller {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            buttons: 0,
            stick_x: 0,
            stick_y: 0,
            origin: [0; 2],
            pak_present: false,
            pak_new: false,
            check_error: false,
        }
    }
}

impl Controller {
    /// The four bytes answered to the controller-state command. The
    /// recentre combination takes effect here (quirk 9 of the crate header).
    pub fn state(&mut self) -> [u8; 4] {
        let mut buttons = self.buttons & !button::RESET;
        if buttons & RECENTRE == RECENTRE {
            buttons = (buttons & !button::START) | button::RESET;
            self.recentre();
        }
        [
            (buttons >> 8) as u8,
            buttons as u8,
            self.stick_x.wrapping_sub(self.origin[0]),
            self.stick_y.wrapping_sub(self.origin[1]),
        ]
    }

    /// Makes the present stick position the centre: the reset command, the
    /// reset signal and the combination do this.
    pub const fn recentre(&mut self) {
        self.origin = [self.stick_x, self.stick_y];
    }

    /// A pak goes into the connector, or out of it.
    pub const fn set_pak(&mut self, present: bool) {
        self.pak_present = present;
        self.pak_new = present;
    }

    /// The third byte of the info answer; reading it announces a new pak.
    fn status(&mut self) -> u8 {
        let mut status = match (self.pak_present, self.pak_new) {
            (false, _) => controller_status::NO_PAK,
            (true, true) => controller_status::PAK_INSERTED,
            (true, false) => controller_status::PAK,
        };
        self.pak_new = false;
        if self.check_error {
            status |= controller_status::CHECK_ERROR;
        }
        status
    }

    /// Answers a command: writes the answer to `reply` and returns its
    /// length, or `None` for a command that a controller does not know.
    /// `pak` is asked only while a pak is present and announced.
    pub fn answer(&mut self, sent: &[u8], reply: &mut Reply, pak: &mut impl Pak) -> Option<usize> {
        let command = Command::decode(*sent.first()?)?;
        if sent.len() != command.sent() {
            return None;
        }
        match command {
            Command::Info | Command::Reset => {
                if command == Command::Reset {
                    self.recentre();
                }
                let [high, low] = identifier::CONTROLLER.to_be_bytes();
                reply[..3].copy_from_slice(&[high, low, self.status()]);
            }
            Command::ControllerState => reply[..4].copy_from_slice(&self.state()),
            Command::ReadPak => {
                let (data, crc) = reply.split_at_mut(PAK_BLOCK_BYTES);
                if let Some(address) = self.pak_address(sent) {
                    pak.read(address, data);
                    crc[0] = data_crc(data);
                } else {
                    data.fill(0);
                    crc[0] = NO_PAK_CRC;
                }
            }
            Command::WritePak => {
                let data = &sent[3..];
                reply[0] = data_crc(data);
                if let Some(address) = self.pak_address(sent) {
                    pak.write(address, data);
                } else {
                    reply[0] = !reply[0];
                }
            }
            Command::ReadEeprom
            | Command::WriteEeprom
            | Command::ClockInfo
            | Command::ReadClock
            | Command::WriteClock
            | Command::ReadKeyboard => return None,
        }
        Some(command.received())
    }

    /// The block address of a pak command, when its check is right and the
    /// pak may answer.
    fn pak_address(&mut self, sent: &[u8]) -> Option<u16> {
        let word = u16::from_be_bytes([sent[1], sent[2]]);
        self.check_error = !address_valid(word);
        (!self.check_error && self.pak_present && !self.pak_new).then_some(word & 0xffe0)
    }
}

/// An accessory in the controller's connector. Addresses are multiples of
/// 32, and the slices have [`PAK_BLOCK_BYTES`] bytes.
pub trait Pak {
    fn read(&mut self, address: u16, data: &mut [u8]);
    fn write(&mut self, address: u16, data: &[u8]);
}

/// A connector without a pak.
impl Pak for () {
    fn read(&mut self, _address: u16, _data: &mut [u8]) {}
    fn write(&mut self, _address: u16, _data: &[u8]) {}
}

pod_struct!(Controller {
    1 => buttons: u16, 2 => stick_x: u8, 3 => stick_y: u8, 4 => origin: [u8; 2],
    5 => pak_present: bool, 6 => pak_new: bool, 7 => check_error: bool,
});
