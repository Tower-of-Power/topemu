// SPDX-License-Identifier: MPL-2.0
//! The part of a device that every device has: register 3.

use top_state::pod_struct;

use crate::Data;

/// Register 3: the unused exceptional event bit reads as one.
const NO_EXCEPTION: u16 = 0x4000;
/// Register 3: service requests allowed.
const SERVICE_ENABLE: u16 = 0x2000;

/// Address, handler ID and collision state of one device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Link {
    /// Present address.
    pub address: u8,
    /// Present handler ID.
    pub handler: u8,
    /// Address and handler ID after a reset.
    pub default: [u8; 2],
    /// The device may ask for service.
    pub service_enabled: bool,
    /// The last answer ended in a collision (quirk 3).
    pub collided: bool,
    /// State of the number generator (quirk 4), never zero.
    pub random: u16,
}

pod_struct!(Link {
    1 => address: u8 => 0..16,
    2 => handler: u8,
    3 => default: [u8; 2],
    4 => service_enabled: bool,
    5 => collided: bool,
    6 => random: u16,
});

impl Link {
    /// A device after power-on. `seed` must differ between the devices that
    /// can meet on one bus (quirk 4).
    #[must_use]
    pub const fn new(address: u8, handler: u8, seed: u16) -> Self {
        Self {
            address: address & 0x0F,
            handler,
            default: [address & 0x0F, handler],
            service_enabled: true,
            collided: false,
            random: if seed == 0 { 0xACE1 } else { seed },
        }
    }

    /// Back to the default address and handler ID (quirk 7). The number
    /// generator goes on, so that a repeated start-up can end differently.
    pub const fn reset(&mut self) {
        *self = Self::new(self.default[0], self.default[1], self.random);
    }

    /// The answer to a Talk to register 3.
    #[must_use]
    pub const fn identity(&self) -> Data {
        let service = if self.service_enabled {
            SERVICE_ENABLE
        } else {
            0
        };
        Data::word(NO_EXCEPTION | service | (self.random & 0x0F) << 8 | self.handler as u16)
    }

    /// The next random number: a 16-bit shift register with taps at 16, 14,
    /// 13 and 11, four steps for four new bits.
    pub(crate) const fn stir(&mut self) {
        let mut step = 0;
        while step < 4 {
            let odd = self.random & 1 != 0;
            self.random >>= 1;
            if odd {
                self.random ^= 0xB400;
            }
            step += 1;
        }
    }
}
