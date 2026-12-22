// SPDX-License-Identifier: MPL-2.0
//! PC-FX CD target command mnemonics (KING specification, notes 9–13).

/// Decode a command opcode shown in the target's CDB latch.
#[must_use]
pub const fn cd_command(opcode: u8) -> Option<&'static str> {
    Some(match opcode {
        0x0b => "SEEK(6)",
        0x12 => "INQUIRY",
        0x15 => "MODE SELECT(6)",
        0x1a => "MODE SENSE(6)",
        0x1b => "START STOP UNIT",
        0x1e => "PREVENT ALLOW MEDIUM REMOVAL",
        0x25 => "READ CAPACITY",
        0x28 => "READ(10)",
        0x2b => "SEEK(10)",
        0x34 => "PRE-FETCH",
        0x42 => "READ SUB-CHANNEL",
        0x43 => "READ TOC",
        0x44 => "READ HEADER",
        0x45 => "PLAY AUDIO(10)",
        0x47 => "PLAY AUDIO MSF",
        0x48 => "PLAY AUDIO TRACK/INDEX",
        0x49 => "PLAY TRACK RELATIVE(10)",
        0x4b => "PAUSE/RESUME",
        0xa5 => "PLAY AUDIO(12)",
        0xa8 => "READ(12)",
        0xa9 => "PLAY TRACK RELATIVE(12)",
        0xd2 => "SCAN",
        _ => return super::pce::cd_command(opcode),
    })
}
