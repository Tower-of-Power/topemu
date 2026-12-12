// SPDX-License-Identifier: MPL-2.0
//! One arbiter per physical bus.
//!
//! `free_at = None` means the bus has been free since the start of time, so a
//! rebase does not have to drag a sentinel zero forward. A `lock` is how the
//! DMA stub holds the 68000 bus across beats: on a same-time tie the lock
//! holder wins, which is the "arbiter refuses the next 68000 cycle" behaviour
//! from Fable §2.4. The lock is a prototype mechanism, not a measured priority.

use crate::ids::MasterId;
use crate::time::TimePoint;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arbiter {
    pub free_at: Option<TimePoint>,
    pub lock: Option<MasterId>,
    pub grants: u64,
}

impl Arbiter {
    pub fn new() -> Self {
        Self {
            free_at: None,
            lock: None,
            grants: 0,
        }
    }
}

impl Default for Arbiter {
    fn default() -> Self {
        Self::new()
    }
}
