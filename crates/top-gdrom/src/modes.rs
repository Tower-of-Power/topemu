// SPDX-License-Identifier: MPL-2.0
//! The mode block of the request mode and set mode packets, and the
//! identification of the drive.
//!
//! | Byte | Content | Default |
//! |---|---|---|
//! | 2 | Read speed, 0 maximum to 7 | 0 |
//! | 4..5 | Seconds from pause to standby, 0 never | 180 |
//! | 6 | Bit 5 read continuous, 4 ECC, 3 read retry, 0 form 2 retry | `19` |
//! | 9 | Read retry times | 8 |
//! | 10..17 | Drive information, ASCII, read only | from the owner |
//! | 18..25 | System version, ASCII, read only | from the owner |
//! | 26..31 | System date, ASCII, read only | from the owner |
//!
//! Official \[2] §8.2 of the crate header. The images of this project have
//! no read errors, so bytes 6 and 9 are kept and change nothing. The speed
//! is for the owner, who times the reads.

use top_state::pod_struct;

use crate::IDENTIFY_LEN;
use crate::sense::Sense;

/// Length of the mode block.
pub const MODE_LEN: usize = 32;

const SPEED: usize = 2;
const STANDBY: usize = 4;
const FLAGS: usize = 6;
const FLAGS_USED: u8 = 0x39;
const RETRIES: usize = 9;
const MAX_SPEED: u8 = 7;

/// The texts a drive identifies itself with. The document gives their
/// places and no values, so the owner supplies them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identity {
    /// The reply of the identify device command.
    pub device: [u8; IDENTIFY_LEN],
    /// Drive information of the mode block.
    pub drive: [u8; 8],
    /// System version of the mode block.
    pub version: [u8; 8],
    /// System date of the mode block.
    pub date: [u8; 6],
}

impl Identity {
    /// Zero numbers and blank texts.
    pub const BLANK: Self = {
        let mut device = [0; IDENTIFY_LEN];
        let mut at = 16;
        while at < 64 {
            device[at] = b' ';
            at += 1;
        }
        Self {
            device,
            drive: [b' '; 8],
            version: [b' '; 8],
            date: [b' '; 6],
        }
    };

    /// The mode block of a retail drive, as \[4] of the crate header has it.
    /// Quirk 18 needs the version. The identify device reply is blank
    /// (U-5262).
    pub const RETAIL: Self = Self {
        drive: *b"SE      ",
        version: *b"Rev 6.43",
        date: *b"990408",
        ..Self::BLANK
    };
}

/// The settings of the mode block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Mode {
    speed: u8,
    standby: u16,
    flags: u8,
    retries: u8,
}

pod_struct!(Mode {
    1 => speed: u8 => 0..8, 2 => standby: u16, 3 => flags: u8, 4 => retries: u8,
});

impl Mode {
    pub const DEFAULT: Self = Self {
        speed: 0,
        standby: 180,
        flags: 0x19,
        retries: 8,
    };

    pub const fn speed(self) -> u8 {
        self.speed
    }

    pub const fn standby(self) -> u16 {
        self.standby
    }

    /// The whole mode block.
    pub fn block(self, identity: &Identity) -> [u8; MODE_LEN] {
        let mut out = [0; MODE_LEN];
        out[SPEED] = self.speed;
        out[STANDBY..STANDBY + 2].copy_from_slice(&self.standby.to_be_bytes());
        out[FLAGS] = self.flags;
        out[RETRIES] = self.retries;
        out[10..18].copy_from_slice(&identity.drive);
        out[18..26].copy_from_slice(&identity.version);
        out[26..].copy_from_slice(&identity.date);
        out
    }

    /// The settings with `data` written over the block from `offset`. Read
    /// only and reserved bytes keep their value.
    pub fn with(self, offset: usize, data: &[u8]) -> Result<Self, Sense> {
        let mut block = self.block(&Identity::BLANK);
        for (place, value) in block.iter_mut().skip(offset).zip(data) {
            *place = *value;
        }
        if block[SPEED] > MAX_SPEED {
            return Err(Sense::INVALID_PARAMETER);
        }
        Ok(Self {
            speed: block[SPEED],
            standby: u16::from_be_bytes([block[STANDBY], block[STANDBY + 1]]),
            flags: block[FLAGS] & FLAGS_USED,
            retries: block[RETRIES],
        })
    }
}
