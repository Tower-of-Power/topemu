// SPDX-License-Identifier: MPL-2.0
//! Nintendo 64 cartridges (ADR-0059). The four bytes at the start of the
//! image name the family in each of the three byte orders of a dump
//! (`top_cart::n64`).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.n64",
    label: "Nintendo - Nintendo 64",
    short: "Nintendo 64",
    mark: "N64",
    colour: Colour::Rgb(104, 188, 116),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "n64",
    label: "Nintendo 64",
    ..FamilyDecl::BASE
};
