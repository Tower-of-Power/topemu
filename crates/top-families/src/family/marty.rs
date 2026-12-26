// SPDX-License-Identifier: MPL-2.0
//! FM Towns Marty, Marty 2 and TC Marty share one console profile (ADR-0055).

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "fujitsu.marty",
    label: "Fujitsu - FM Towns Marty",
    short: "FM Towns Marty",
    mark: "MRTY",
    colour: Colour::Rgb(78, 157, 181),
    settings: false,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "marty",
    label: "FM Towns Marty",
    single_file: false,
    ..FamilyDecl::BASE
};
