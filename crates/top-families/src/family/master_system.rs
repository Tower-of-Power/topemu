// SPDX-License-Identifier: MPL-2.0
//! Sega Master System and Mark III.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "sega.sms",
    label: "Sega - Master System - Mark III",
    short: "Master System",
    mark: "SMS",
    colour: Colour::MasterSystem,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "sms",
    label: "Master System",
    ..FamilyDecl::BASE
};
