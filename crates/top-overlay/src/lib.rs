// SPDX-License-Identifier: MPL-2.0
//! Sector differences over a read-only base (ADR-0070 §2.6, W1 and W3–W6).
//!
//! 1. The pool holds the canonical body directly. Its big-endian header is
//!    sector size (u32), count (u64). Each record is an index (u64) followed
//!    by the bitwise XOR of the new and original sectors. Indices strictly
//!    increase.
//! 2. Restoring a sector to its original bytes frees its slot. Unused space
//!    is zero, so neither the body nor the backing pool records write order.
//! 3. The caller supplies one base sector at a time. Only the last one may
//!    be short. Its absent bytes count as zero.
//! 4. The family chooses the slot limit and handles a full pool as a failed
//!    guest write. The host binds the body to a base identity in the file.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

const HEADER: usize = 12;
const INDEX: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    Index,
    Length,
    Base,
    Full,
    InvalidBody,
    Allocation,
}

/// Limits shared by the working pool and the file reader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    base_size: u64,
    sector_size: u32,
    max_body: u32,
}

impl Geometry {
    /// # Errors
    /// Rejects empty media, zero sizes and pools too large for a save body.
    pub fn new(base_size: u64, sector_size: u32, slots: u32) -> Result<Self, Error> {
        if base_size == 0 || sector_size == 0 || slots == 0 {
            return Err(Error::Geometry);
        }
        let max_body = sector_size
            .checked_add(8)
            .and_then(|stride| stride.checked_mul(slots))
            .and_then(|records| records.checked_add(12))
            .ok_or(Error::Geometry)?;
        Ok(Self {
            base_size,
            sector_size,
            max_body,
        })
    }

    #[must_use]
    pub const fn base_size(self) -> u64 {
        self.base_size
    }

    #[must_use]
    pub const fn max_body(self) -> u32 {
        self.max_body
    }

    fn stride(self) -> usize {
        INDEX + self.sector_size as usize
    }

    fn count(self) -> u64 {
        self.base_size.div_ceil(u64::from(self.sector_size))
    }

    /// Check the entire body without allocating or consulting the base.
    ///
    /// # Errors
    /// Refuses a different geometry, excess records and noncanonical patches.
    pub fn validate(self, body: &[u8]) -> Result<(), Error> {
        let (header, records) = body
            .split_first_chunk::<HEADER>()
            .ok_or(Error::InvalidBody)?;
        let stride = self.stride();
        if body.len() > self.max_body as usize
            || header[..4] != self.sector_size.to_be_bytes()
            || records.len() % stride != 0
            || header[4..] != ((records.len() / stride) as u64).to_be_bytes()
        {
            return Err(Error::InvalidBody);
        }
        let mut previous = None;
        for record in records.chunks_exact(stride) {
            let index = record_index(record);
            if index >= self.count()
                || previous.is_some_and(|last| last >= index)
                || record[INDEX..].iter().all(|&byte| byte == 0)
            {
                return Err(Error::InvalidBody);
            }
            previous = Some(index);
        }
        Ok(())
    }

    fn base<'a>(
        self,
        index: u64,
        length: usize,
        read: impl FnOnce(u64) -> Option<&'a [u8]>,
    ) -> Result<&'a [u8], Error> {
        if index >= self.count() {
            return Err(Error::Index);
        }
        if length != self.sector_size as usize {
            return Err(Error::Length);
        }
        let size = u64::from(self.sector_size);
        let expected = size.min(self.base_size - index * size);
        read(index)
            .filter(|bytes| bytes.len() as u64 == expected)
            .ok_or(Error::Base)
    }
}

fn record_index(record: &[u8]) -> u64 {
    let mut bytes = [0; INDEX];
    bytes.copy_from_slice(&record[..INDEX]);
    u64::from_be_bytes(bytes)
}

/// Fixed storage allocated once. Reads, writes and loads allocate nothing.
pub struct SectorPool {
    geometry: Geometry,
    storage: Vec<u8>,
    used: usize,
}

impl SectorPool {
    /// # Errors
    /// Returns an allocation error if the fixed pool does not fit.
    pub fn new(geometry: Geometry) -> Result<Self, Error> {
        let mut storage = Vec::new();
        let size = geometry.max_body as usize;
        storage
            .try_reserve_exact(size)
            .map_err(|_| Error::Allocation)?;
        storage.resize(size, 0);
        storage[..4].copy_from_slice(&geometry.sector_size.to_be_bytes());
        Ok(Self {
            geometry,
            storage,
            used: HEADER,
        })
    }

    /// The canonical sector body, including its size and count.
    #[must_use]
    pub fn body(&self) -> &[u8] {
        &self.storage[..self.used]
    }

    /// # Errors
    /// A malformed body leaves the current pool unchanged.
    pub fn load(&mut self, body: &[u8]) -> Result<(), Error> {
        self.geometry.validate(body)?;
        self.storage[..self.used].fill(0);
        self.storage[..body.len()].copy_from_slice(body);
        self.used = body.len();
        Ok(())
    }

    // Lower bound in the sorted records, expressed as a byte offset.
    fn locate(&self, index: u64) -> (usize, bool) {
        let stride = self.geometry.stride();
        let mut low = 0;
        let mut high = (self.used - HEADER) / stride;
        while low < high {
            let mid = low + (high - low) / 2;
            let at = HEADER + mid * stride;
            match record_index(&self.storage[at..]).cmp(&index) {
                core::cmp::Ordering::Equal => return (at, true),
                core::cmp::Ordering::Less => low = mid + 1,
                core::cmp::Ordering::Greater => high = mid,
            }
        }
        (HEADER + low * stride, false)
    }

    /// Read one whole sector, applying its patch if present.
    ///
    /// # Errors
    /// A bad index, buffer size or base read leaves the output untouched.
    pub fn read<'a>(
        &self,
        index: u64,
        out: &mut [u8],
        read: impl FnOnce(u64) -> Option<&'a [u8]>,
    ) -> Result<(), Error> {
        let base = self.geometry.base(index, out.len(), read)?;
        out[..base.len()].copy_from_slice(base);
        out[base.len()..].fill(0);
        let (at, found) = self.locate(index);
        if found {
            for (byte, patch) in out.iter_mut().zip(&self.storage[at + INDEX..]) {
                *byte ^= patch;
            }
        }
        Ok(())
    }

    /// Replace a sector. Rewriting or freeing a slot works even in a full pool.
    ///
    /// # Errors
    /// A bad index, length, base read or exhausted pool leaves all slots intact.
    pub fn write<'a>(
        &mut self,
        index: u64,
        data: &[u8],
        read: impl FnOnce(u64) -> Option<&'a [u8]>,
    ) -> Result<(), Error> {
        let base = self.geometry.base(index, data.len(), read)?;
        let (at, found) = self.locate(index);
        let stride = self.geometry.stride();
        if data.starts_with(base) && data[base.len()..].iter().all(|&byte| byte == 0) {
            if !found {
                return Ok(());
            }
            self.storage.copy_within(at + stride..self.used, at);
            self.used -= stride;
            self.storage[self.used..self.used + stride].fill(0);
        } else {
            if !found {
                if self.used == self.storage.len() {
                    return Err(Error::Full);
                }
                self.storage.copy_within(at..self.used, at + stride);
                self.used += stride;
                self.storage[at..at + INDEX].copy_from_slice(&index.to_be_bytes());
            }
            let patch = &mut self.storage[at + INDEX..at + stride];
            patch.copy_from_slice(data);
            for (byte, original) in patch.iter_mut().zip(base) {
                *byte ^= original;
            }
        }
        let count = (self.used - HEADER) / stride;
        self.storage[4..HEADER].copy_from_slice(&(count as u64).to_be_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests;
