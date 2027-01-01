// SPDX-License-Identifier: MPL-2.0
//! Sample directory entry and linear sample formats.
//!
//! ```text
//! byte   contents
//! 0-2    flags in bits 23..22, start byte address in bits 21..0
//! 3-4    loop start, in samples
//! 5-6    65536 minus the sample count
//! 7-11   defaults for five sound registers of the chip
//! ```
//!
//! Multi-byte fields are big-endian. Each chip gives its own meaning to the
//! two flag bits. In the packed format two 12-bit samples take three bytes:
//! the outer bytes hold the high eight bits of each. The middle byte holds the
//! low four bits of the first in its low nibble and of the second in its high
//! nibble.
//! Consensus \[1]\[2]\[3].

/// One directory entry as stored in sample memory.
pub type Header = [u8; 12];

/// Size of a directory entry in bytes.
pub const HEADER_BYTES: u32 = 12;

/// Mask of the 22-bit sample address space.
pub const ADDRESS_MASK: u32 = 0x3f_ffff;

/// Start byte address, without the two flag bits.
#[must_use]
pub fn start_address(header: &Header) -> u32 {
    u32::from_be_bytes([0, header[0], header[1], header[2]]) & ADDRESS_MASK
}

/// Sample index where the loop starts.
#[must_use]
pub fn loop_start(header: &Header) -> u16 {
    u16::from_be_bytes([header[3], header[4]])
}

/// Sample count, 1 to 65536.
#[must_use]
pub fn length(header: &Header) -> u32 {
    65536 - u32::from(u16::from_be_bytes([header[5], header[6]]))
}

/// Signed linear sample storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    /// One byte per sample.
    Eight,
    /// Two samples in three bytes.
    Twelve,
    /// Two bytes per sample, big-endian.
    Sixteen,
}

/// Read sample `index` as 16 bits, left-aligned.
///
/// `read` receives byte offsets from the start of the sample data. It is called
/// once per byte the format needs, high byte first.
pub fn sample(format: Format, index: u32, mut read: impl FnMut(u32) -> u8) -> i16 {
    let bytes = match format {
        Format::Eight => [read(index), 0],
        Format::Twelve => {
            let pair = index / 2 * 3;
            if index & 1 == 0 {
                [read(pair), read(pair + 1) << 4]
            } else {
                [read(pair + 2), read(pair + 1) & 0xf0]
            }
        }
        Format::Sixteen => [read(2 * index), read(2 * index + 1)],
    };
    i16::from_be_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATA: [u8; 6] = [0x12, 0x34, 0x56, 0x80, 0x7f, 0xff];

    fn read(offset: u32) -> u8 {
        DATA[usize::try_from(offset).unwrap()]
    }

    #[test]
    fn header_fields_ignore_the_flags() {
        let header = [0xff, 0x20, 0x01, 0x12, 0x34, 0xff, 0xfc, 1, 2, 3, 4, 5];
        assert_eq!(start_address(&header), 0x3f_2001);
        assert_eq!(loop_start(&header), 0x1234);
        assert_eq!(length(&header), 4);
        assert_eq!(length(&[0; 12]), 65536);
        assert_eq!(length(&[0xff; 12]), 1);
    }

    #[test]
    fn every_format_is_signed_and_left_aligned() {
        let all = |format, count| -> [i16; 4] {
            core::array::from_fn(|i| {
                if i < count {
                    sample(format, u32::try_from(i).unwrap(), read)
                } else {
                    0
                }
            })
        };
        assert_eq!(all(Format::Eight, 4), [0x1200, 0x3400, 0x5600, -0x8000]);
        assert_eq!(all(Format::Twelve, 4), [0x1240, 0x5630, -0x7f10, -0x0090]);
        assert_eq!(all(Format::Sixteen, 3), [0x1234, 0x5680, 0x7fff, 0]);
    }
}
