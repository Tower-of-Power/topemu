// SPDX-License-Identifier: MPL-2.0
//! Sega Saturn with a CD or with an empty drive (ADR-0066 B8).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.saturn",
    label: "Sega - Saturn",
    short: "Saturn",
    mark: "SAT",
    colour: Colour::Rgb(106, 103, 194),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "saturn",
    label: "Saturn",
    single_file: false,
    ..FamilyDecl::BASE
};
