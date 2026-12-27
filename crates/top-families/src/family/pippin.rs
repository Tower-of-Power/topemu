// SPDX-License-Identifier: MPL-2.0
//! Apple Pippin discs. Firmware selection and the settings page follow M-3.

use crate::{Colour, FamilyDecl, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "apple.pippin",
    label: "Apple - Pippin",
    short: "Pippin",
    mark: "PIP",
    colour: Colour::Rgb(128, 164, 196),
    settings: false,
    ..SystemDecl::BASE
};

pub const FAMILY: FamilyDecl = FamilyDecl {
    key: "pippin",
    label: "Apple Pippin",
    single_file: false,
    ..FamilyDecl::BASE
};
