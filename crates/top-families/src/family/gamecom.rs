// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Pocket Pro cartridges (ADR-0052).

use crate::{Claims, Colour, FamilyDecl, Mark, Name, SystemDecl};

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
        // A cartridge of 256 KiB or less and a partial dump of 1.75 MiB
        // start with the header.
        marks: &[Mark {
            at: 5,
            bytes: b"TigerDMGC",
        }],
        name: Name::Holds,
        database: true,
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};
