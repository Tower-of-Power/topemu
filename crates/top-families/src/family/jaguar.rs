// SPDX-License-Identifier: MPL-2.0
//! Atari Jaguar cartridges and executables. No signature covers them all:
//! `top_cart::jaguar` states what the contents must show.

use crate::{Colour, DeclaredProfile, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "atari.jaguar",
    label: "Atari - Jaguar",
    short: "Jaguar",
    mark: "JAG",
    colour: Colour::Rgb(214, 98, 92),
    execution_profiles: &[DeclaredProfile::Exact, DeclaredProfile::Fast],
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "jag",
    label: "Jaguar",
    ..FamilyDecl::BASE
};
