// SPDX-License-Identifier: MPL-2.0
//! Sega 32X cartridges.

use crate::{Colour, DeclaredProfile, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.32x",
    label: "Sega - 32X",
    short: "32X",
    mark: "32X",
    colour: Colour::S32x,
    execution_profiles: &[DeclaredProfile::Exact, DeclaredProfile::Fast],
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "32x",
    label: "32X",
    ..FamilyDecl::BASE
};
