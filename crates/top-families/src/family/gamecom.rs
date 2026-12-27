// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Pocket Pro cartridges (ADR-0052).

use crate::{Claims, Colour, FamilyDecl, Name, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "tiger.gamecom",
    label: "Tiger - Game.com",
    short: "Game.com",
    mark: "GCOM",
    colour: Colour::Rgb(150, 172, 104),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "gamecom",
    label: "Game.com",
    claims: Claims {
        extensions: &["tgc"],
        evidence: Some(header),
        name: Name::Holds,
        database: true,
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};

// The mark is five bytes into the header at cartridge address 40000h.
// Small images repeat and the 1.75 MiB dump omits the first 256 KiB.
// See crates/top-gamecom/src/lib.rs:55-60,92-107 (quirks 2 and 12).
// The length locates the mark. Only its bytes identify the family.
fn header(head: &[u8], len: u64) -> bool {
    let start = match len {
        0x1c_0000 => 0,
        32..=0x4_0000 if len.is_power_of_two() => 0,
        0x8_0000 | 0x10_0000 | 0x20_0000 => 0x4_0000,
        _ => return false,
    };
    head.get(start + 5..start + 14) == Some(b"TigerDMGC")
}
