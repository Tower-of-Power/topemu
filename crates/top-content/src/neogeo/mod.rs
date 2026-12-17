// SPDX-License-Identifier: MPL-2.0
//! Neo Geo cartridge content at the host boundary.
//!
//! [`prepared`] is the on-disk form of a normalized cartridge image. Later cuts
//! add importers, the recipe catalogue and load transforms next to it.

pub mod prepared;

pub use prepared::{
    FORMAT_VERSION, MAGIC, Manifest, ManifestEntry, PreparedError, PreparedImage, RECIPE_MAX,
    Region,
};
