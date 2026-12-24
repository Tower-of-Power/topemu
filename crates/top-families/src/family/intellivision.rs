// SPDX-License-Identifier: MPL-2.0
//! Mattel Intellivision cartridges (ADR-0050).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "mattel.intv",
    label: "Mattel - Intellivision",
    short: "Intellivision",
    mark: "INTV",
    colour: Colour::Rgb(196, 152, 92),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "intv",
    label: "Intellivision",
    ..FamilyDecl::BASE
};
