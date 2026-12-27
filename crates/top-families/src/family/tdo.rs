// SPDX-License-Identifier: MPL-2.0
//! 3DO discs. The console has no cartridges, so no file name selects the
//! family: the volume label of the disc does.

use crate::{Colour, DeclaredProfile, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "3do.tdo",
    label: "3DO",
    short: "3DO",
    mark: "3DO",
    colour: Colour::Rgb(214, 159, 73),
    execution_profiles: &[DeclaredProfile::Exact, DeclaredProfile::Fast],
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "tdo",
    label: "3DO",
    single_file: false,
    ..FamilyDecl::BASE
};
