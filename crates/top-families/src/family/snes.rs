// SPDX-License-Identifier: MPL-2.0
//! Super Nintendo Entertainment System / Super Famicom.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.snes",
    label: "Nintendo - Super Nintendo",
    short: "Super Nintendo",
    mark: "SNES",
    colour: Colour::Rgb(126, 112, 204),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "snes",
    label: "Super Nintendo",
    ..FamilyDecl::BASE
};
