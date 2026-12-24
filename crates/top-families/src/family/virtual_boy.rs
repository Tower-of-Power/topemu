// SPDX-License-Identifier: MPL-2.0
//! Nintendo Virtual Boy cartridges (ADR-0046). The header at the end of the
//! image has no signature, so only the `.vb` name or the player's choice
//! selects the family.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nintendo.vb",
    label: "Nintendo - Virtual Boy",
    short: "Virtual Boy",
    mark: "VB",
    colour: Colour::Rgb(216, 84, 100),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "vb",
    label: "Virtual Boy",
    ..FamilyDecl::BASE
};
