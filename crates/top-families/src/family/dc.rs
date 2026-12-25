// SPDX-License-Identifier: MPL-2.0
//! Sega Dreamcast discs (ADR-0060). The console has no cartridges, so no file
//! name selects the family: the boot sector of the disc does.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.dc",
    label: "Sega - Dreamcast",
    short: "Dreamcast",
    mark: "DC",
    colour: Colour::Rgb(230, 108, 44),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "dc",
    label: "Dreamcast",
    single_file: false,
    ..FamilyDecl::BASE
};
