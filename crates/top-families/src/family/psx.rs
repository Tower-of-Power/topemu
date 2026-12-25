// SPDX-License-Identifier: MPL-2.0
//! Sony `PlayStation` discs (ADR-0053). The console has no cartridges, so no file
//! name selects the family: the boot files of the disc do.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sony.psx",
    label: "Sony - PlayStation",
    short: "PlayStation",
    mark: "PS1",
    colour: Colour::Rgb(126, 150, 206),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "psx",
    label: "PlayStation",
    single_file: false,
    ..FamilyDecl::BASE
};
