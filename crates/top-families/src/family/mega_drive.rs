// SPDX-License-Identifier: MPL-2.0
//! Sega Mega Drive and Genesis.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.md",
    label: "Sega - Mega Drive - Genesis",
    short: "Mega Drive",
    mark: "MD",
    colour: Colour::MegaDrive,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "md",
    label: "Mega Drive",
    ..FamilyDecl::BASE
};
