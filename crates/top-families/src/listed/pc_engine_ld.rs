// SPDX-License-Identifier: MPL-2.0
//! LD-ROM² of the `LaserActive`: a further profile of the PC Engine's family.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nec.pceld",
    label: "NEC - LD-ROM² (LaserActive)",
    short: "LD-ROM²",
    mark: "LD²",
    colour: Colour::Rgb(182, 136, 74),
    ..SystemDecl::BASE
};
