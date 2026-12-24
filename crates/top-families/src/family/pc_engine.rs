// SPDX-License-Identifier: MPL-2.0
//! PC Engine and TurboGrafx-16 `HuCard` software (ADR-0033). The region model
//! is a launch choice, not a separate family.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nec.pce",
    label: "NEC - PC Engine / TurboGrafx-16",
    short: "PC Engine",
    mark: "PCE",
    colour: Colour::Rgb(222, 112, 72),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "pce",
    label: "PC Engine",
    ..FamilyDecl::BASE
};
