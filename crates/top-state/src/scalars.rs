// SPDX-License-Identifier: MPL-2.0
//! Whole scalar snapshots. Fixed fields and individual section entries remain
//! `Copy`, fixed-width `Pod` values. Only the outer snapshot can own a section.

use crate::{Get, Pod, Put, StateError};
use alloc::vec::Vec;

/// Positional and File codecs and schemas for one complete scalar snapshot.
pub trait ScalarState: Clone + 'static {
    /// None for a length-prefixed section. Its owner supplies the live size
    /// through [`Stateful::positional_scalar_len`](crate::Stateful::positional_scalar_len).
    const FIXED_LEN: Option<usize>;
    fn write_scalars<W: Put>(&self, w: &mut W);
    /// # Errors
    /// Rejects truncated or noncanonical fields.
    fn read_scalars<R: Get>(&mut self, r: &mut R) -> Result<(), StateError>;
    fn describe_scalars<W: Put>(w: &mut W);
    fn describe_file_scalars<W: Put>(w: &mut W);
    fn file_len(&self) -> usize;
    fn write_file_scalars<W: Put>(&self, w: &mut W);
    /// # Errors
    /// Rejects invalid field headers, lengths or values.
    fn read_file_scalars<R: Get>(&mut self, r: &mut R) -> Result<(), StateError>;
    fn heap_bytes(&self) -> usize {
        0
    }
}

impl<T: Pod> ScalarState for T {
    const FIXED_LEN: Option<usize> = Some(T::WIRE_LEN);
    fn write_scalars<W: Put>(&self, w: &mut W) {
        self.put(w);
    }
    fn read_scalars<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.get(r)
    }
    fn describe_scalars<W: Put>(w: &mut W) {
        T::describe(w);
    }
    fn describe_file_scalars<W: Put>(w: &mut W) {
        T::describe_file(w);
    }
    fn file_len(&self) -> usize {
        T::FILE_LEN
    }
    fn write_file_scalars<W: Put>(&self, w: &mut W) {
        self.put_file(w);
    }
    fn read_file_scalars<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.get_file(r)
    }
}

/// A count followed by fixed-width positional entries in order.
pub fn put_section<T: Pod>(entries: &[T], w: &mut impl Put) {
    (entries.len() as u64).put(w);
    for entry in entries {
        entry.put(w);
    }
}

/// Read entries incrementally so an untrusted count cannot force an allocation.
///
/// # Errors
/// Rejects invalid entries, impossible lengths and truncated sections.
pub fn get_section<T: Pod + Default>(r: &mut impl Get) -> Result<Vec<T>, StateError> {
    let count = u64::from_be_bytes(r.get()?);
    if T::WIRE_LEN == 0 || count > (isize::MAX as u64) / T::WIRE_LEN as u64 {
        return Err(StateError::InvalidScalar);
    }
    let mut entries = Vec::new();
    for _ in 0..count {
        let mut entry = T::default();
        entry.get(r)?;
        entries.push(entry);
    }
    Ok(entries)
}
