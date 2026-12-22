// SPDX-License-Identifier: MPL-2.0
//! Safe wrappers around `vendor/rcheevos/src/rc_libretro.h`.
//!
//! These helpers translate libretro memory maps into `RetroAchievements` address
//! space and query `rcheevos`'s built-in disallowed core/setting tables. Per
//! ADR-0006 §1.6 and Q19, those denylist tables supplement `TopEmu`'s own
//! allowlist and never replace it: `rc_libretro_is_system_allowed` treats a
//! null or empty library name as allowed.

use std::ffi::{CString, NulError};

use crate::ffi;

/// Standard libretro memory type identifiers matched by `rc_libretro.c`.
pub mod memory_type {
    pub const SAVE_RAM: u32 = 0;
    pub const SYSTEM_RAM: u32 = 2;
    pub const VIDEO_RAM: u32 = 3;
}

/// Owned, safe representation of a `retro_memory_descriptor` entry used when
/// initializing [`LibretroMemoryRegions`].
///
/// Callers supply a borrowed byte slice per region; the slice only needs to
/// outlive the [`LibretroMemoryRegions`] built from it.
pub struct MemoryDescriptor<'a> {
    pub flags: u64,
    pub data: &'a [u8],
    pub offset: usize,
    pub start: usize,
    pub select: usize,
    pub disconnect: usize,
    pub len: usize,
    pub addrspace: Option<&'a str>,
}

/// Borrowed memory region backing a `rc_libretro_memory_regions_t` table.
///
/// Holds the resolved `(offset, len)` view table built by `rcheevos` together
/// with a lifetime tying it to the underlying host buffers so callers cannot
/// retain dangling pointers.
pub struct LibretroMemoryRegions<'a> {
    raw: ffi::LibretroMemoryRegions,
    _lifetime: core::marker::PhantomData<&'a [u8]>,
}

impl<'a> LibretroMemoryRegions<'a> {
    /// Initializes `RetroAchievements` memory regions from libretro memory-map
    /// descriptors.
    ///
    /// Returns `Some(regions)` if `rcheevos` mapped at least one valid region,
    /// or `None` if no valid regions were found.
    #[must_use]
    pub fn from_memory_map(console_id: u32, descriptors: &[MemoryDescriptor<'a>]) -> Option<Self> {
        let raw = ffi::libretro_memory_init_from_map(console_id, descriptors)?;
        Some(Self {
            raw,
            _lifetime: core::marker::PhantomData,
        })
    }

    /// Initializes `RetroAchievements` memory regions from an unmapped core
    /// memory callback (e.g., `retro_get_memory_data`/`size`).
    ///
    /// `get_memory` is invoked synchronously with `memory_type::*` IDs and
    /// returns the corresponding backing slice, if available.
    #[must_use]
    pub fn from_core_memory<F>(console_id: u32, mut get_memory: F) -> Option<Self>
    where
        F: FnMut(u32) -> Option<&'a [u8]>,
    {
        let raw = ffi::libretro_memory_init_from_callback(console_id, &mut get_memory)?;
        Some(Self {
            raw,
            _lifetime: core::marker::PhantomData,
        })
    }

    /// Number of region slots populated by `rcheevos`.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.raw.count()
    }

    /// Total byte span across all region slots.
    #[must_use]
    pub fn total_size(&self) -> usize {
        self.raw.total_size()
    }

    /// Finds the mapped byte slice starting at `RetroAchievements` `address`,
    /// returning the remaining contiguous bytes in that region.
    #[must_use]
    pub fn find(&self, address: u32) -> Option<&[u8]> {
        self.raw.find(address)
    }

    /// Reads up to `out.len()` bytes starting at `RetroAchievements` `address`
    /// across contiguous mapped regions, returning the number of bytes copied.
    pub fn read(&self, address: u32, out: &mut [u8]) -> u32 {
        self.raw.read(address, out)
    }

    /// Iterates the resolved `rc_libretro` region blocks in flattened
    /// `RetroAchievements` address order. Each item is `(size, Option<&[u8]>)`,
    /// where `None` denotes an unmapped / null-filler gap of `size` bytes.
    pub fn blocks(&self) -> impl Iterator<Item = (usize, Option<&[u8]>)> + '_ {
        (0..self.raw.block_count()).filter_map(|index| self.raw.block(index))
    }
}

/// One `(setting, value_pattern)` entry from `rcheevos`'s disallowed-settings
/// table.
///
/// `value` is `None` when `rcheevos` marks the setting as disallowed for any
/// value (`NULL` in `rc_disallowed_setting_t`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisallowedSetting {
    pub setting: String,
    pub value: Option<String>,
}

/// Looks up the disallowed core-option table for `library_name` across all
/// systems.
///
/// # Errors
///
/// Returns [`NulError`] if `library_name` contains an interior NUL byte.
pub fn disallowed_settings(library_name: &str) -> Result<Vec<DisallowedSetting>, NulError> {
    let c_name = CString::new(library_name)?;
    Ok(ffi::libretro_get_disallowed_settings(&c_name))
}

/// Looks up the disallowed core-option table for `(library_name, system_id)`.
///
/// # Errors
///
/// Returns [`NulError`] if `library_name` contains an interior NUL byte.
pub fn disallowed_settings_for_system(
    library_name: &str,
    system_id: u32,
) -> Result<Vec<DisallowedSetting>, NulError> {
    let c_name = CString::new(library_name)?;
    Ok(ffi::libretro_get_disallowed_settings_for_system(
        &c_name, system_id,
    ))
}

/// Returns `true` if `rcheevos` allows `system_id` on `library_name`.
///
/// Note: per ADR-0006 §1.6, `rcheevos` returns `true` for empty or unknown
/// core names. Always gate hardcore eligibility with `TopEmu`'s allowlist first.
///
/// # Errors
///
/// Returns [`NulError`] if `library_name` contains an interior NUL byte.
pub fn is_system_allowed(library_name: &str, system_id: u32) -> Result<bool, NulError> {
    let c_name = CString::new(library_name)?;
    Ok(ffi::libretro_is_system_allowed(&c_name, system_id))
}

/// Returns `true` if `(setting, value)` is permitted on `library_name` for
/// `system_id` according to `rcheevos`'s disallowed-settings table.
///
/// # Errors
///
/// Returns [`NulError`] if any input string contains an interior NUL byte.
pub fn is_setting_allowed(
    library_name: &str,
    system_id: u32,
    setting: &str,
    value: &str,
) -> Result<bool, NulError> {
    let c_name = CString::new(library_name)?;
    let c_setting = CString::new(setting)?;
    let c_value = CString::new(value)?;
    Ok(ffi::libretro_is_setting_allowed(
        &c_name, system_id, &c_setting, &c_value,
    ))
}
