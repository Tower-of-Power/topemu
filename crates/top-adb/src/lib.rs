// SPDX-License-Identifier: MPL-2.0
//! Apple Desktop Bus (ADB): commands, addresses, collisions and service
//! requests.
//!
//! # Used in
//!
//! A library part that knows no machine. The host side (a transceiver or a
//! microcontroller) calls [`transact`] with the devices on its cable; a
//! keyboard, a mouse or a controller implements [`Device`].
//!
//! # Overview
//!
//! One open-collector wire joins the host and up to fifteen addresses. Only
//! the host starts a transaction. It sends one command byte; for a Talk one
//! device answers with two to eight bytes, for a Listen the host sends them.
//! A device that has something to say pulls the wire low for longer during
//! the stop bit of a command meant for another. (Official \[1], \[2].)
//!
//! # Command byte
//!
//! ```text
//! 7-4 device address   3-2 command   1-0 register
//!
//! xxxx 0000  SendReset  every device goes to its default address
//! aaaa 0001  Flush      drop pending data
//! aaaa 10rr  Listen     host to device
//! aaaa 11rr  Talk       device to host
//! ```
//!
//! The other values are reserved. (Reference \[3]; \[2] has the same
//! fields.)
//!
//! # Register 3
//!
//! ```text
//! 15 zero   14 exceptional event, 1 if unused   13 service request enable
//! 12 zero   11-8 address (random in a Talk)     7-0 handler ID
//! ```
//!
//! (Secondary \[4], which cites Apple's hardware guide.) A Listen to it acts
//! on the low byte (official \[2]):
//!
//! ```text
//! $00  take the address and the service request enable
//! $FD  take the address if the activator is pressed and there was no collision
//! $FE  take the address if there was no collision
//! $FF  self-test
//! else take the handler ID if the device knows it
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. A device answers a Talk to register 0 only when it has new data; the
//!    host sees a time-out otherwise. (Official \[1].)
//! 2. Several devices can share an address. All of them answer, and one that
//!    lets the wire go high while another holds it low stops sending. A zero
//!    bit holds the wire low for longer, so the answer that is smaller when
//!    compared from the first bit on arrives whole. (Official \[1] for the
//!    rule; the order follows from the bit cells in \[2].) Equal answers
//!    collide without anybody noticing. (Official \[1].)
//! 3. A device that lost a collision keeps its data, and it ignores the
//!    Listen forms `$FD` and `$FE` until it has sent a whole answer. The
//!    host uses this to give devices of one kind different addresses.
//!    (Official \[1], \[2].)
//! 4. A Talk to register 3 returns a random number in place of the address,
//!    which makes quirk 3 work for equal devices. (Official \[1].) Here the
//!    number comes from a generator in the state of the device, and its
//!    owner gives each device its own seed: equal seeds never separate.
//! 5. A device that waits for service asks for it in every transaction with
//!    another address, unless register 3 forbids it. (Official \[1], \[2].)
//! 6. A device that is asked for a handler ID it does not know keeps its own
//!    and reports that. (Official \[1].)
//! 7. `SendReset` goes to all devices at once, whatever address it names, and
//!    restores the default address and handler ID. (Official \[1].)
//!
//! # Timing
//!
//! [`Outcome::duration_us`] adds up the nominal times (official \[2],
//! secondary \[4]): attention 800 µs, sync 65 µs, 100 µs per bit, a stop bit
//! of 65 µs that a service request stretches to 300 µs, and 200 µs before the
//! data. A Talk without an answer ends after the longest wait allowed,
//! 260 µs. A real host may be a few percent off.
//!
//! # Known unknowns
//!
//! - `U-5029`: what happens when two devices answer with a different number
//!   of bytes, and whether every device uses a random number (quirk 4).
//!
//! # References
//!
//! - \[1] Apple, Technical Note HW01, *ADB: The Untold Story: Space Aliens
//!   Ate My Mouse*: "The ADB Hardware", "The ADB Protocol".
//! - \[2] Microchip, application note AN591, *Apple Desktop Bus (ADB)*, 1997:
//!   pages 2 to 7 and the register 3 constants and handling in the listing.
//! - \[3] MAME, `src/mame/apple/macadb.cpp`, `adb_talk`.
//! - \[4] S. Lopaciuk, *Apple ADB protocol*, 2021, tables for register 3 and
//!   for the times, citing *Guide to the Macintosh Family Hardware*.
//!
//! Research provenance: the two application notes; \[3] was read for the
//! command values only.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
mod tests;

mod bus;
mod keyboard;
mod link;
mod mouse;

pub use bus::{Device, Outcome, transact};
pub use keyboard::Keyboard;
pub use link::Link;
pub use mouse::Mouse;

use top_state::pod_struct;

/// Default address of keyboards.
pub const ADDRESS_KEYBOARD: u8 = 2;
/// Default address of relative pointing devices.
pub const ADDRESS_MOUSE: u8 = 3;
/// Default address of absolute pointing devices.
pub const ADDRESS_TABLET: u8 = 4;

/// The register that identifies a device.
pub const REGISTER_IDENTITY: u8 = 3;

/// One command from the host. Addresses are 0 to 15, registers 0 to 3.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    /// Every device returns to its default state.
    SendReset,
    /// The device drops pending data.
    Flush {
        /// Device address.
        address: u8,
    },
    /// The host sends data to a register.
    Listen {
        /// Device address.
        address: u8,
        /// Register.
        register: u8,
    },
    /// The device sends the data of a register.
    Talk {
        /// Device address.
        address: u8,
        /// Register.
        register: u8,
    },
    /// A value without a meaning; devices ignore it.
    Reserved,
}

impl Command {
    /// Decodes a command byte.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Self {
        let address = byte >> 4;
        let register = byte & 3;
        match byte & 0x0F {
            0x0 => Self::SendReset,
            0x1 => Self::Flush { address },
            0x8..=0xB => Self::Listen { address, register },
            0xC..=0xF => Self::Talk { address, register },
            _ => Self::Reserved,
        }
    }

    /// The address the command names, if it names one device.
    #[must_use]
    pub const fn address(self) -> Option<u8> {
        match self {
            Self::Flush { address } | Self::Listen { address, .. } | Self::Talk { address, .. } => {
                Some(address)
            }
            Self::SendReset | Self::Reserved => None,
        }
    }
}

/// The data part of a transaction: two to eight bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Data {
    bytes: [u8; 8],
    length: u8,
}

pod_struct!(Data {
    1 => bytes: [u8; 8],
    2 => length: u8 => 2..9,
});

impl Data {
    /// Data of `bytes`, or nothing when the bus does not allow the length.
    #[must_use]
    pub fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 2 {
            return None;
        }
        let mut data = Self {
            bytes: [0; 8],
            length: u8::try_from(bytes.len()).ok()?,
        };
        data.bytes.get_mut(..bytes.len())?.copy_from_slice(bytes);
        Some(data)
    }

    /// Data of one 16-bit register, high byte first.
    #[must_use]
    pub const fn word(value: u16) -> Self {
        let [high, low] = value.to_be_bytes();
        Self {
            bytes: [high, low, 0, 0, 0, 0, 0, 0],
            length: 2,
        }
    }

    /// The bytes, in the order in which they cross the bus.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..usize::from(self.length)]
    }

    /// The first two bytes as a 16-bit register.
    #[must_use]
    pub const fn first_word(&self) -> u16 {
        u16::from_be_bytes([self.bytes[0], self.bytes[1]])
    }
}
