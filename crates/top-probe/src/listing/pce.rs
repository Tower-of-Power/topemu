// SPDX-License-Identifier: MPL-2.0
//! PC Engine CD command packet mnemonics (CD specification, §4).

/// Decode the opcode of an accepted command packet.
#[must_use]
pub const fn cd_command(opcode: u8) -> Option<&'static str> {
    Some(match opcode {
        0x00 => "TEST UNIT READY",
        0x03 => "REQUEST SENSE",
        0x08 => "READ(6)",
        0xd8 => "SET AUDIO START",
        0xd9 => "SET AUDIO END",
        0xda => "PAUSE",
        0xdd => "READ SUB-Q",
        0xde => "GET DIRECTORY INFORMATION",
        _ => return None,
    })
}
