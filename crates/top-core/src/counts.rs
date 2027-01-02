// SPDX-License-Identifier: MPL-2.0
//! Measurement only, never merged: counters read from outside the process.
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
#[used]
pub static TOP_COUNTS: [AtomicU64; 160] = [const { AtomicU64::new(0) }; 160];
#[inline]
pub fn add(i: usize, n: u64) {
    TOP_COUNTS[i].fetch_add(n, Relaxed);
}
