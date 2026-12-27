// SPDX-License-Identifier: MPL-2.0
//! Gakken Compact Vision TV Boy. Only the complete program identifies a board.

use crate::{Claims, Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "gakken.tvboy",
    label: "Gakken - Compact Vision TV Boy",
    short: "TV Boy",
    mark: "TVB",
    colour: Colour::Rgb(217, 96, 57),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "tvboy",
    label: "TV Boy",
    claims: Claims {
        // Atari 2600 already owns both .tvboy and .tvb as mapper suffixes.
        extensions: &["ctvboy"],
        database: true,
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};
