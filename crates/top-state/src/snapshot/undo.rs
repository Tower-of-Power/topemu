// SPDX-License-Identifier: MPL-2.0
//! Going back in a slot (ADR-0071 §3). A slot that holds the newest cut is
//! the mirror of a history. Each record turns one cut into the cut before it
//! and holds only what differs, so a step costs what the field changed and
//! never the size of the machine.
//!
//! Records stay in the process that made them. They are checked against the
//! layout of the slot, but not trusted to be an old state: [`load`] validates
//! the slot before it changes a machine.
//!
//! [`load`]: super::load

use alloc::vec::Vec;
use core::cmp::Ordering;
use top_time::Time;

use super::{Slot, Synced};
use crate::{PAGE, Put, StateError, Stateful, memory::origin};

/// Which page a difference belongs to: the place of its block in the order of
/// [`Stateful::blocks`], and its number in the block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    pub(super) block: usize,
    pub(super) page: usize,
}

/// The way from one cut of a slot back to an older one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoRecord {
    pub(super) from: Time,
    to: Time,
    /// Length of the scalars in their Positional encoding.
    pub(super) scalars: usize,
    /// In ascending order, each with the length of its bytes in `bytes`.
    pub(super) places: Vec<(Place, usize)>,
    /// Exclusive-or of the scalars and then of the pages, in the order of
    /// `places`.
    pub(super) bytes: Vec<u8>,
}

impl UndoRecord {
    /// The newer cut, at which the record can be applied.
    #[must_use]
    pub const fn from(&self) -> Time {
        self.from
    }

    /// The older cut, to which it leads.
    #[must_use]
    pub const fn to(&self) -> Time {
        self.to
    }

    /// How many pages differ between the two cuts.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.places.len()
    }

    /// Bytes of host memory that the record keeps.
    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        self.bytes.capacity() + self.places.capacity() * size_of::<(Place, usize)>()
    }

    /// Takes the differences out, so that they can be packed. The record cannot
    /// be used until [`Self::put_bytes`] brings the same bytes back.
    #[must_use]
    pub fn take_bytes(&mut self) -> Vec<u8> {
        self.places.shrink_to_fit();
        core::mem::take(&mut self.bytes)
    }

    /// Brings back what [`Self::take_bytes`] took.
    ///
    /// # Errors
    /// Refuses another number of bytes.
    pub fn put_bytes(&mut self, bytes: Vec<u8>) -> Result<(), StateError> {
        if bytes.len() != self.len() {
            return Err(StateError::Layout);
        }
        self.bytes = bytes;
        Ok(())
    }

    /// How many bytes belong to the record, taken out or not.
    fn len(&self) -> usize {
        self.scalars + self.places.iter().map(|&(_, len)| len).sum::<usize>()
    }

    fn whole(&self) -> bool {
        self.bytes.len() == self.len()
    }

    /// One record for two neighbours: from the newer end of `self` to the
    /// older end of `older`.
    ///
    /// # Errors
    /// Refuses records that do not meet at a cut, or of two layouts, or without
    /// their bytes.
    pub fn join(&self, older: &Self) -> Result<Self, StateError> {
        if self.to != older.from || self.scalars != older.scalars || !self.whole() || !older.whole()
        {
            return Err(StateError::Layout);
        }
        let mut joined = Self {
            from: self.from,
            to: older.to,
            scalars: self.scalars,
            places: Vec::with_capacity(self.places.len().max(older.places.len())),
            bytes: Vec::with_capacity(self.bytes.len().max(older.bytes.len())),
        };
        joined.bytes.extend_from_slice(&self.bytes[..self.scalars]);
        xor(&mut joined.bytes, &older.bytes[..self.scalars]);
        let (mut left, mut right) = (self.differences(), older.differences());
        let (mut a, mut b) = (left.next(), right.next());
        loop {
            let side = match (a, b) {
                (None, None) => break,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some((a, _)), Some((b, _))) => a.cmp(&b),
            };
            let start = joined.bytes.len();
            let mut place = None;
            if side.is_le()
                && let Some((at, bytes)) = a
            {
                joined.bytes.extend_from_slice(bytes);
                place = Some(at);
                a = left.next();
            }
            if side.is_ge()
                && let Some((at, bytes)) = b
            {
                if place.is_none() {
                    joined.bytes.extend_from_slice(bytes);
                } else if joined.bytes.len() - start == bytes.len() {
                    xor(&mut joined.bytes[start..], bytes);
                } else {
                    return Err(StateError::Layout);
                }
                place = Some(at);
                b = right.next();
            }
            // A page that changed and changed back is in neither end.
            if joined.bytes[start..].iter().all(|&byte| byte == 0) {
                joined.bytes.truncate(start);
            } else if let Some(place) = place {
                joined.places.push((place, joined.bytes.len() - start));
            }
        }
        Ok(joined)
    }

    fn differences(&self) -> impl Iterator<Item = (Place, &[u8])> {
        let mut rest = &self.bytes[self.scalars..];
        self.places.iter().map(move |&(place, len)| {
            let (bytes, tail) = rest.split_at(len);
            rest = tail;
            (place, bytes)
        })
    }
}

/// [`save`](super::save) into a slot that already holds a cut, with the way
/// back to that cut. A page that was written and is equal is not in the record.
///
/// # Errors
/// Refuses a provisional cut, an empty slot and a slot of another layout or
/// identity. The slot is unchanged then.
///
/// # Panics
/// A `Stateful` implementation must keep its instance and block layouts fixed.
pub fn save_with_undo<S: Stateful>(
    machine: &mut Synced<S>,
    slot: &mut Slot<S>,
) -> Result<UndoRecord, StateError> {
    machine.canonical()?;
    slot.check(machine)?;
    if !slot.valid {
        return Err(StateError::Envelope);
    }
    let mut bytes = slot.take_wire(&machine.sys);
    machine.sys.save_scalars(&mut slot.scalars);
    slot.wire = positional(&machine.sys, &slot.scalars);
    xor(&mut bytes, &slot.wire);
    bytes.reserve_exact(slot.record_len.saturating_sub(bytes.len()));
    let mut record = UndoRecord {
        from: machine.cut,
        to: slot.cut,
        scalars: bytes.len(),
        places: Vec::new(),
        bytes,
    };
    let incremental = slot.cursor.matches(machine.lineage);
    let synced = slot.cursor.synced;
    let mut images = slot.blocks.iter_mut().enumerate();
    machine.sys.blocks(|b| {
        let (block, image) = images.next().expect("slot layout checked");
        for (page, &stamp) in b.stamp.iter().enumerate() {
            let back = core::mem::take(&mut image.back[page]);
            if !back && incremental && stamp < synced {
                continue;
            }
            let new = b.page(page);
            let old = image
                .page(page)
                .unwrap_or_else(|| origin(b.base.as_ref(), page, new.len()));
            if old == new {
                continue;
            }
            let start = record.bytes.len();
            record.bytes.extend_from_slice(old);
            xor(&mut record.bytes[start..], new);
            record.places.push((Place { block, page }, new.len()));
            image.origin[page] = stamp == 0;
            if !image.origin[page] {
                image.data[page * PAGE..][..new.len()].copy_from_slice(new);
            }
        }
    });
    slot.record_len = record.bytes.len();
    slot.cut = machine.cut;
    slot.cursor = machine.advance();
    Ok(record)
}

/// Takes a slot from `record.from()` back to `record.to()`. The machine does
/// not change; the next [`load`](super::load) of the slot copies the pages that
/// the machine wrote and those that the records touched. A page that goes back
/// to its origin still counts in [`Slot::committed_pages`], since its memory
/// stays in use.
///
/// # Errors
/// Refuses a record that does not start at the slot's cut or does not fit its
/// layout, and scalars that do not decode. The slot is unchanged then.
pub fn undo<S: Stateful>(
    machine: &Synced<S>,
    slot: &mut Slot<S>,
    record: &UndoRecord,
) -> Result<(), StateError> {
    slot.check(machine)?;
    if !slot.valid || slot.cut != record.from {
        return Err(StateError::Envelope);
    }
    if slot.wire.is_empty() {
        slot.wire = positional(&machine.sys, &slot.scalars);
    }
    let mut wire = slot.wire.clone();
    if wire.len() != record.scalars || !record.whole() {
        return Err(StateError::Layout);
    }
    xor(&mut wire, &record.bytes[..record.scalars]);
    for (place, bytes) in record.differences() {
        let image = slot.blocks.get(place.block).ok_or(StateError::Layout)?;
        if place.page >= image.origin.len() || image.page_len(place.page) != bytes.len() {
            return Err(StateError::Layout);
        }
    }
    let mut scalars = slot.scalars;
    machine
        .sys
        .get_positional(&mut scalars, &mut wire.as_slice())?;

    slot.scalars = scalars;
    slot.wire = wire;
    slot.cut = record.to;
    for (Place { block, page }, bytes) in record.differences() {
        let image = &mut slot.blocks[block];
        let target = &mut image.data[page * PAGE..][..bytes.len()];
        if core::mem::take(&mut image.origin[page]) {
            target.copy_from_slice(origin(image.base.as_ref(), page, bytes.len()));
        }
        xor(target, bytes);
        image.back[page] = true;
    }
    Ok(())
}

impl<S: Stateful> Slot<S> {
    /// The encoding of the scalars, for a caller that replaces them.
    fn take_wire(&mut self, sys: &S) -> Vec<u8> {
        let wire = core::mem::take(&mut self.wire);
        if wire.is_empty() {
            positional(sys, &self.scalars)
        } else {
            wire
        }
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn positional<S: Stateful>(sys: &S, scalars: &S::Scalars) -> Vec<u8> {
    let mut bytes = Bytes(Vec::with_capacity(sys.positional_scalar_len()));
    sys.put_positional(scalars, &mut bytes);
    bytes.0
}

fn xor(target: &mut [u8], other: &[u8]) {
    for (byte, other) in target.iter_mut().zip(other) {
        *byte ^= other;
    }
}
