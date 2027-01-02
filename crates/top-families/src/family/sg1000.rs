// SPDX-License-Identifier: MPL-2.0
//! Sega SG-1000.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.sg1000",
    label: "Sega - SG-1000",
    short: "SG-1000",
    mark: "SG",
    colour: Colour::Sg1000,
    database: "sg1000",
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "sg",
    label: "SG-1000",
    ..FamilyDecl::BASE
};
