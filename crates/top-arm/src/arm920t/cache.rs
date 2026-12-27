// SPDX-License-Identifier: MPL-2.0
//! Cache and translation-buffer geometry of the ARM920T (parent module, quirk 3, recalled).
//!
//! Geometry only. A cache model needs the replacement sequence and the miss penalty, neither
//! of which is known (U-5310, U-5303).

/// Size of each cache, instruction and data, in bytes.
pub const CACHE_BYTES: u32 = 16 * 1024;
/// Bytes per cache line (eight words).
pub const LINE_BYTES: u32 = 32;
/// Lines per set (the associativity).
pub const WAYS: u32 = 64;
/// Number of sets: the cache size divided by the line size and the associativity.
pub const SETS: u32 = CACHE_BYTES / (LINE_BYTES * WAYS);
/// Entries in each translation buffer, instruction and data.
pub const TLB_ENTRIES: u32 = 64;

/// The set an address falls in.
#[must_use]
pub const fn set_of(address: u32) -> u32 {
    (address / LINE_BYTES) % SETS
}

/// The tag of an address: everything above the set index and the line offset.
#[must_use]
pub const fn tag_of(address: u32) -> u32 {
    address / (LINE_BYTES * SETS)
}
