// SPDX-License-Identifier: MPL-2.0
//! Arcade cabinets share one catalogue entry (ADR-0075).
use crate::{Claims, Colour, DeclaredProfile, FamilyDecl, Mark, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "arcade",
    label: "Arcade",
    short: "Arcade",
    mark: "ARC",
    colour: Colour::Rgb(230, 126, 68),
    // The family's runtime limits this list to what the board of a game has.
    execution_profiles: &[DeclaredProfile::Exact, DeclaredProfile::Play],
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
