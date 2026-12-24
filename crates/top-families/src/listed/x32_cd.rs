// SPDX-License-Identifier: MPL-2.0
//! Mega CD and 32X together: a further profile of the Mega Drive's family.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.32xcd",
    label: "Sega - 32X CD",
    short: "32X CD",
    mark: "32XCD",
    colour: Colour::S32x,
    ..SystemDecl::BASE
};
