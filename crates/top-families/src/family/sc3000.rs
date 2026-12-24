// SPDX-License-Identifier: MPL-2.0
//! Sega SC-3000.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.sc3000",
    label: "Sega - SC-3000",
    short: "SC-3000",
    mark: "SC",
    colour: Colour::Sg1000,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "sc",
    label: "SC-3000",
    ..FamilyDecl::BASE
};
