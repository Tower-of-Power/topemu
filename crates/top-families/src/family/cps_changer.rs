// SPDX-License-Identifier: MPL-2.0
//! Capcom's home game units use verified whole sets (ADR-0075 §3).
use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "cps_changer",
    label: "Capcom - CPS Changer",
    short: "CPS Changer",
    mark: "CPSC",
    colour: Colour::Rgb(49, 109, 192),
    ..SystemDecl::BASE
};
pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "cps_changer",
    label: "Capcom - CPS Changer",
    single_file: false,
    ..FamilyDecl::BASE
};
