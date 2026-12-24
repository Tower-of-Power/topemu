// SPDX-License-Identifier: MPL-2.0
//! Fields of a command descriptor block.

/// Bytes of the longest command block.
pub const CDB_BYTES: usize = 12;

/// Length of the command block that starts with `op`. The vendor groups 6
/// and 7 count as ten bytes.
#[must_use]
pub const fn cdb_len(op: u8) -> u8 {
    match op >> 4 {
        0 | 1 => 6,
        10 | 11 => 12,
        _ => 10,
    }
}

/// Block address of a six-byte command.
#[must_use]
pub const fn address6(cdb: &[u8; CDB_BYTES]) -> u32 {
    u32::from_be_bytes([0, cdb[1] & 31, cdb[2], cdb[3]])
}

/// Block count of a six-byte command, where zero stands for 256.
#[must_use]
pub fn count6(cdb: &[u8; CDB_BYTES]) -> u32 {
    if cdb[4] == 0 { 256 } else { u32::from(cdb[4]) }
}

/// Block address of a longer command.
#[must_use]
pub const fn address(cdb: &[u8; CDB_BYTES]) -> u32 {
    u32::from_be_bytes([cdb[2], cdb[3], cdb[4], cdb[5]])
}

/// Block count of a longer command.
#[must_use]
pub fn count(cdb: &[u8; CDB_BYTES]) -> u32 {
    if matches!(cdb[0] >> 4, 10 | 11) {
        u32::from_be_bytes([cdb[6], cdb[7], cdb[8], cdb[9]])
    } else {
        u32::from(allocation(cdb))
    }
}

/// Allocation length of a ten-byte command.
#[must_use]
pub const fn allocation(cdb: &[u8; CDB_BYTES]) -> u16 {
    u16::from_be_bytes([cdb[7], cdb[8]])
}
