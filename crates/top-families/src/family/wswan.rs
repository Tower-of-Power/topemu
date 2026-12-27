// SPDX-License-Identifier: MPL-2.0
//! Bandai `WonderSwan`, `WonderSwan` Color and `SwanCrystal` (ADR-0051 §8).

use crate::{Claims, Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "bandai.wonderswan",
    label: "Bandai - WonderSwan",
    short: "WonderSwan",
    mark: "WS",
    colour: Colour::Rgb(78, 142, 194),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "wswan",
    label: "WonderSwan",
    claims: Claims {
        extensions: &["ws", "wsc"],
        database: true,
        ..Claims::BASE
    },
    ..FamilyDecl::BASE
};
