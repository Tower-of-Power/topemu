// SPDX-License-Identifier: MPL-2.0
//! Neo Geo AES / MVS cartridge family.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "snk.neogeo",
    label: "SNK - Neo Geo",
    short: "Neo Geo",
    mark: "NEO",
    colour: Colour::Rgb(204, 152, 92),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "neogeo",
    label: "Neo Geo",
    ..FamilyDecl::BASE
};
