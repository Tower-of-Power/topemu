// SPDX-License-Identifier: MPL-2.0
//! Famicom Disk System (ADR-0029 §1.3).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.fds",
    label: "Nintendo - Famicom Disk System",
    short: "Famicom Disk System",
    mark: "FDS",
    colour: Colour::Rgb(196, 134, 82),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "fds",
    label: "Famicom Disk System",
    ..FamilyDecl::BASE
};
