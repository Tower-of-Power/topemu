// SPDX-License-Identifier: MPL-2.0
//! Sega Game Gear.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.gg",
    label: "Sega - Game Gear",
    short: "Game Gear",
    mark: "GG",
    colour: Colour::GameGear,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "gg",
    label: "Game Gear",
    ..FamilyDecl::BASE
};
