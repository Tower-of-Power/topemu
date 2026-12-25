// SPDX-License-Identifier: MPL-2.0
//! Status codes and sense data.

/// Status: the command is done.
pub const GOOD: u8 = 0;
/// Status: sense data is waiting.
pub const CHECK_CONDITION: u8 = 2;
/// Status: the condition the command asked for is met.
pub const CONDITION_MET: u8 = 4;

/// Sense key, additional sense code and its qualifier.
pub type Sense = [u8; 3];

/// The fixed format for a current error, without the optional fields.
#[must_use]
pub const fn fixed([key, code, qualifier]: Sense) -> [u8; 18] {
    [
        0x70, 0, key, 0, 0, 0, 0, 10, 0, 0, 0, 0, code, qualifier, 0, 0, 0, 0,
    ]
}
