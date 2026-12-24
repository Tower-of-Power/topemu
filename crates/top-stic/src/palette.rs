// SPDX-License-Identifier: MPL-2.0
//! The displayed value of the sixteen colours on an NTSC console.
//!
//! The chip outputs colour numbers; a second chip on the board turns them
//! into a composite signal, so no RGB value is official. The table is the
//! approximation the community uses: lib.rs reference \[2], pages "Primary
//! Colors" and "Pastel Colors", which call it not canonical, and the table of
//! reference \[6] agree on every entry. No measurement of a console was found
//! (U-4313).

/// Red, green and blue by colour number (`Colour`).
pub const NTSC: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0x00, 0x2d, 0xff],
    [0xff, 0x3d, 0x10],
    [0xc9, 0xcf, 0xab],
    [0x38, 0x6b, 0x3f],
    [0x00, 0xa7, 0x56],
    [0xfa, 0xea, 0x50],
    [0xff, 0xfc, 0xff],
    [0xbd, 0xac, 0xc8],
    [0x24, 0xb8, 0xff],
    [0xff, 0xb4, 0x1f],
    [0x54, 0x6e, 0x00],
    [0xff, 0x4e, 0x57],
    [0xa4, 0x96, 0xff],
    [0x75, 0xcc, 0x80],
    [0xb5, 0x1a, 0x58],
];
