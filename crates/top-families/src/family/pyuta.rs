// SPDX-License-Identifier: MPL-2.0
//! Tomy Pyūta Jr. (TP 2001). Neither the ROM length nor the first byte
//! distinguishes these cartridges from images for other systems.

use crate::{Claims, Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "tomy.pyuta_jr",
    label: "Tomy - Pyūta Jr.",
    short: "Pyūta Jr.",
    mark: "PJ",
    colour: Colour::Rgb(208, 94, 64),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "pyuta",
    label: "Pyūta Jr.",
    claims: Claims {
        extensions: &["pyuta"],
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};
