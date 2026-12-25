// SPDX-License-Identifier: MPL-2.0
//! Magnavox Odyssey², Philips Videopac G7000, C52 and the Brazilian Philips
//! Odyssey (ADR-0048). Their dumps have no signature, so only the `.o2` name or
//! the player's choice selects the family.

use crate::{Claims, Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "magnavox.odyssey2",
    label: "Magnavox / Philips - Odyssey² / Videopac",
    short: "Odyssey²",
    mark: "O²",
    colour: Colour::Rgb(206, 170, 108),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "odyssey2",
    label: "Odyssey² / Videopac",
    // A dump is program code from its first byte: there is no mark.
    claims: Claims {
        extensions: &["o2"],
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};
