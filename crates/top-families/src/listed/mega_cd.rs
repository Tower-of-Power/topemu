// SPDX-License-Identifier: MPL-2.0
//! Mega CD and Sega CD: a further profile of the Mega Drive's family.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.mcd",
    label: "Sega - Mega CD & Sega CD",
    short: "Mega CD",
    mark: "MCD",
    colour: Colour::MegaCd,
    ..SystemDecl::BASE
};
