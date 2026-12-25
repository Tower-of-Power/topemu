// SPDX-License-Identifier: MPL-2.0
//! The description of a cartridge's address map (lib.rs note 7, plan D7).
//! The types and the file readers live in `top-cart`, next to those of the
//! other systems, where content identification can reach them.

pub use top_cart::intv::{
    Features, MapDescription, MapError, RamRange, RomSegment, Use, Width, cfg, rom,
};
