// SPDX-License-Identifier: MPL-2.0
//! Sega16-byte header lookup (system §2.2): search $7FF0, $3FF0, then $1FF0 in the payload. This is the project deterministic lookup order. Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! #### 2.2 Sega header
//!
//! Look for the complete 16-byte header at $7FF0, $3FF0, then $1FF0 within the payload. This is the project's deterministic lookup order. The signature is “TMR SEGA”, followed by two reserved bytes, a little-endian 16-bit checksum, four packed decimal product digits in bytes 12–13, then a hexadecimal leading product digit and version in byte 14 (high/low nibble). Byte 15 high nibble identifies SMS Japan/export (3/4) or GG Japan/export/international (5/6/7). The low nibble encodes size: A–F mean 8, 16, 32, 48, 64, 128 KiB, and 0–2 mean 256, 512, 1024 KiB. Firmware use varies by revision (§3.1). \[9] (single-source).
//!
//!
use super::System;

/// Metadata from the first complete Sega header in the specified search order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub offset: u16,
    pub reserved: [u8; 2],
    pub checksum: u16,
    /// Four packed decimal digits, preceded by the hexadecimal leading digit.
    pub product_digits: [u8; 5],
    pub version: u8,
    pub region: u8,
    pub size_code: u8,
}

impl Header {
    #[must_use]
    pub fn parse(prefix: &[u8]) -> Option<Self> {
        for offset in [0x7ff0_u16, 0x3ff0, 0x1ff0] {
            let start = usize::from(offset);
            let Some(bytes) = prefix.get(start..start + 16) else {
                continue;
            };
            if bytes.starts_with(b"TMR SEGA") {
                return Some(Self {
                    offset,
                    reserved: [bytes[8], bytes[9]],
                    checksum: u16::from_le_bytes([bytes[10], bytes[11]]),
                    product_digits: [
                        bytes[14] >> 4,
                        bytes[13] >> 4,
                        bytes[13] & 15,
                        bytes[12] >> 4,
                        bytes[12] & 15,
                    ],
                    version: bytes[14] & 15,
                    region: bytes[15] >> 4,
                    size_code: bytes[15] & 15,
                });
            }
        }
        None
    }

    #[must_use]
    pub const fn system(self) -> Option<System> {
        match self.region {
            3 | 4 => Some(System::MasterSystem),
            5..=7 => Some(System::GameGear),
            _ => None,
        }
    }

    #[must_use]
    pub const fn declared_size(self) -> Option<u32> {
        let kib = match self.size_code {
            0xa => 8,
            0xb => 16,
            0xc => 32,
            0xd => 48,
            0xe => 64,
            0xf => 128,
            0 => 256,
            1 => 512,
            2 => 1024,
            _ => return None,
        };
        Some(kib * 1024)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn header_uses_complete_record_and_ordered_offsets() {
        let mut rom = vec![0; 0x8000];
        let lower = b"TMR SEGA\x00\x00\x34\x12\x21\x43\xa9\x6b";
        let upper = b"TMR SEGA\x01\x02\x78\x56\x65\x87\xb3\x4e";
        rom[0x1ff0..0x2000].copy_from_slice(lower);
        rom[0x3ff0..0x4000].copy_from_slice(lower);
        rom[0x7ff0..].copy_from_slice(upper);

        let header = Header::parse(&rom).unwrap();
        assert_eq!(header.offset, 0x7ff0);
        assert_eq!(header.system(), Some(System::MasterSystem));
        assert_eq!(header.reserved, [1, 2]);
        assert_eq!(header.checksum, 0x5678);
        assert_eq!(header.product_digits, [11, 8, 7, 6, 5]);
        assert_eq!(header.version, 3);
        assert_eq!(header.declared_size(), Some(0x1_0000));

        let header = Header::parse(&rom[..0x7fff]).unwrap();
        assert_eq!(header.offset, 0x3ff0);
        assert_eq!(header.system(), Some(System::GameGear));
        assert_eq!(Header::parse(&rom[..0x3fff]).unwrap().offset, 0x1ff0);
        assert_eq!(Header::parse(&rom[..0x1fff]), None);
    }
}
