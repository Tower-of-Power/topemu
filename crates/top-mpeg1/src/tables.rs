// SPDX-License-Identifier: MPL-2.0
//! Code tables, scan order and default matrices \[1] Annex B, §2.4.3.2.
//!
//! Each row is `(code, length, first value, second value)`. The code words were
//! taken from the public text of \[2] Annex B, which carries the \[1] tables
//! unchanged. Building a lookup table fails to compile if two codes overlap.

type Row = (u16, u8, u8, u8);

/// One lookup entry. Length 0 marks a bit pattern that is not a code.
#[derive(Clone, Copy)]
pub(crate) struct Code {
    pub length: u8,
    pub first: u8,
    pub second: u8,
}

const fn lookup<const N: usize>(bits: u8, rows: &[Row]) -> [Code; N] {
    let mut table = [Code {
        length: 0,
        first: 0,
        second: 0,
    }; N];
    let mut row = 0;
    while row < rows.len() {
        let (code, length, first, second) = rows[row];
        let mut i = (code as usize) << (bits - length);
        let end = (code as usize + 1) << (bits - length);
        while i < end {
            assert!(table[i].length == 0, "overlapping code words");
            table[i] = Code {
                length,
                first,
                second,
            };
            i += 1;
        }
        row += 1;
    }
    table
}

/// Coefficient codes of up to eight bits, sign bit excluded, then `(run, level)`.
/// Level 0 marks end of block (run 0) and escape (run 1) \[1] Annex B, table 2-B.5.
const COEFFICIENT_SHORT_ROWS: [Row; 25] = [
    (0x2, 2, 0, 0),
    (0x1, 6, 1, 0),
    (0x3, 2, 0, 1),
    (0x3, 3, 1, 1),
    (0x4, 4, 0, 2),
    (0x5, 4, 2, 1),
    (0x5, 5, 0, 3),
    (0x7, 5, 3, 1),
    (0x6, 5, 4, 1),
    (0x6, 6, 1, 2),
    (0x7, 6, 5, 1),
    (0x5, 6, 6, 1),
    (0x4, 6, 7, 1),
    (0x6, 7, 0, 4),
    (0x4, 7, 2, 2),
    (0x7, 7, 8, 1),
    (0x5, 7, 9, 1),
    (0x26, 8, 0, 5),
    (0x21, 8, 0, 6),
    (0x25, 8, 1, 3),
    (0x24, 8, 3, 2),
    (0x27, 8, 10, 1),
    (0x23, 8, 11, 1),
    (0x22, 8, 12, 1),
    (0x20, 8, 13, 1),
];

/// Coefficient codes longer than eight bits. All of them start with six zeros.
const COEFFICIENT_LONG_ROWS: [Row; 88] = [
    (0xa, 10, 0, 7),
    (0xc, 10, 1, 4),
    (0xb, 10, 2, 3),
    (0xf, 10, 4, 2),
    (0x9, 10, 5, 2),
    (0xe, 10, 14, 1),
    (0xd, 10, 15, 1),
    (0x8, 10, 16, 1),
    (0x1d, 12, 0, 8),
    (0x18, 12, 0, 9),
    (0x13, 12, 0, 10),
    (0x10, 12, 0, 11),
    (0x1b, 12, 1, 5),
    (0x14, 12, 2, 4),
    (0x1c, 12, 3, 3),
    (0x12, 12, 4, 3),
    (0x1e, 12, 6, 2),
    (0x15, 12, 7, 2),
    (0x11, 12, 8, 2),
    (0x1f, 12, 17, 1),
    (0x1a, 12, 18, 1),
    (0x19, 12, 19, 1),
    (0x17, 12, 20, 1),
    (0x16, 12, 21, 1),
    (0x1a, 13, 0, 12),
    (0x19, 13, 0, 13),
    (0x18, 13, 0, 14),
    (0x17, 13, 0, 15),
    (0x16, 13, 1, 6),
    (0x15, 13, 1, 7),
    (0x14, 13, 2, 5),
    (0x13, 13, 3, 4),
    (0x12, 13, 5, 3),
    (0x11, 13, 9, 2),
    (0x10, 13, 10, 2),
    (0x1f, 13, 22, 1),
    (0x1e, 13, 23, 1),
    (0x1d, 13, 24, 1),
    (0x1c, 13, 25, 1),
    (0x1b, 13, 26, 1),
    (0x1f, 14, 0, 16),
    (0x1e, 14, 0, 17),
    (0x1d, 14, 0, 18),
    (0x1c, 14, 0, 19),
    (0x1b, 14, 0, 20),
    (0x1a, 14, 0, 21),
    (0x19, 14, 0, 22),
    (0x18, 14, 0, 23),
    (0x17, 14, 0, 24),
    (0x16, 14, 0, 25),
    (0x15, 14, 0, 26),
    (0x14, 14, 0, 27),
    (0x13, 14, 0, 28),
    (0x12, 14, 0, 29),
    (0x11, 14, 0, 30),
    (0x10, 14, 0, 31),
    (0x18, 15, 0, 32),
    (0x17, 15, 0, 33),
    (0x16, 15, 0, 34),
    (0x15, 15, 0, 35),
    (0x14, 15, 0, 36),
    (0x13, 15, 0, 37),
    (0x12, 15, 0, 38),
    (0x11, 15, 0, 39),
    (0x10, 15, 0, 40),
    (0x1f, 15, 1, 8),
    (0x1e, 15, 1, 9),
    (0x1d, 15, 1, 10),
    (0x1c, 15, 1, 11),
    (0x1b, 15, 1, 12),
    (0x1a, 15, 1, 13),
    (0x19, 15, 1, 14),
    (0x13, 16, 1, 15),
    (0x12, 16, 1, 16),
    (0x11, 16, 1, 17),
    (0x10, 16, 1, 18),
    (0x14, 16, 6, 3),
    (0x1a, 16, 11, 2),
    (0x19, 16, 12, 2),
    (0x18, 16, 13, 2),
    (0x17, 16, 14, 2),
    (0x16, 16, 15, 2),
    (0x15, 16, 16, 2),
    (0x1f, 16, 27, 1),
    (0x1e, 16, 28, 1),
    (0x1d, 16, 29, 1),
    (0x1c, 16, 30, 1),
    (0x1b, 16, 31, 1),
];

/// `macroblock_address_increment` \[1] table 2-B.1.
const ADDRESS_ROWS: [Row; 33] = [
    (0x1, 1, 1, 0),
    (0x3, 3, 2, 0),
    (0x2, 3, 3, 0),
    (0x3, 4, 4, 0),
    (0x2, 4, 5, 0),
    (0x3, 5, 6, 0),
    (0x2, 5, 7, 0),
    (0x7, 7, 8, 0),
    (0x6, 7, 9, 0),
    (0xb, 8, 10, 0),
    (0xa, 8, 11, 0),
    (0x9, 8, 12, 0),
    (0x8, 8, 13, 0),
    (0x7, 8, 14, 0),
    (0x6, 8, 15, 0),
    (0x17, 10, 16, 0),
    (0x16, 10, 17, 0),
    (0x15, 10, 18, 0),
    (0x14, 10, 19, 0),
    (0x13, 10, 20, 0),
    (0x12, 10, 21, 0),
    (0x23, 11, 22, 0),
    (0x22, 11, 23, 0),
    (0x21, 11, 24, 0),
    (0x20, 11, 25, 0),
    (0x1f, 11, 26, 0),
    (0x1e, 11, 27, 0),
    (0x1d, 11, 28, 0),
    (0x1c, 11, 29, 0),
    (0x1b, 11, 30, 0),
    (0x1a, 11, 31, 0),
    (0x19, 11, 32, 0),
    (0x18, 11, 33, 0),
];

/// `coded_block_pattern` \[1] table 2-B.3.
const PATTERN_ROWS: [Row; 63] = [
    (0x7, 3, 60, 0),
    (0x1c, 8, 35, 0),
    (0xd, 4, 4, 0),
    (0x1b, 8, 13, 0),
    (0xc, 4, 8, 0),
    (0x1a, 8, 49, 0),
    (0xb, 4, 16, 0),
    (0x19, 8, 21, 0),
    (0xa, 4, 32, 0),
    (0x18, 8, 41, 0),
    (0x13, 5, 12, 0),
    (0x17, 8, 14, 0),
    (0x12, 5, 48, 0),
    (0x16, 8, 50, 0),
    (0x11, 5, 20, 0),
    (0x15, 8, 22, 0),
    (0x10, 5, 40, 0),
    (0x14, 8, 42, 0),
    (0xf, 5, 28, 0),
    (0x13, 8, 15, 0),
    (0xe, 5, 44, 0),
    (0x12, 8, 51, 0),
    (0xd, 5, 52, 0),
    (0x11, 8, 23, 0),
    (0xc, 5, 56, 0),
    (0x10, 8, 43, 0),
    (0xb, 5, 1, 0),
    (0xf, 8, 25, 0),
    (0xa, 5, 61, 0),
    (0xe, 8, 37, 0),
    (0x9, 5, 2, 0),
    (0xd, 8, 26, 0),
    (0x8, 5, 62, 0),
    (0xc, 8, 38, 0),
    (0xf, 6, 24, 0),
    (0xb, 8, 29, 0),
    (0xe, 6, 36, 0),
    (0xa, 8, 45, 0),
    (0xd, 6, 3, 0),
    (0x9, 8, 53, 0),
    (0xc, 6, 63, 0),
    (0x8, 8, 57, 0),
    (0x17, 7, 5, 0),
    (0x7, 8, 30, 0),
    (0x16, 7, 9, 0),
    (0x6, 8, 46, 0),
    (0x15, 7, 17, 0),
    (0x5, 8, 54, 0),
    (0x14, 7, 33, 0),
    (0x4, 8, 58, 0),
    (0x13, 7, 6, 0),
    (0x7, 9, 31, 0),
    (0x12, 7, 10, 0),
    (0x6, 9, 47, 0),
    (0x11, 7, 18, 0),
    (0x5, 9, 55, 0),
    (0x10, 7, 34, 0),
    (0x4, 9, 59, 0),
    (0x1f, 8, 7, 0),
    (0x3, 9, 27, 0),
    (0x1e, 8, 11, 0),
    (0x2, 9, 39, 0),
    (0x1d, 8, 19, 0),
];

/// Magnitude of `motion_*_code`, sign bit excluded \[1] table 2-B.4.
const MOTION_ROWS: [Row; 17] = [
    (0x1, 1, 0, 0),
    (0x1, 2, 1, 0),
    (0x1, 3, 2, 0),
    (0x1, 4, 3, 0),
    (0x3, 6, 4, 0),
    (0x5, 7, 5, 0),
    (0x4, 7, 6, 0),
    (0x3, 7, 7, 0),
    (0xb, 9, 8, 0),
    (0xa, 9, 9, 0),
    (0x9, 9, 10, 0),
    (0x11, 10, 11, 0),
    (0x10, 10, 12, 0),
    (0xf, 10, 13, 0),
    (0xe, 10, 14, 0),
    (0xd, 10, 15, 0),
    (0xc, 10, 16, 0),
];

/// `macroblock_type` flag: a new quantizer scale follows.
pub(crate) const QUANT: u8 = 0x10;
/// `macroblock_type` flag: a forward vector follows.
pub(crate) const FORWARD: u8 = 0x08;
/// `macroblock_type` flag: a backward vector follows.
pub(crate) const BACKWARD: u8 = 0x04;
/// `macroblock_type` flag: a coded block pattern follows.
pub(crate) const PATTERN: u8 = 0x02;
/// `macroblock_type` flag: intra-coded.
pub(crate) const INTRA: u8 = 0x01;

/// `macroblock_type` in intra pictures \[1] table 2-B.2a.
const TYPE_I_ROWS: [Row; 2] = [(0x1, 1, INTRA, 0), (0x1, 2, QUANT | INTRA, 0)];

/// `macroblock_type` in predicted pictures \[1] table 2-B.2b.
const TYPE_P_ROWS: [Row; 7] = [
    (0x1, 1, FORWARD | PATTERN, 0),
    (0x1, 2, PATTERN, 0),
    (0x1, 3, FORWARD, 0),
    (0x3, 5, INTRA, 0),
    (0x2, 5, QUANT | FORWARD | PATTERN, 0),
    (0x1, 5, QUANT | PATTERN, 0),
    (0x1, 6, QUANT | INTRA, 0),
];

/// `macroblock_type` in bidirectional pictures \[1] table 2-B.2c.
const TYPE_B_ROWS: [Row; 11] = [
    (0x2, 2, FORWARD | BACKWARD, 0),
    (0x3, 2, FORWARD | BACKWARD | PATTERN, 0),
    (0x2, 3, BACKWARD, 0),
    (0x3, 3, BACKWARD | PATTERN, 0),
    (0x2, 4, FORWARD, 0),
    (0x3, 4, FORWARD | PATTERN, 0),
    (0x3, 5, INTRA, 0),
    (0x2, 5, QUANT | FORWARD | BACKWARD | PATTERN, 0),
    (0x3, 6, QUANT | FORWARD | PATTERN, 0),
    (0x2, 6, QUANT | BACKWARD | PATTERN, 0),
    (0x1, 6, QUANT | INTRA, 0),
];

/// `dct_dc_size_luminance` \[1] table 2-B.5a. Sizes above 8 are not codes of \[1].
const DC_LUMA_ROWS: [Row; 9] = [
    (0x4, 3, 0, 0),
    (0x0, 2, 1, 0),
    (0x1, 2, 2, 0),
    (0x5, 3, 3, 0),
    (0x6, 3, 4, 0),
    (0xe, 4, 5, 0),
    (0x1e, 5, 6, 0),
    (0x3e, 6, 7, 0),
    (0x7e, 7, 8, 0),
];

/// `dct_dc_size_chrominance` \[1] table 2-B.5b.
const DC_CHROMA_ROWS: [Row; 9] = [
    (0x0, 2, 0, 0),
    (0x1, 2, 1, 0),
    (0x2, 2, 2, 0),
    (0x6, 3, 3, 0),
    (0xe, 4, 4, 0),
    (0x1e, 5, 5, 0),
    (0x3e, 6, 6, 0),
    (0x7e, 7, 7, 0),
    (0xfe, 8, 8, 0),
];

/// Indexed by the next 8 bits, for windows of at least `0x0400`.
pub(crate) static COEFFICIENT_SHORT: [Code; 256] = lookup(8, &COEFFICIENT_SHORT_ROWS);
/// Indexed by the next 16 bits, for windows below `0x0400`.
pub(crate) static COEFFICIENT_LONG: [Code; 1024] = lookup(16, &COEFFICIENT_LONG_ROWS);
/// Indexed by the next 11 bits.
pub(crate) static ADDRESS: [Code; 2048] = lookup(11, &ADDRESS_ROWS);
/// Indexed by the next 9 bits.
pub(crate) static PATTERNS: [Code; 512] = lookup(9, &PATTERN_ROWS);
/// Indexed by the next 10 bits.
pub(crate) static MOTION: [Code; 1024] = lookup(10, &MOTION_ROWS);
/// Indexed by picture kind (I, P, B), then by the next 6 bits.
pub(crate) static TYPES: [[Code; 64]; 3] = [
    lookup(6, &TYPE_I_ROWS),
    lookup(6, &TYPE_P_ROWS),
    lookup(6, &TYPE_B_ROWS),
];
/// Indexed by luminance (0) or chrominance (1), then by the next 8 bits.
pub(crate) static DC_SIZE: [[Code; 256]; 2] =
    [lookup(8, &DC_LUMA_ROWS), lookup(8, &DC_CHROMA_ROWS)];

/// Raster index (row times 8 plus column) of each coefficient in zigzag order.
pub(crate) static ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Default intra matrix, in zigzag order \[1] §2.4.3.2.
pub(crate) const DEFAULT_INTRA: [u8; 64] = [
    8, 16, 16, 19, 16, 19, 22, 22, 22, 22, 22, 22, 26, 24, 26, 27, 27, 27, 26, 26, 26, 26, 27, 27,
    27, 29, 29, 29, 34, 34, 34, 29, 29, 29, 27, 27, 29, 29, 32, 32, 34, 34, 37, 38, 37, 35, 35, 34,
    35, 38, 38, 40, 40, 40, 48, 48, 46, 46, 56, 56, 58, 69, 69, 83,
];
/// Default non-intra matrix \[1] §2.4.3.2.
pub(crate) const DEFAULT_INTER: [u8; 64] = [16; 64];
