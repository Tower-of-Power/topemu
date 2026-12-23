// SPDX-License-Identifier: MPL-2.0
//! The fixed tables of the decoder: the zigzag scan and the standard
//! scale table. Both are listed in the hardware specification (crate
//! header, reference 1).

/// Scan position of each raster position: `ZIGZAG[raster] = scan`.
pub const ZIGZAG: [u8; 64] = [
    0, 1, 5, 6, 14, 15, 27, 28, 2, 4, 7, 13, 16, 26, 29, 42, 3, 8, 12, 17, 25, 30, 41, 43, 9, 11,
    18, 24, 31, 40, 44, 53, 10, 19, 23, 32, 39, 45, 52, 54, 20, 22, 33, 38, 46, 51, 55, 60, 21, 34,
    37, 47, 50, 56, 59, 61, 35, 36, 48, 49, 57, 58, 62, 63,
];

/// Raster position of each scan position: `ZAGZIG[ZIGZAG[i]] = i`.
pub const ZAGZIG: [u8; 64] = invert(&ZIGZAG);

const fn invert(table: &[u8; 64]) -> [u8; 64] {
    let mut out = [0u8; 64];
    let mut raster: u8 = 0;
    while raster < 64 {
        out[table[raster as usize] as usize] = raster;
        raster += 1;
    }
    out
}

/// The scale table software is expected to load, as the 16-bit patterns
/// the specification lists.
const SCALE_BITS: [u16; 64] = [
    0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x5a82, 0x7d8a, 0x6a6d, 0x471c, 0x18f8,
    0xe707, 0xb8e3, 0x9592, 0x8275, 0x7641, 0x30fb, 0xcf04, 0x89be, 0x89be, 0xcf04, 0x30fb, 0x7641,
    0x6a6d, 0xe707, 0x8275, 0xb8e3, 0x471c, 0x7d8a, 0x18f8, 0x9592, 0x5a82, 0xa57d, 0xa57d, 0x5a82,
    0x5a82, 0xa57d, 0xa57d, 0x5a82, 0x471c, 0x8275, 0x18f8, 0x6a6d, 0x9592, 0xe707, 0x7d8a, 0xb8e3,
    0x30fb, 0x89be, 0x7641, 0xcf04, 0xcf04, 0x7641, 0x89be, 0x30fb, 0x18f8, 0xb8e3, 0x6a6d, 0x8275,
    0x7d8a, 0x9592, 0x471c, 0xe707,
];

/// The standard scale table as signed values with 14 fraction bits.
pub const SCALE_STANDARD: [i16; 64] = signed(&SCALE_BITS);

const fn signed(bits: &[u16; 64]) -> [i16; 64] {
    let mut out = [0i16; 64];
    let mut i = 0;
    while i < 64 {
        out[i] = bits[i] as i16;
        i += 1;
    }
    out
}
