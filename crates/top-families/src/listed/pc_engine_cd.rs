// SPDX-License-Identifier: MPL-2.0
//! PC Engine CD: a further profile of the PC Engine's family.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nec.pcecd",
    label: "NEC - PC Engine CD / TurboGrafx-CD",
    short: "PC Engine CD",
    mark: "PCCD",
    colour: Colour::Rgb(208, 148, 62),
    database: "pcecd",
    ..SystemDecl::BASE
};
