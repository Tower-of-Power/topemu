// SPDX-License-Identifier: MPL-2.0
//! Magnavox Odyssey of 1972 (ADR-0047). Its cards are wiring in the build, so
//! no file is ever identified as one, and the system picker does not offer it.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "magnavox.odyssey",
    label: "Magnavox - Odyssey",
    short: "Odyssey",
    mark: "ODY",
    colour: Colour::Rgb(178, 166, 140),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "odyssey",
    label: "Magnavox Odyssey",
    single_file: false,
    ..FamilyDecl::BASE
};
