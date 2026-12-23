// SPDX-License-Identifier: MPL-2.0
//! Where a title and its save data live (developer guide §5.1, §11.3).
//!
//! Every title has its own directory under the module root; everything the game writes
//! must go to the `udata` directory inside it, and at most 64 KiB of it. The file system
//! is 1 GiB shared by all installed content.
//!
//! Whether file names compare with or without regard to case on the console is not
//! sourced; [`is_save_path`] compares exactly and the importer keeps names as found.

pub use top_brew::limits::{FILE_SYSTEM_BYTES, SAVE_DATA_BYTES, SAVE_DIRECTORY};

/// Name of the directory that holds one directory per title.
pub const MODULE_ROOT: &str = "mod";
/// Path separator of the file system as the guide writes paths.
pub const SEPARATOR: char = '/';

/// Whether `relative`, a path relative to a title's own directory, lies inside its save
/// directory.
#[must_use]
pub fn is_save_path(relative: &str) -> bool {
    relative
        .strip_prefix(SAVE_DIRECTORY)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(SEPARATOR))
}

/// Whether writing `additional` bytes keeps a title's save data within its ceiling, given
/// `used` bytes already stored.
#[must_use]
pub fn fits_save_quota(used: u32, additional: u32) -> bool {
    used.checked_add(additional)
        .is_some_and(|total| total <= SAVE_DATA_BYTES)
}
