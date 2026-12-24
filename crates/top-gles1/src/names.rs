// SPDX-License-Identifier: MPL-2.0
//! Object names, for buffer and texture objects alike.

use alloc::collections::BTreeMap;

/// The names in use. A name that was generated but never bound has no object yet.
pub type Names<T> = BTreeMap<u32, Option<T>>;

/// Fill `out` with the lowest unused names above zero and mark them as used (crate header,
/// rule 15).
pub fn generate<T>(names: &mut Names<T>, out: &mut [u32]) {
    let mut next = 1;
    for name in out {
        while names.contains_key(&next) {
            next += 1;
        }
        names.insert(next, None);
        *name = next;
    }
}
