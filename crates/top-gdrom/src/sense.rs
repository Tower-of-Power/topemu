// SPDX-License-Identifier: MPL-2.0
//! Sense keys and codes: why a packet command failed.
//!
//! The key goes to the high half of the error register; key, code and
//! qualifier are in the request error reply. Official \[2] of the crate
//! header, table 3.2 and appendix I.

use top_state::pod_struct;

/// The error of one packet command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sense {
    /// Sense key, 0..=15.
    pub key: u8,
    /// Additional sense code.
    pub code: u8,
    /// Additional sense code qualifier.
    pub qualifier: u8,
}

impl Sense {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            key: 0,
            code: 0,
            qualifier: 0,
        }
    }
}

impl Default for Sense {
    fn default() -> Self {
        Self::blank()
    }
}

pod_struct!(Sense { 1 => key: u8 => 0..16, 2 => code: u8, 3 => qualifier: u8 });

impl Sense {
    /// No error.
    pub const NONE: Self = Self::new(0, 0x00, 0);
    /// The drive is still getting ready.
    pub const BUSY: Self = Self::new(2, 0x04, 1);
    /// No disc.
    pub const NO_DISC: Self = Self::new(2, 0x3A, 0);
    /// The track could not be located.
    pub const NOT_LOCATED: Self = Self::new(3, 0x02, 0);
    /// Unsupported command.
    pub const UNSUPPORTED: Self = Self::new(5, 0x20, 0);
    /// Invalid address.
    pub const INVALID_ADDRESS: Self = Self::new(5, 0x21, 0);
    /// A command field is invalid.
    pub const INVALID_FIELD: Self = Self::new(5, 0x24, 0);
    /// A parameter is invalid.
    pub const INVALID_PARAMETER: Self = Self::new(5, 0x26, 0);
    /// The command does not apply to this disc.
    pub const WRONG_MEDIA: Self = Self::new(5, 0x2C, 1);
    /// The sector is not of the expected type.
    pub const WRONG_MODE: Self = Self::new(5, 0x64, 0);
    /// The lid was closed, or a disc was in the drive at power on.
    pub const LID_CLOSED: Self = Self::new(6, 0x28, 0);
    /// Soft reset, or no disc in the drive at power on.
    pub const WAS_RESET: Self = Self::new(6, 0x29, 0);

    const fn new(key: u8, code: u8, qualifier: u8) -> Self {
        Self {
            key,
            code,
            qualifier,
        }
    }
}
