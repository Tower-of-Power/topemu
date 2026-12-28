// SPDX-License-Identifier: MPL-2.0
//! Start the Sega Saturn with its drive empty (ADR-0066 B8).
//! Disc recognition alone does not make an image playable.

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
