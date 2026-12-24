// SPDX-License-Identifier: MPL-2.0
//! Tiger Game.com and Pocket Pro cartridges (ADR-0052).

use crate::{Colour, FamilyDecl, SystemDecl};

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
    ..FamilyDecl::BASE
};
