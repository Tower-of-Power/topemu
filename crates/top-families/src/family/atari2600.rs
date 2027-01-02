// SPDX-License-Identifier: MPL-2.0
//! Atari 2600.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.2600",
    label: "Atari - 2600",
    short: "Atari 2600",
    mark: "2600",
    colour: Colour::Rgb(204, 139, 94),
    database: "a2600",
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "a26",
    label: "Atari 2600",
    frame_cut: 2,
    ..FamilyDecl::BASE
};
