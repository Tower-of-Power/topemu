// SPDX-License-Identifier: MPL-2.0
//! PC-FX. It never got a `Family`.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "nec.pcfx",
    label: "NEC - PC-FX",
    short: "PC-FX",
    mark: "PCFX",
    colour: Colour::Rgb(112, 176, 186),
    ..SystemDecl::BASE
};
