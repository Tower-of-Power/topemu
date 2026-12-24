// SPDX-License-Identifier: MPL-2.0
//! Object names, for buffer and texture objects alike.

use alloc::collections::BTreeMap;
use alloc::vec;

use crate::heap::{Full, Heap, Kind, Record};

/// A name in use, and its slot in the memory of the driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<T> {
    pub slot: usize,
    /// `None` for a name that was generated but never bound.
    pub object: Option<T>,
}

/// The names in use.
pub type Names<T> = BTreeMap<u32, Entry<T>>;

/// Fill `out` with the lowest unused names above zero and mark them as used (crate header,
/// rule 15), as records of kind `kind`. Without room for all of them, nothing changes.
pub fn generate<T>(
    heap: &mut Heap,
    names: &mut Names<T>,
    kind: Kind,
    out: &mut [u32],
) -> Result<(), Full> {
    let mut records = vec![Record::default(); out.len()];
    let unused = (1..).filter(|name| !names.contains_key(name));
    for (record, name) in records.iter_mut().zip(unused) {
        *record = Record {
            kind,
            name,
            ..Record::default()
        };
    }
    let slots = heap.replace(&[], &records)?;
    for ((out, record), slot) in out.iter_mut().zip(&records).zip(slots) {
        *out = record.name;
        let entry = Entry { slot, object: None };
        names.insert(record.name, entry);
    }
    Ok(())
}
