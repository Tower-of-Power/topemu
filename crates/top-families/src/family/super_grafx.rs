// SPDX-License-Identifier: MPL-2.0
//! SuperGrafx `HuCard` software: the same native core and session as
//! `PcEngine`, listed as its own library system.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nec.sgx",
    label: "NEC - SuperGrafx",
    short: "SuperGrafx",
    mark: "SGX",
    colour: Colour::Rgb(196, 92, 116),
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "sgx",
    label: "SuperGrafx",
    ..FamilyDecl::BASE
};
