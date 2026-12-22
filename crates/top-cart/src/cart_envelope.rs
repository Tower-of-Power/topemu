// SPDX-License-Identifier: MPL-2.0
//! Transport envelope shared by Atari cartridge families.

pub(crate) const HEADER_LEN: usize = 16;

#[derive(Clone, Copy)]
pub(crate) struct Header {
    pub type_id: u32,
    pub reserved: u32,
    checksum: u32,
}

impl Header {
    pub fn checksum_matches(self, payload: &[u8]) -> bool {
        self.checksum
            == payload
                .iter()
                .fold(0u32, |sum, &byte| sum.wrapping_add(u32::from(byte)))
    }
}

pub(crate) struct Truncated;

pub(crate) fn split(input: &[u8]) -> Result<(&[u8], Option<Header>), Truncated> {
    if !input.starts_with(b"CART") {
        return Ok((input, None));
    }
    let (header, payload) = input.split_at_checked(HEADER_LEN).ok_or(Truncated)?;
    let word = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    Ok((
        payload,
        Some(Header {
            type_id: word(4),
            checksum: word(8),
            reserved: word(12),
        }),
    ))
}
