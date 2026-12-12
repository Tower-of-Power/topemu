// SPDX-License-Identifier: MPL-2.0
//! The `top_ext` tables of ADR-0006 §1.4, as `include/top_libretro_ext.h`
//! in `top-libretro` declares them. The fixture compares the two.

use core::ffi::c_char;

pub const TOP_EXT_ABI_MAJOR: u32 = 1;
pub const TOP_EXT_OK: i32 = 0;
pub const TOP_EXT_ERR_NO_SESSION: i32 = 1;
pub const TOP_EXT_ERR_BUSY: i32 = 2;
pub const TOP_EXT_ERR_ARGUMENT: i32 = 3;

/// The first member of every table.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TopExtHeader {
    pub size: u32,
    pub major: u16,
    pub minor: u16,
}

pub type TopExtQuery = unsafe extern "C" fn(*const c_char, u32) -> *const TopExtHeader;
pub type TopExtText = unsafe extern "C" fn(*mut *const c_char, *mut usize) -> i32;
pub type TopExtCount = unsafe extern "C" fn(*mut u64) -> i32;

/// `"top_integrity"`, major 1.
#[repr(C)]
pub struct TopIntegrityV1 {
    pub header: TopExtHeader,
    pub mode: Option<TopExtCount>,
    pub report: Option<TopExtText>,
    pub audio_dropped: Option<TopExtCount>,
    pub outside_writes: Option<TopExtCount>,
}

/// `"top_hacks"`, major 1.
#[repr(C)]
pub struct TopHacksV1 {
    pub header: TopExtHeader,
    pub list: Option<TopExtText>,
}

/// `"top_save_profile"`, major 1.
#[repr(C)]
pub struct TopSaveProfileV1 {
    pub header: TopExtHeader,
    pub filename: Option<TopExtText>,
}
