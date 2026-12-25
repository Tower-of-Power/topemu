// SPDX-License-Identifier: MPL-2.0
//! Nintendo Entertainment System / Famicom (ADR-0029 §1.3).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.nes",
    label: "Nintendo - NES / Famicom",
    short: "NES / Famicom",
    mark: "NES",
    colour: Colour::Rgb(188, 102, 102),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "nes",
    label: "NES / Famicom",
    ..FamilyDecl::BASE
};
