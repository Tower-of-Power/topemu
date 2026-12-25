// SPDX-License-Identifier: MPL-2.0
//! PC-FX discs and `HuEXE` programs. The console has no cartridges, so no file
//! name selects the family: the boot record of the disc or the program header
//! does.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nec.pcfx",
    label: "NEC - PC-FX",
    short: "PC-FX",
    mark: "PCFX",
    colour: Colour::Rgb(112, 176, 186),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "pcfx",
    label: "PC-FX",
    single_file: false,
    ..FamilyDecl::BASE
};
