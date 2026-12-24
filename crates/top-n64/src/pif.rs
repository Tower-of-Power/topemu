// SPDX-License-Identifier: MPL-2.0
//! PIF command byte and CIC variants (`doc-verified` \[6]), and the serial
//! interface registers that reach PIF RAM (`doc-recalled` \[1]).

/// Offset of the command byte in PIF RAM.
pub const COMMAND_OFFSET: usize = 0x3f;

/// Command byte bits while the console boots.
pub mod boot {
    /// Ends the boot phase. It must arrive within about five seconds of
    /// reset, and it enables the reset button.
    pub const TERMINATE: u8 = 0x08;
    /// Hides the boot ROM.
    pub const ROM_LOCKOUT: u8 = 0x10;
    /// Copies the checksum received from the CIC into PIF RAM.
    pub const ACQUIRE_CHECKSUM: u8 = 0x20;
    /// Compares the checksum computed by the boot ROM with the CIC's.
    pub const RUN_CHECKSUM: u8 = 0x40;
}

/// Command byte bits while software runs.
pub mod run {
    /// The RAM holds a new joybus frame.
    pub const JOYBUS_FRAME: u8 = 0x01;
    /// Run the CIC challenge with the 15 bytes at offset `0x30`.
    pub const CHALLENGE: u8 = 0x02;
    /// While a frame runs: wait about 520 microseconds instead of 7 before
    /// listening for an answer.
    pub const LONG_WAIT: u8 = 0x04;
    /// With [`LONG_WAIT`]: do not send the stop bit.
    pub const NO_STOP_BIT: u8 = 0x08;
}

/// Set by the PIF in the command byte when a command has completed.
pub const DONE: u8 = 0x80;

/// Serial interface register index: the offset from `0x0480_0000` divided by
/// four (`doc-recalled` \[1]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SiRegister {
    DramAddr = 0,
    /// A write copies the 64 bytes of PIF RAM to main memory.
    PifRead64 = 1,
    PifWrite4 = 2,
    /// A write copies 64 bytes of main memory to PIF RAM.
    PifWrite64 = 4,
    PifRead4 = 5,
    Status = 6,
}

/// Cartridge lockout chip variant. NTSC and PAL parts of one row behave the
/// same towards the boot ROM (`doc-verified` \[6]).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Cic {
    /// 6101.
    Nus6101 = 0,
    /// 6102 and 7101.
    Nus6102 = 1,
    /// 7102.
    Nus7102 = 2,
    /// 6103 and 7103.
    Nus6103 = 3,
    /// 6105 and 7105. The only variant that implements the challenge.
    Nus6105 = 4,
    /// 6106 and 7106.
    Nus6106 = 5,
}

impl Cic {
    /// The seed the chip gives the boot ROM (`doc-verified` \[6]).
    #[must_use]
    pub const fn seed(self) -> u8 {
        match self {
            Self::Nus6101 | Self::Nus6102 | Self::Nus7102 => 0x3f,
            Self::Nus6103 => 0x78,
            Self::Nus6105 => 0x91,
            Self::Nus6106 => 0x85,
        }
    }

    /// Whether the chip implements the 15-byte challenge transform. The
    /// other chips answer with the challenge inverted.
    #[must_use]
    pub const fn has_challenge(self) -> bool {
        matches!(self, Self::Nus6105)
    }
}
