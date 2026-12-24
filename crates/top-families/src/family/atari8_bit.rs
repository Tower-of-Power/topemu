// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS cartridges and its two built-in programs (ADR-0039).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.a8",
    label: "Atari XEGS",
    short: "Atari XEGS",
    mark: "XEGS",
    colour: Colour::Rgb(192, 145, 105),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "a8",
    label: "Atari XEGS",
    ..FamilyDecl::BASE
};
