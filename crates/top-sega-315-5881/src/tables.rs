// SPDX-License-Identifier: MPL-2.0
//! Wiring of the two cipher networks and the line codes.
//!
//! An S-box is two bit planes, one for each output, indexed by its inputs.
//! The values and the order of the key bits come from \[1] of the crate
//! header. The order is arbitrary: another one gives the same cipher with
//! other S-boxes. Boxes with fewer than six data inputs still take six key
//! bits. Two planes end in ones, for inputs that no known key reaches.

use crate::{
    Fill::{Above, Left, Literal, Right},
    cipher::{NO, Network, sbox},
};

/// Key bit at each S-box input of [`FIRST`], one box after the other.
#[rustfmt::skip]
const FIRST_KEYS: [u8; 96] = [
    NO, NO, NO, NO,  2, 22, 11, NO,  3,  9, 27,  5,
    25, 24, NO, 17, NO, 34, NO, 46, NO, NO, 42, 18,
    NO, 28, 47, NO, NO,  1, 41, NO, 21, NO, 33, 25,
    35, NO, 43,  9, 15, 42, NO, 18, 14, 24, NO, NO,
    38, 13, NO,  6, 32, NO,  2, 44,  4, 37,  9, 27,
    NO, 26, NO, NO, 12, NO, 23, NO, 38, 16, NO,  1,
    NO,  4, 45, NO, 39, NO, NO, NO, 46, 20, 19, 40,
    36, NO, 29, NO, 36,  8, 10, NO,  7, NO, NO, NO,
];

/// Counter and keys to the seed of the second network.
pub static FIRST: Network = Network::new(
    &[2, 10, 7, 0, 11, 15, 1, 8, 4, 6, 3, 9, 13, 14, 12, 5],
    &FIRST_KEYS,
    &[
        [
            sbox(
                [0xe55f_99ce_2a61_d572, 0xa8d0_5c33_5e57_6bae],
                &[3, 4, 5, 7],
                [0, 4],
            ),
            sbox(
                [0x3a2e_02fe_ea1b_14b0, 0x8aea_c76c_30b8_df37],
                &[0, 1, 2, 5, 6, 7],
                [1, 6],
            ),
            sbox(
                [0xc14d_0ca7_87b1_9df6, 0xf0de_0de2_224b_d614],
                &[0, 2, 5, 6, 7],
                [2, 3],
            ),
            sbox(
                [0xce26_2ca7_83b4_f255, 0xdc08_1aa6_3476_deeb],
                &[1, 2, 3, 4, 6, 7],
                [5, 7],
            ),
        ],
        [
            sbox(
                [0xd663_ce9a_d769_fa07, 0x95ad_f533_bce9_95cb],
                &[0, 1, 3, 4, 5, 7],
                [0, 4],
            ),
            sbox(
                [0xa8e7_7c81_57c0_3724, 0x1a46_2e65_5962_ab61],
                &[0, 1, 3, 4, 6],
                [1, 5],
            ),
            sbox(
                [0x467e_3249_349a_0fb8, 0xe285_bc1b_275e_730f],
                &[1, 2, 5, 6, 7, 6],
                [2, 7],
            ),
            sbox(
                [0x27fc_1cb0_ec5d_81fe, 0x34ca_a7c8_e9ea_94dc],
                &[2, 3, 4, 5, 6, 7],
                [3, 6],
            ),
        ],
        [
            sbox(
                [0xce5c_3468_6642_2894, 0x6195_d208_9dd2_8980],
                &[1, 2, 3, 4, 5, 7],
                [0, 5],
            ),
            sbox(
                [0x8f94_58b9_8be4_e875, 0x5726_1cd0_183d_bc92],
                &[0, 2, 4, 5, 6, 7],
                [1, 6],
            ),
            sbox(
                [0xffff_ffff_4362_7312, 0xffff_ffff_65f2_102a],
                &[0, 2, 4, 6, 7],
                [2, 3],
            ),
            sbox(
                [0x86d6_3c44_1990_5b24, 0xaa09_34d3_18b7_7b80],
                &[0, 1, 2, 3, 6],
                [4, 7],
            ),
        ],
        [
            sbox(
                [0xcb4d_a859_a963_023e, 0x5e32_d20f_73d8_f47e],
                &[0, 1, 3, 4, 5, 6],
                [0, 5],
            ),
            sbox(
                [0x8cf5_8791_96cc_e3c2, 0xeac7_db45_32fb_5c52],
                &[0, 1, 2, 3, 5, 7],
                [1, 7],
            ),
            sbox(
                [0x1c5d_f213_fb24_a8fa, 0x5b7e_cc01_506b_1d7c],
                &[2, 3, 4, 5, 6, 7],
                [2, 3],
            ),
            sbox(
                [0x8166_6a25_0c58_d59c, 0x2004_4fd2_0f8b_30b2],
                &[0, 1, 2, 4, 6, 7],
                [4, 6],
            ),
        ],
    ],
);

/// Key bit at each S-box input of [`SECOND`].
#[rustfmt::skip]
const SECOND_KEYS: [u8; 96] = [
     0, 48, 56,  1, 57, NO, 22, 45, 34, 41, 49,  2,
    NO, 40, NO, NO, 24, 21, NO, NO,  3, NO,  4,  5,
    46, 25, NO, 37, 28,  6, 58, 43, NO, NO, 33, 20,
    36, NO,  7,  8, 59, 60, 35, NO, 50, NO, NO, 27,
    NO, 44, 10, 61, NO, 62, NO,  9, NO, 11, 63, 12,
    NO, 13, NO, 14, 47, NO, 39, 15, 51, 38, NO, NO,
    16, NO, 52, NO, NO, 32, 53, 42, NO, 54, NO, 17,
    NO, 23,  9,  9, 18, NO, 29, NO, 26, NO, 19, 55,
];

/// Cipher word, keys and seed to the plain word, before [`OUTPUT`].
pub static SECOND: Network = Network::new(
    &[10, 1, 0, 11, 5, 9, 2, 6, 4, 15, 7, 13, 12, 8, 3, 14],
    &SECOND_KEYS,
    &[
        [
            sbox(
                [0x18ed_84fe_23ae_722b, 0xd356_682d_fc1e_a203],
                &[1, 3, 4, 5, 6, 7],
                [0, 7],
            ),
            sbox(
                [0x4d61_9be5_9693_e8b6, 0x500a_785f_3e83_59c4],
                &[0, 3, 5, 6, 5, 0],
                [1, 2],
            ),
            sbox(
                [0x1b12_f4e2_add7_b4a8, 0xe2db_8d88_1fa9_3946],
                &[0, 2, 3, 4, 7],
                [3, 4],
            ),
            sbox(
                [0xd482_735a_4a28_fc4e, 0x6f52_95d3_28b5_7c9b],
                &[1, 2, 5, 6],
                [5, 6],
            ),
        ],
        [
            sbox(
                [0x5458_6e4a_23ba_8dde, 0x7712_b291_0ccb_9fcb],
                &[0, 1, 4, 5, 6, 7],
                [0, 7],
            ),
            sbox(
                [0xe946_9355_9793_da80, 0xf1db_a946_3e50_f7b6],
                &[0, 2, 3, 6, 7],
                [1, 5],
            ),
            sbox(
                [0xa5d8_d6b1_ac60_84a5, 0xd3a9_f0ae_394b_c044],
                &[2, 3, 4, 6, 7, 2],
                [2, 3],
            ),
            sbox(
                [0x78dd_253b_4082_97be, 0x3537_c0ad_2e31_c1cb],
                &[1, 2, 3, 4, 5, 6],
                [4, 6],
            ),
        ],
        [
            sbox(
                [0x340d_c7cb_a887_0d1a, 0x0c55_30eb_6cb7_7892],
                &[1, 4, 5, 6, 7, 5],
                [0, 5],
            ),
            sbox(
                [0x1579_824e_b822_51da, 0x93aa_c197_e4ed_df52],
                &[0, 2, 3, 4, 6, 7],
                [1, 7],
            ),
            sbox(
                [0xffff_ffff_f384_6b68, 0xffff_ffff_b6dc_3c2b],
                &[1, 2, 4, 7, 2],
                [2, 4],
            ),
            sbox(
                [0xd1ae_656f_40d8_e67c, 0xd5c4_f1ff_68e5_d416],
                &[0, 1, 2, 3, 5, 7],
                [3, 6],
            ),
        ],
        [
            sbox(
                [0xca6c_f34e_d44d_2b26, 0x159e_b656_825c_b380],
                &[0, 1, 2, 4, 7],
                [0, 5],
            ),
            sbox(
                [0x8217_f6a0_5664_6f90, 0x3693_f1ca_8622_11d9],
                &[0, 1, 3, 5, 6],
                [1, 3],
            ),
            sbox(
                [0xf320_4ad1_85d9_3cf6, 0x0dcb_9b73_a5e3_4428],
                &[0, 2, 3, 4, 5, 7],
                [2, 7],
            ),
            sbox(
                [0x79d5_326c_9115_eeb2, 0xdcab_1ab7_fd1f_2db4],
                &[2, 3, 4, 5, 6, 7],
                [4, 6],
            ),
        ],
    ],
);

/// Source of each bit of the plain word.
pub static OUTPUT: [u8; 16] = [8, 0, 1, 9, 10, 11, 2, 3, 4, 5, 12, 13, 14, 6, 7, 15];

/// Code of one run: its length in bits, how to fill, and how many bytes.
pub type Code = (u8, super::Fill, u8);

/// Longest code in bits.
pub const CODE_BITS: u8 = 11;

/// The leaves of each code tree from the all-zero side to the all-one side.
/// Their depths define the codes. Tree 0 serves the first byte of a line, 2
/// to 8 the last seven to the last one, and 1 all others.
#[rustfmt::skip]
pub static CODES: [&[Code]; 9] = [
    &[
        (4, Above, 2), (4, Above, 7), (4, Above, 4), (4, Above, 6), (4, Above, 3),
        (4, Above, 1), (6, Right, 8), (8, Right, 1), (8, Right, 3), (8, Right, 6),
        (8, Right, 4), (6, Literal, 8), (8, Right, 7), (10, Literal, 7), (10, Literal, 3),
        (11, Literal, 5), (11, Literal, 6), (10, Literal, 4), (8, Right, 5), (9, Literal, 2),
        (9, Right, 2), (5, Above, 5), (5, Literal, 1), (1, Above, 8),
    ],
    &[
        (5, Right, 2), (5, Above, 4), (5, Right, 8), (6, Above, 6), (7, Left, 6),
        (8, Literal, 7), (8, Right, 6), (6, Literal, 8), (6, Left, 4), (6, Right, 3),
        (6, Left, 8), (5, Literal, 3), (5, Above, 3), (4, Literal, 2), (6, Literal, 4),
        (6, Above, 5), (5, Left, 2), (7, Left, 5), (7, Literal, 5), (8, Left, 7),
        (8, Literal, 6), (7, Right, 4), (5, Right, 1), (4, Left, 1), (2, Literal, 1),
        (6, Left, 3), (8, Right, 7), (8, Right, 5), (7, Above, 7), (5, Above, 2),
        (4, Above, 1), (3, Above, 8),
    ],
    &[
        (1, Above, 7), (2, Literal, 1), (6, Left, 2), (7, Above, 3), (9, Above, 6),
        (9, Left, 3), (10, Literal, 6), (10, Right, 3), (10, Right, 5), (10, Right, 4),
        (6, Literal, 7), (6, Above, 2), (9, Above, 5), (9, Left, 4), (9, Left, 5),
        (10, Left, 6), (10, Literal, 5), (7, Above, 4), (7, Literal, 3), (7, Literal, 4),
        (5, Literal, 2), (5, Above, 1), (5, Right, 6), (6, Right, 1), (7, Right, 2),
        (7, Left, 7), (5, Left, 1),
    ],
    &[
        (2, Literal, 1), (5, Above, 1), (5, Literal, 6), (6, Right, 1), (6, Left, 6),
        (5, Left, 1), (7, Above, 3), (7, Above, 2), (7, Literal, 4), (7, Literal, 3),
        (5, Literal, 2), (6, Left, 2), (10, Right, 3), (10, Left, 5), (9, Above, 4),
        (8, Left, 3), (10, Literal, 5), (10, Above, 5), (10, Right, 4), (10, Left, 4),
        (8, Right, 2), (5, Right, 5), (1, Above, 6),
    ],
    &[
        (2, Literal, 1), (4, Left, 1), (5, Literal, 5), (7, Left, 5), (7, Literal, 3),
        (6, Left, 2), (9, Right, 3), (9, Above, 4), (8, Right, 2), (7, Left, 3),
        (6, Above, 2), (5, Above, 1), (6, Literal, 2), (9, Left, 4), (9, Above, 3),
        (8, Literal, 4), (7, Right, 1), (5, Right, 4), (1, Above, 5),
    ],
    &[
        (7, Literal, 3), (7, Right, 2), (6, Left, 4), (5, Right, 1), (4, Right, 3),
        (5, Left, 1), (5, Above, 1), (5, Literal, 4), (8, Left, 2), (9, Left, 3),
        (9, Above, 3), (7, Above, 2), (6, Literal, 2), (2, Literal, 1), (1, Above, 4),
    ],
    &[
        (5, Literal, 2), (5, Right, 1), (4, Right, 2), (5, Left, 1), (5, Above, 1),
        (6, Left, 3), (7, Left, 2), (7, Above, 2), (5, Literal, 3), (2, Literal, 1),
        (1, Above, 3),
    ],
    &[
        (2, Literal, 1), (4, Above, 1), (5, Left, 2), (5, Left, 1), (4, Right, 1),
        (4, Literal, 2), (1, Above, 2),
    ],
    &[
        (2, Left, 1), (2, Literal, 1), (1, Above, 1),
    ],
];
