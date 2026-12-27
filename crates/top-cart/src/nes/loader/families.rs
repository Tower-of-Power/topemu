// SPDX-License-Identifier: MPL-2.0
//! Board families of the released catalogue that have no implementation yet.
//!
//! A refused cartridge reports the family by name, so that a user can find the
//! board. The numbers come from the header census of issue #2131; the names
//! come from the [NESdev mapper index](https://www.nesdev.org/wiki/Mapper)
//! and the linked pages for each number (single-source), plus its submapper list
//! (<https://www.nesdev.org/wiki/NES_2.0_submappers>). A mapper without an entry
//! is reported by number only.

/// Name of the hardware behind an unsupported mapper number.
pub(super) const fn unsupported_board(mapper: u16) -> Option<&'static str> {
    Some(match mapper {
        90 | 209 | 211 => "J.Y. Company ASIC",
        99 => "Nintendo Vs. System",
        328 => "RT-01 test cartridge",
        329 => "Keyboard Transformer",
        355 => "Hwang Shinwei 3D-BLOCK",
        440 => "Dongda Sonic REC-9388",
        442 => "Golden Key educational computer",
        515 => "Family Noraebang",
        517 => "Kkachi karaoke",
        _ => return None,
    })
}

/// Name of a refused variant of a mapper that has an implementation.
pub(super) const fn unsupported_variant(mapper: u16, submapper: u8) -> Option<&'static str> {
    Some(match (mapper, submapper) {
        (1, 6) => "Famicom Network System 2ME",
        (116, 3) => "Gouder Huang-1 reset multicart",
        (163, 1) => "Nanjing NJ-YUYIN0106",
        (178, 2) => "Mapper 178 with LPC speech",
        (185, 0) => "Nintendo CNROM with an unlisted CHR-ROM enable value",
        (257, 1) => "Dongda PEC-586 (Russian)",
        (285, 0) => "A65AS",
        _ => return None,
    })
}
