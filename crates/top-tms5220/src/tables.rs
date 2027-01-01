// SPDX-License-Identifier: MPL-2.0
//! Contents of the parameter ROM: what each index in a frame stands for.
//! Read from photographs of the die, `\[2]` in the crate header.

/// Loudness. Index 15 is the stop code.
pub(crate) const ENERGY: [i16; 16] = [0, 1, 2, 3, 4, 6, 8, 11, 16, 23, 33, 47, 63, 85, 114, 0];

/// Samples between two pulses. Index 0 means unvoiced.
#[rustfmt::skip]
pub(crate) const PITCH: [i16; 64] = [
    0, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29,
    30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 44, 46, 48,
    50, 52, 53, 56, 58, 60, 62, 65, 68, 70, 72, 76, 78, 80, 84, 86,
    91, 94, 98, 101, 105, 109, 114, 118, 122, 127, 132, 137, 142, 148, 153, 159,
];

/// Width of each reflection coefficient's index in a frame.
pub(crate) const REFLECTION_BITS: [u32; 10] = [5, 5, 4, 4, 4, 4, 4, 3, 3, 3];

/// Reflection coefficients K1 to K10, in 1/512.
#[rustfmt::skip]
pub(crate) const REFLECTION: [&[i16]; 10] = [
    &[
        -501, -498, -497, -495, -493, -491, -488, -482, -478, -474, -469,
        -464, -459, -452, -445, -437, -412, -380, -339, -288, -227, -158,
        -81, -1, 80, 157, 226, 287, 337, 379, 411, 436,
    ],
    &[
        -328, -303, -274, -244, -211, -175, -138, -99, -59, -18, 24, 64,
        105, 143, 180, 215, 248, 278, 306, 331, 354, 374, 392, 408, 422,
        435, 445, 455, 463, 470, 476, 506,
    ],
    &[-441, -387, -333, -279, -225, -171, -117, -63, -9, 45, 98, 152, 206, 260, 314, 368],
    &[-328, -273, -217, -161, -106, -50, 5, 61, 116, 172, 228, 283, 339, 394, 450, 506],
    &[-328, -282, -235, -189, -142, -96, -50, -3, 43, 90, 136, 182, 229, 275, 322, 368],
    &[-256, -212, -168, -123, -79, -35, 10, 54, 98, 143, 187, 232, 276, 320, 365, 409],
    &[-308, -260, -212, -164, -117, -69, -21, 27, 75, 122, 170, 218, 266, 314, 361, 409],
    &[-256, -161, -66, 29, 124, 219, 314, 409],
    &[-256, -176, -96, -15, 65, 146, 226, 307],
    &[-205, -132, -59, 14, 87, 160, 234, 307],
];

/// The pulse of a voiced sound. It is silent from sample 21 on.
pub(crate) const PULSE: [i16; 21] = [
    0x00, 0x03, 0x0f, 0x28, 0x4c, 0x6c, 0x71, 0x50, 0x25, 0x26, 0x4c, 0x44, 0x1a, 0x32, 0x3b, 0x13,
    0x37, 0x1a, 0x25, 0x1f, 0x1d,
];

/// By interpolation period: the distance to the target is divided by two to
/// this power.
pub(crate) const APPROACH: [u32; 8] = [0, 3, 3, 3, 2, 2, 1, 1];
