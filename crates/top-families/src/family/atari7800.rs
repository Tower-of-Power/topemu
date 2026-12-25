// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 cartridge software (ADR-0038).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.7800",
    label: "Atari - 7800",
    short: "Atari 7800",
    mark: "7800",
    colour: Colour::Rgb(168, 116, 138),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "a78",
    label: "Atari 7800",
    frame_cut: 3,
    ..FamilyDecl::BASE
};
