// SPDX-License-Identifier: MPL-2.0
//! The two checks of the pak commands (quirks 1 and 2 of the crate header).

/// XOR terms of the address check for address bits 15 down to 5
/// (`doc-verified` \[1], "Address Checksum").
const ADDRESS_TERMS: [u8; 11] = [
    0x01, 0x1a, 0x0d, 0x1c, 0x0e, 0x07, 0x19, 0x16, 0x0b, 0x1f, 0x15,
];

/// The 5-bit check of a pak address. Only bits 15..5 of `address` count.
#[must_use]
pub fn address_check(address: u16) -> u8 {
    let mut check = 0;
    for (index, term) in ADDRESS_TERMS.iter().enumerate() {
        if address & (0x8000 >> index) != 0 {
            check ^= *term;
        }
    }
    check
}

/// The 16-bit word sent for a pak address: block address and check.
#[must_use]
pub fn address_word(address: u16) -> u16 {
    (address & 0xffe0) | u16::from(address_check(address))
}

/// Whether the check in the low five bits of a received word is right.
#[must_use]
pub fn address_valid(word: u16) -> bool {
    u16::from(address_check(word)) == word & 0x1f
}

/// Check byte a controller answers when no pak is present or the address
/// check was wrong: the complement of the check of the 32 zero bytes it sends
/// (`doc-verified` \[1]). A write answers the complement of the right check.
pub const NO_PAK_CRC: u8 = 0xff;

/// CRC-8 of pak data: polynomial `0x85`, seed 0, most significant bit
/// first (quirk 2).
#[must_use]
pub fn data_crc(data: &[u8]) -> u8 {
    let mut crc: u8 = 0;
    for byte in data {
        crc ^= *byte;
        for _ in 0..8 {
            crc = if crc & 0x80 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x85
            };
        }
    }
    crc
}
