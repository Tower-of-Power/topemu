// SPDX-License-Identifier: MPL-2.0
//! Game Boy, monochrome software. One native family with `GameBoyColor`; the
//! library keeps a row for each (ADR-0025 §7).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.gb",
    label: "Nintendo - Game Boy",
    short: "Game Boy",
    mark: "GB",
    colour: Colour::Rgb(134, 168, 114),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "gb",
    label: "Game Boy",
    frame_cut: 3,
    ..FamilyDecl::BASE
};
