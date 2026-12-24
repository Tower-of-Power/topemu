// SPDX-License-Identifier: MPL-2.0
//! Atari 400/800, XL, XE and XEGS with one library entry (ADR-0039).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.a8",
    label: "Atari XEGS",
    short: "Atari XEGS",
    mark: "A8",
    colour: Colour::Rgb(192, 145, 105),
    // It has no machine to start from the menu.
    settings: false,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "a8",
    label: "Atari XEGS",
    ..FamilyDecl::BASE
};
