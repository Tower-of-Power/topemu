// SPDX-License-Identifier: MPL-2.0
//! Jaguar CD: a further profile of the Jaguar's family.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.jaguarcd",
    label: "Atari - Jaguar CD",
    short: "Jaguar CD",
    mark: "JCD",
    colour: Colour::Rgb(178, 112, 108),
    ..SystemDecl::BASE
};
