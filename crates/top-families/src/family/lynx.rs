// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.lynx",
    label: "Atari - Lynx",
    short: "Atari Lynx",
    mark: "LYNX",
    colour: Colour::Rgb(180, 155, 113),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "lynx",
    label: "Atari Lynx",
    ..FamilyDecl::BASE
};
