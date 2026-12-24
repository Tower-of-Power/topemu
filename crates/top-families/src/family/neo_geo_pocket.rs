// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo Pocket, monochrome software. One native family with
//! `NeoGeoPocketColor`; the library keeps a row for each.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "snk.ngp",
    label: "SNK - Neo Geo Pocket",
    short: "Pocket",
    mark: "NGP",
    colour: Colour::Rgb(112, 146, 214),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "ngp",
    label: "Neo Geo Pocket",
    ..FamilyDecl::BASE
};
