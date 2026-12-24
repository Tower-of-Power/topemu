// SPDX-License-Identifier: MPL-2.0
//! Mega LD of the `LaserActive`: a further profile of the Mega Drive's family.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.mld",
    label: "Sega - Mega LD (LaserActive)",
    short: "Mega LD",
    mark: "LD",
    colour: Colour::MegaCd,
    ..SystemDecl::BASE
};
