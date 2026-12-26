// SPDX-License-Identifier: MPL-2.0
//! Arcade cabinets share one catalogue entry (ADR-0075).
use crate::{Claims, Colour, FamilyDecl, Mark, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "arcade",
    label: "Arcade",
    short: "Arcade",
    mark: "ARC",
    colour: Colour::Rgb(230, 126, 68),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "arcade",
    label: "Arcade",
    single_file: true,
    claims: Claims {
        extensions: &["arc"],
        marks: &[Mark {
            at: 0,
            bytes: b"TopEmu Arcade test_board\n",
        }],
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};
