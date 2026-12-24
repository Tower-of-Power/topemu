// SPDX-License-Identifier: MPL-2.0
//! Mouse (`doc-verified` \[1]).

use top_state::pod_struct;

use crate::command::{Command, identifier};
use crate::controller::button;
use crate::frame::Reply;

/// A mouse. The two counters collect movement until the console reads them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mouse {
    /// The two buttons, on the bits of [`button::A`] and [`button::B`].
    pub buttons: u16,
    /// Movement since the last answer, right and up positive.
    pub moved: [i32; 2],
}

impl Default for Mouse {
    fn default() -> Self {
        Self::blank()
    }
}

impl Mouse {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            buttons: 0,
            moved: [0; 2],
        }
    }
}

impl Mouse {
    /// Answers a command: writes the answer to `reply` and returns its
    /// length, or `None` for a command that the mouse does not know.
    ///
    /// The state has the layout of the standard controller, with the
    /// movement in place of the stick. The page does not say what happens to
    /// movement beyond a signed byte: the answer is limited to the byte and
    /// the rest is dropped (`derived`). The third byte of the info answer is
    /// not documented either and is zero here.
    pub fn answer(&mut self, sent: &[u8], reply: &mut Reply) -> Option<usize> {
        let command = Command::decode(*sent.first()?)?;
        if sent.len() != command.sent() {
            return None;
        }
        match command {
            Command::Info | Command::Reset => {
                let [high, low] = identifier::MOUSE.to_be_bytes();
                reply[..3].copy_from_slice(&[high, low, 0]);
            }
            Command::ControllerState => {
                let [high, low] = (self.buttons & (button::A | button::B)).to_be_bytes();
                let [x, y] = self
                    .moved
                    .map(|axis| axis.clamp(-128, 127).to_le_bytes()[0]);
                reply[..4].copy_from_slice(&[high, low, x, y]);
                self.moved = [0; 2];
            }
            Command::ReadPak
            | Command::WritePak
            | Command::ReadEeprom
            | Command::WriteEeprom
            | Command::ClockInfo
            | Command::ReadClock
            | Command::WriteClock
            | Command::ReadKeyboard => return None,
        }
        Some(command.received())
    }
}

pod_struct!(Mouse { 1 => buttons: u16, 2 => moved: [i32; 2] });
