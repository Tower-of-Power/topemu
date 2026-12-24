// SPDX-License-Identifier: MPL-2.0
//! 3DO. It never got a `Family`.

use crate::{Colour, SystemDecl};

pub const SYSTEM: SystemDecl = SystemDecl {
    key: "3do.tdo",
    label: "3DO",
    short: "3DO",
    mark: "3DO",
    colour: Colour::Rgb(214, 159, 73),
    ..SystemDecl::BASE
};
