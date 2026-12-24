// SPDX-License-Identifier: MPL-2.0
//! `ColecoVision` cartridges (ADR-0045). The two bytes at the start of the
//! image are weak evidence, so they count when nothing else names it.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "coleco.colecovision",
    label: "Coleco - ColecoVision",
    short: "ColecoVision",
    mark: "CV",
    colour: Colour::Rgb(136, 172, 124),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "coleco",
    label: "ColecoVision",
    ..FamilyDecl::BASE
};
