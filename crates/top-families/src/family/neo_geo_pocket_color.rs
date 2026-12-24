// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo Pocket Color, colour software.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "snk.ngpc",
    label: "SNK - Neo Geo Pocket Color",
    short: "Pocket Color",
    mark: "NGPC",
    colour: Colour::Rgb(208, 120, 164),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "ngpc",
    label: "Neo Geo Pocket Color",
    ..FamilyDecl::BASE
};
