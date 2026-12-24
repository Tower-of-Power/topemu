// SPDX-License-Identifier: MPL-2.0
//! Native Game Boy Advance software.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.gba",
    label: "Nintendo - Game Boy Advance",
    short: "Game Boy Advance",
    mark: "GBA",
    colour: Colour::Rgb(98, 170, 180),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "gba",
    label: "Game Boy Advance",
    ..FamilyDecl::BASE
};
