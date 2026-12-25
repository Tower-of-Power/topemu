// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "snk.ngcd",
    label: "SNK - Neo Geo CD",
    short: "Neo Geo CD",
    mark: "NGCD",
    colour: Colour::Rgb(206, 164, 238),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "ngcd",
    label: "Neo Geo CD",
    single_file: false,
    ..FamilyDecl::BASE
};
