// SPDX-License-Identifier: MPL-2.0
//! Paks for the connector of the controller (`doc-verified` \[5]\[6]).
//!
//! ```text
//! Address           Controller Pak     Rumble Pak
//! 0x0000 to 0x7FFF  memory             nothing
//! 0x8000 to 0xBFFF  reads 0            0x80 when unlocked; write 0x80 to unlock
//! 0xC000 to 0xFFFF  reads 0            motor: odd is on, even is off
//! ```
//!
//! The Controller Pak is the one of the console's maker, with 32 KiB. Paks of
//! other makers with more banks, or without address line 15, are not here.
//!
//! The pages give one value for a whole range, and a pak command always moves
//! 32 bytes. The last byte of a write counts here, because the others come
//! before it (`derived`; the pages do not name the byte). The pages do not say
//! whether a locked Rumble Pak drives its motor, and do not define its lower
//! half; here the motor runs and the lower half reads 0 (`choice`).

use top_state::pod_struct;

use crate::controller::Pak;

/// Value that unlocks a Rumble Pak and that an unlocked one reads.
const UNLOCK: u8 = 0x80;

/// A pak with a motor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RumblePak {
    pub unlocked: bool,
    /// The motor runs.
    pub motor: bool,
}

impl Default for RumblePak {
    fn default() -> Self {
        Self::blank()
    }
}

impl RumblePak {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            unlocked: false,
            motor: false,
        }
    }
}

pod_struct!(RumblePak { 1 => unlocked: bool, 2 => motor: bool });

impl Pak for RumblePak {
    fn read(&mut self, address: u16, data: &mut [u8]) {
        data.fill(match address {
            0x8000..=0xbfff if self.unlocked => UNLOCK,
            0..=0xbfff => 0,
            0xc000.. => u8::from(self.motor),
        });
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        let Some(&value) = data.last() else {
            return;
        };
        match address {
            0..=0x7fff => {}
            0x8000..=0xbfff => self.unlocked = value == UNLOCK,
            0xc000.. => self.motor = value & 1 != 0,
        }
    }
}

/// What is in the connector of a controller, as the machine plugs it in.
#[derive(Debug, Default)]
pub enum Connector<'a> {
    #[default]
    Empty,
    /// The memory of a Controller Pak, [`crate::CONTROLLER_PAK_BYTES`] long. The pak
    /// owns it, not the console.
    Memory(&'a mut [u8]),
    Rumble(&'a mut RumblePak),
}

impl Pak for Connector<'_> {
    fn read(&mut self, address: u16, data: &mut [u8]) {
        match self {
            Self::Empty => data.fill(0),
            Self::Memory(memory) => {
                let start = usize::from(address);
                match memory.get(start..start + data.len()) {
                    Some(bytes) => data.copy_from_slice(bytes),
                    None => data.fill(0),
                }
            }
            Self::Rumble(pak) => pak.read(address, data),
        }
    }

    fn write(&mut self, address: u16, data: &[u8]) {
        match self {
            Self::Empty => {}
            Self::Memory(memory) => {
                let start = usize::from(address);
                if let Some(bytes) = memory.get_mut(start..start + data.len()) {
                    bytes.copy_from_slice(data);
                }
            }
            Self::Rumble(pak) => pak.write(address, data),
        }
    }
}
