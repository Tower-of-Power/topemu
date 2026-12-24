// SPDX-License-Identifier: MPL-2.0
//! Atari 5200.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.5200",
    label: "Atari - 5200",
    short: "Atari 5200",
    mark: "5200",
    colour: Colour::Rgb(192, 122, 110),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "a52",
    label: "Atari 5200",
    ..FamilyDecl::BASE
};
