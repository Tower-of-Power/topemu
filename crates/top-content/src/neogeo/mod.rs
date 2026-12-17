// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge content at the host boundary.
//!
//! [`prepared`] is the on-disk form of a normalized cartridge image and [`load`]
//! verifies one into a [`Cartridge`] with typed errors (I-NG-PREP1). Later cuts
//! add importers, the recipe catalogue and load transforms next to them. The
//! per-board firmware rows are in `crate::firmware::neogeo`.
//!
//! The cartridge content specification (S-NG-CART, issue #840) is in the module
//! headers of [`layout`] (regions, load operations, byte order), [`catalogue`]
//! (two catalogue layers and set layouts) and [`neo_format`] (the `.neo`
//! container). The runtime mapping is in `top-cart::neogeo`.

pub mod catalogue;
pub mod layout;
pub mod load;
pub mod neo_format;
pub mod prepared;

pub use load::{Cartridge, LoadError, MAX_IMAGE_BYTES, REQUIRED_REGIONS};
pub use prepared::{
    FORMAT_VERSION, MAGIC, Manifest, ManifestEntry, PreparedError, PreparedImage, RECIPE_MAX,
    Region,
};
