// SPDX-License-Identifier: MPL-2.0
//! Fairchild Channel F cartridges (ADR-0049). A `.chf` container has a
//! signature. A plain dump has none, so only its name or the player's choice
//! selects the family.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "fairchild.channelf",
    label: "Fairchild - Channel F",
    short: "Channel F",
    mark: "CHF",
    colour: Colour::Rgb(150, 176, 96),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "channelf",
    label: "Channel F",
    ..FamilyDecl::BASE
};
