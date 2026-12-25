// SPDX-License-Identifier: MPL-2.0
//! Game Boy Color (and dual-mode) software.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.gbc",
    label: "Nintendo - Game Boy Color",
    short: "Game Boy Color",
    mark: "GBC",
    colour: Colour::Rgb(142, 126, 212),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "gbc",
    label: "Game Boy Color",
    frame_cut: 3,
    ..FamilyDecl::BASE
};
