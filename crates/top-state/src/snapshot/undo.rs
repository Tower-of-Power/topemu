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

use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};
use core::{cmp::Ordering, slice};
use top_time::Time;

use super::{Image, Slot, Synced};
use crate::{PAGE, Put, ScalarState, StateError, Stateful, memory::origin};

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
    schema: u64,
    /// Width of the scalar XOR. Shorter endpoints are zero-extended.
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
        if self.to != older.from || self.schema != older.schema || !self.whole() || !older.whole() {
            return Err(StateError::Layout);
        }
        let mut joined = Self {
            from: self.from,
            to: older.to,
            schema: self.schema,
            scalars: self.scalars.max(older.scalars),
            places: Vec::with_capacity(self.places.len().max(older.places.len())),
            bytes: Vec::with_capacity(self.bytes.len().max(older.bytes.len())),
        };
        joined.bytes.extend_from_slice(&self.bytes[..self.scalars]);
        joined.bytes.resize(joined.scalars, 0);
        xor(&mut joined.bytes, &older.bytes[..older.scalars]);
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

/// The content of a slot at one cut, while the slot itself goes on. A page is
/// here once a save has replaced it.
pub(super) struct Held<S: Stateful> {
    cut: Time,
    /// One value. It can be large, and inline it would double each slot, also
    /// one that holds nothing. A slice is copied straight to the heap; the
    /// argument of `Box::new` goes over the stack.
    scalars: Box<[S::Scalars]>,
    /// `None` for a page that was at its origin.
    pages: BTreeMap<Place, Option<Box<[u8]>>>,
}

impl<S: Stateful> Held<S> {
    pub(super) fn keep(&mut self, place: Place, image: &Image) {
        let page = || image.page(place.page).map(Into::into);
        self.pages.entry(place).or_insert_with(page);
    }
}

impl<S: Stateful> Slot<S> {
    /// Distinct pages stamped between the endpoints of the last successful
    /// undo capture, including equal writes. No count across a lineage change.
    #[cfg(any(test, feature = "rewind-bench"))]
    #[must_use]
    pub const fn undo_stamped(&self) -> Option<usize> {
        self.undo_stamped
    }

    /// Hold the present cut of the slot (ADR-0071 M2). Each later
    /// [`save`](super::save) still brings the slot to its own cut, but the next
    /// [`save_with_undo`] leads back to the held one, and [`Self::release`]
    /// returns to it. Nothing changes for an empty slot, and for one that holds
    /// a cut already.
    pub fn hold(&mut self) {
        if self.valid && self.held.is_none() {
            self.held = Some(Held {
                cut: self.cut,
                scalars: slice::from_ref(&self.scalars).into(),
                pages: BTreeMap::new(),
            });
        }
    }

    /// Return to the held cut, and hold nothing. The machine does not change;
    /// the next [`load`](super::load) copies what the saves had replaced.
    pub fn release(&mut self) {
        let Some(held) = self.held.take() else { return };
        for (Place { block, page }, old) in held.pages {
            let image = &mut self.blocks[block];
            image.origin[page] = old.is_none();
            if let Some(old) = old {
                image.data[page * PAGE..][..old.len()].copy_from_slice(&old);
            }
            image.back[page] = true;
        }
        self.scalars.clone_from(&held.scalars[0]);
        self.cut = held.cut;
        self.wire.clear();
    }

    /// Bytes of host memory that the held cut takes beside the slot.
    #[must_use]
    pub fn held_bytes(&self) -> usize {
        let Some(held) = &self.held else { return 0 };
        let pages = held.pages.values().flatten().map(|page| page.len());
        size_of_val(held.scalars.as_ref()) + held.scalars[0].heap_bytes() + pages.sum::<usize>()
    }
}

/// [`save`](super::save) into a slot that already holds a cut, with the way
/// back to that cut, or to the one that [`Slot::hold`] keeps. A page that was
/// written and is equal is not in the record. The slot then holds nothing.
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
    // Intermediate recovery saves advance the mirror's cursor. Count from
    // the older endpoint, even for a page written on both sides of a save.
    #[cfg(any(test, feature = "rewind-bench"))]
    let start = slot.undo_start;
    #[cfg(any(test, feature = "rewind-bench"))]
    let mut stamped = 0;
    let (to, mut bytes, kept) = match slot.held.take() {
        Some(held) => {
            let scalars = positional(&machine.sys, &held.scalars[0]);
            (held.cut, scalars, held.pages)
        }
        None => (slot.cut, slot.take_wire(&machine.sys), BTreeMap::new()),
    };
    let mut kept = kept.into_iter().peekable();
    machine.sys.save_scalars(&mut slot.scalars);
    slot.wire = positional(&machine.sys, &slot.scalars);
    bytes.resize(bytes.len().max(slot.wire.len()), 0);
    xor(&mut bytes, &slot.wire);
    bytes.reserve_exact(slot.record_len.saturating_sub(bytes.len()));
    let mut record = UndoRecord {
        from: machine.cut,
        to,
        schema: slot.schema,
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
            let place = Place { block, page };
            let kept = kept.next_if(|(kept, _)| *kept == place);
            if kept.is_none() && !back && incremental && stamp < synced {
                continue;
            }
            #[cfg(any(test, feature = "rewind-bench"))]
            {
                stamped += usize::from(stamp >= start.synced);
            }
            let new = b.page(page);
            let old = match &kept {
                Some((_, old)) => old.as_deref(),
                None => image.page(page),
            };
            let old = old.unwrap_or_else(|| origin(b.base.as_ref(), page, new.len()));
            if old != new {
                let differences = old.iter().zip(new).map(|(old, new)| old ^ new);
                record.bytes.extend(differences);
                record.places.push((place, new.len()));
            } else if kept.is_none() {
                continue;
            }
            image.origin[page] = stamp == 0;
            if !image.origin[page] {
                image.data[page * PAGE..][..new.len()].copy_from_slice(new);
            }
        }
    });
    #[cfg(any(test, feature = "rewind-bench"))]
    {
        slot.undo_stamped = start.matches(machine.lineage).then_some(stamped);
    }
    slot.record_len = record.bytes.len();
    slot.cut = machine.cut;
    slot.cursor = machine.advance();
    #[cfg(any(test, feature = "rewind-bench"))]
    {
        slot.undo_start = slot.cursor;
    }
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
/// layout, scalars that do not decode, and a slot that holds a cut and has gone
/// on from it. The slot is unchanged then.
pub fn undo<S: Stateful>(
    machine: &Synced<S>,
    slot: &mut Slot<S>,
    record: &UndoRecord,
) -> Result<(), StateError> {
    slot.check(machine)?;
    if !slot.valid || slot.cut != record.from || slot.held.is_some() {
        return Err(StateError::Envelope);
    }
    if slot.wire.is_empty() {
        slot.wire = positional(&machine.sys, &slot.scalars);
    }
    let mut wire = slot.wire.clone();
    if slot.schema != record.schema
        || wire.len() > record.scalars
        || (S::Scalars::FIXED_LEN.is_some() && wire.len() != record.scalars)
        || !record.whole()
    {
        return Err(StateError::Layout);
    }
    wire.resize(record.scalars, 0);
    xor(&mut wire, &record.bytes[..record.scalars]);
    for (place, bytes) in record.differences() {
        let image = slot.blocks.get(place.block).ok_or(StateError::Layout)?;
        if place.page >= image.origin.len() || image.page_len(place.page) != bytes.len() {
            return Err(StateError::Layout);
        }
    }
    let mut scalars = slot.scalars.clone();
    let mut padding = wire.as_slice();
    machine.sys.get_positional(&mut scalars, &mut padding)?;
    if padding.iter().any(|&byte| byte != 0) {
        return Err(StateError::Layout);
    }
    wire.truncate(wire.len() - padding.len());

    slot.scalars = scalars;
    slot.wire = wire;
    slot.cut = record.to;
    #[cfg(any(test, feature = "rewind-bench"))]
    {
        slot.undo_start = super::Cursor::default();
        slot.undo_stamped = None;
    }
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
