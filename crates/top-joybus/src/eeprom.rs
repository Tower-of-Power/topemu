// SPDX-License-Identifier: MPL-2.0
//! Cartridge EEPROM of 4 or 16 kbit (`doc-verified` \[1]).

use top_state::pod_struct;

use crate::command::{Command, EEPROM_BUSY, identifier};
use crate::frame::Reply;
use crate::{EEPROM_4K_BYTES, EEPROM_BLOCK_BYTES};

/// The interface of the chip. The cartridge owns the bytes, whose number
/// selects the size of the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Eeprom {
    /// A block is being stored. The caller clears it at most 6 milliseconds
    /// after a write was accepted.
    pub busy: bool,
}

impl Default for Eeprom {
    fn default() -> Self {
        Self::blank()
    }
}

impl Eeprom {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self { busy: false }
    }
}

impl Eeprom {
    /// Answers a command: writes the answer to `reply` and returns its
    /// length, or `None` for a command that the chip does not know.
    ///
    /// A write during another one is refused with the busy status. The page
    /// does not say what a read then returns; the new data is returned here.
    pub fn answer(&mut self, sent: &[u8], reply: &mut Reply, data: &mut [u8]) -> Option<usize> {
        let command = Command::decode(*sent.first()?)?;
        if sent.len() != command.sent() {
            return None;
        }
        let small = data.len() <= EEPROM_4K_BYTES;
        let status = if self.busy { EEPROM_BUSY } else { 0 };
        let block = |number: u8| {
            // The small chip ignores the upper two bits (quirk 8).
            let number = usize::from(if small { number & 0x3f } else { number });
            number * EEPROM_BLOCK_BYTES..(number + 1) * EEPROM_BLOCK_BYTES
        };
        match command {
            Command::Info | Command::Reset => {
                let id = if small {
                    identifier::EEPROM_4K
                } else {
                    identifier::EEPROM_16K
                };
                let [high, low] = id.to_be_bytes();
                reply[..3].copy_from_slice(&[high, low, status]);
            }
            Command::ReadEeprom => {
                reply[..EEPROM_BLOCK_BYTES].copy_from_slice(data.get(block(sent[1]))?);
            }
            Command::WriteEeprom => {
                reply[0] = status;
                if !self.busy {
                    data.get_mut(block(sent[1]))?.copy_from_slice(&sent[2..]);
                    self.busy = true;
                }
            }
            Command::ControllerState
            | Command::ReadPak
            | Command::WritePak
            | Command::ClockInfo
            | Command::ReadClock
            | Command::WriteClock
            | Command::ReadKeyboard => return None,
        }
        Some(command.received())
    }
}

pod_struct!(Eeprom { 1 => busy: bool });
