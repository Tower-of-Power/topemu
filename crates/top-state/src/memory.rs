// SPDX-License-Identifier: MPL-2.0
use crate::{Pod, Put, StateError, zeros};
use alloc::{boxed::Box, vec, vec::Vec};

pub const PAGE: usize = 4096;
const CELL: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MemId {
    pub path: [u8; 4],
    pub key: u8,
}

impl MemId {
    /// Checks the strict path-then-key order required by both state visitors.
    #[must_use]
    pub const fn ordered(ids: &[Self]) -> bool {
        let mut i = 0;
        while i < ids.len() {
            let id = ids[i];
            if id.key == 0 {
                return false;
            }
            if i > 0 {
                let prior = ids[i - 1];
                let a = u32::from_be_bytes(prior.path);
                let b = u32::from_be_bytes(id.path);
                if a > b || (a == b && prior.key >= id.key) {
                    return false;
                }
            }
            i += 1;
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MemClass {
    Volatile = 0,
    Durable = 1,
    MediaBacked = 2,
}

pub struct MemBlock {
    pub(crate) id: MemId,
    pub(crate) class: MemClass,
    pub(crate) data: Box<[u8]>,
    pub(crate) stamp: Box<[u64]>,
    pub(crate) sync: u64,
    base: Option<Box<[u8]>>,
}

impl MemBlock {
    /// Builds a zero-filled RAM block. Use `media_backed` to supply a patch base.
    #[must_use]
    pub fn new(id: MemId, class: MemClass, len: usize) -> Self {
        Self {
            id,
            class,
            data: vec![0; len].into_boxed_slice(),
            stamp: vec![1; len.div_ceil(PAGE)].into_boxed_slice(),
            sync: 1,
            base: None,
        }
    }

    #[must_use]
    pub fn media_backed(id: MemId, base: Box<[u8]>) -> Self {
        let mut block = Self::new(id, MemClass::MediaBacked, base.len());
        block.data.copy_from_slice(&base);
        block.base = Some(base);
        block
    }

    #[must_use]
    pub const fn id(&self) -> MemId {
        self.id
    }

    #[must_use]
    pub const fn class(&self) -> MemClass {
        self.class
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.data.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    #[must_use]
    pub fn get(&self, i: usize) -> Option<u8> {
        self.data.get(i).copied()
    }

    /// Writes one byte and stamps its page. Like every write below it
    /// returns `false`, changing nothing, when the range is outside the
    /// block: a chip passes a masked index, so that is a core bug and
    /// never guest-reachable (ADR-0003 §2.3). Zero length always succeeds.
    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn set(&mut self, i: usize, v: u8) -> bool {
        self.write(i, &[v])
    }

    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn set16(&mut self, i: usize, v: u16) -> bool {
        self.write(i, &v.to_be_bytes())
    }

    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn set16w(&mut self, word: usize, v: u16) -> bool {
        word.checked_mul(2).is_some_and(|i| self.set16(i, v))
    }

    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn set_lane(&mut self, word: usize, v: u16, upper: bool, lower: bool) -> bool {
        if !upper && !lower {
            return true;
        }
        let Some(i) = word.checked_mul(2) else {
            return false;
        };
        let [hi, lo] = v.to_be_bytes();
        match (upper, lower) {
            (true, true) => self.set16(i, v),
            (true, false) => self.set(i, hi),
            (false, true) => self.set(i + 1, lo),
            (false, false) => true,
        }
    }

    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn write(&mut self, at: usize, src: &[u8]) -> bool {
        self.update(at, src.len(), |dst| dst.copy_from_slice(src))
    }

    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn fill(&mut self, at: usize, len: usize, v: u8) -> bool {
        self.update(at, len, |dst| dst.fill(v))
    }

    /// Edit a checked byte range in place and stamp its pages.
    /// Like `write`, an out-of-range update leaves the block unchanged.
    #[must_use = "an out-of-range write is refused, and that is a core bug"]
    pub fn update(&mut self, at: usize, len: usize, op: impl FnOnce(&mut [u8])) -> bool {
        if len == 0 {
            return true;
        }
        let Some(end) = at.checked_add(len) else {
            return false;
        };
        let Some(bytes) = self.data.get_mut(at..end) else {
            return false;
        };
        self.stamp[at / PAGE..=(end - 1) / PAGE].fill(self.sync);
        op(bytes);
        true
    }

    /// Encodes the same bitmap and XOR cells used in positional snapshots,
    /// including their fixed-length padding. The caller binds the patch
    /// to the base image's identity before persisting it.
    #[must_use]
    pub fn export_media_patch(&self) -> Option<Vec<u8>> {
        self.base.as_ref()?;
        let mut output = PatchBytes(Vec::with_capacity(self.wire_len().ok()?));
        self.put(&mut output);
        Some(output.0)
    }

    /// Applies a canonical media patch after complete validation. The
    /// caller must first verify that it belongs to this block's base image.
    ///
    /// # Errors
    /// Returns a state error for a non-media block or an invalid patch.
    pub fn import_media_patch(&mut self, patch: &[u8]) -> Result<(), StateError> {
        if self.base.is_none() {
            return Err(StateError::Layout);
        }
        self.validate_wire(patch)?;
        self.import(patch);
        Ok(())
    }

    pub(crate) fn wire_len(&self) -> Result<usize, StateError> {
        if self.class != MemClass::MediaBacked {
            return Ok(self.len());
        }
        if self.base.is_none() {
            return Err(StateError::Layout);
        }
        self.len()
            .checked_add(self.bitmap_len())
            .ok_or(StateError::Layout)
    }

    fn bitmap_len(&self) -> usize {
        self.len().div_ceil(CELL).div_ceil(8)
    }

    pub(crate) fn put(&self, w: &mut impl Put) {
        let Some(base) = &self.base else {
            w.put(&self.data);
            return;
        };
        let written = self.put_patch(w, base);
        zeros(w, self.len() - written);
    }

    fn put_patch(&self, w: &mut impl Put, base: &[u8]) -> usize {
        let pairs = || self.data.chunks(CELL).zip(base.chunks(CELL));
        let mut changed = 0;
        for (index, (cell, original)) in pairs().enumerate() {
            let bit = index % 8;
            changed |= u8::from(cell != original) << bit;
            if bit == 7 || index + 1 == self.len().div_ceil(CELL) {
                w.put(&[changed]);
                changed = 0;
            }
        }
        let mut written = 0;
        for (cell, original) in pairs() {
            if cell != original {
                let mut xor = [0; CELL];
                for (result, (new, old)) in xor.iter_mut().zip(cell.iter().zip(original)) {
                    *result = new ^ old;
                }
                w.put(&xor[..cell.len()]);
                written += cell.len();
            }
        }
        written
    }

    pub(crate) fn put_file(&self, w: &mut impl Put) {
        self.id.key.put(w);
        (self.class as u8).put(w);
        // Synced::new checks the 32-bit bound.
        u32::try_from(self.len()).unwrap_or(u32::MAX).put(w);
        u8::from(self.base.is_some()).put(w);
        if let Some(base) = &self.base {
            self.put_patch(w, base);
            return;
        }
        for pages in self.data.chunks(PAGE * 8) {
            let mut bitmap = 0;
            for (bit, page) in pages.chunks(PAGE).enumerate() {
                bitmap |= u8::from(page.iter().any(|b| *b != 0)) << bit;
            }
            w.put(&[bitmap]);
        }
        for page in self.data.chunks(PAGE) {
            if page.iter().any(|b| *b != 0) {
                w.put(page);
            }
        }
    }

    pub(crate) fn validate_file(&self, mut wire: &[u8]) -> Result<(), crate::file::Error> {
        use crate::{Get, file::Error};
        let media = self.base.is_some();
        if Get::get(&mut wire)? != [self.id.key]
            || Get::get(&mut wire)? != [self.class as u8]
            || u32::from_be_bytes(Get::get(&mut wire)?) as usize != self.len()
            || Get::get(&mut wire)? != [u8::from(media)]
        {
            return Err(Error::Malformed);
        }
        let unit = if media { CELL } else { PAGE };
        let cells = self.len().div_ceil(unit);
        let (bits, mut data) = wire
            .split_at_checked(cells.div_ceil(8))
            .ok_or(Error::Malformed)?;
        if cells % 8 != 0 && bits.last().is_some_and(|last| last >> (cells % 8) != 0) {
            return Err(Error::Malformed);
        }
        for (i, cell) in self.data.chunks(unit).enumerate() {
            if bit_set(bits, i) {
                let (value, rest) = data.split_at_checked(cell.len()).ok_or(Error::Malformed)?;
                if value.iter().all(|b| *b == 0) {
                    return Err(Error::Malformed);
                }
                data = rest;
            }
        }
        if !data.is_empty() {
            return Err(Error::Malformed);
        }
        Ok(())
    }

    pub(crate) fn import_file(&mut self, wire: &[u8]) {
        let body = &wire[7..];
        if self.base.is_some() {
            self.import(body);
            return;
        }
        Self::expand_file(body, &mut self.data);
        self.stamp.fill(self.sync);
    }

    // Called after File framing has been validated. Semantic validation of
    // state carried by a block uses the same wire as Positional.
    pub(crate) fn file_wire<'a>(&self, wire: &'a [u8]) -> alloc::borrow::Cow<'a, [u8]> {
        let body = &wire[7..];
        if self.base.is_some() {
            return alloc::borrow::Cow::Borrowed(body);
        }
        let mut bytes = alloc::vec![0; self.len()];
        Self::expand_file(body, &mut bytes);
        alloc::borrow::Cow::Owned(bytes)
    }

    fn expand_file(body: &[u8], data: &mut [u8]) {
        let (bits, mut payload) = body.split_at(data.len().div_ceil(PAGE).div_ceil(8));
        for (i, page) in data.chunks_mut(PAGE).enumerate() {
            if bit_set(bits, i) {
                let (value, rest) = payload.split_at(page.len());
                page.copy_from_slice(value);
                payload = rest;
            } else {
                page.fill(0);
            }
        }
    }

    pub(crate) fn validate_wire(&self, wire: &[u8]) -> Result<(), StateError> {
        if wire.len() != self.wire_len()? {
            return Err(StateError::Layout);
        }
        if self.base.is_none() {
            return Ok(());
        }
        let (bitmap, mut payload) = wire.split_at(self.bitmap_len());
        let cells = self.len().div_ceil(CELL);
        if cells % 8 != 0 && bitmap.last().is_some_and(|last| last >> (cells % 8) != 0) {
            return Err(StateError::InvalidScalar);
        }
        for (index, cell) in self.data.chunks(CELL).enumerate() {
            if bit_set(bitmap, index) {
                let (xor, rest) = payload.split_at(cell.len());
                if xor.iter().all(|&byte| byte == 0) {
                    return Err(StateError::InvalidScalar);
                }
                payload = rest;
            }
        }
        if payload.iter().any(|&byte| byte != 0) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Commits a wire image that `validate_wire` accepted.
    pub(crate) fn import(&mut self, wire: &[u8]) {
        let Some(base) = &self.base else {
            let written = self.write(0, wire);
            debug_assert!(written, "validated block length");
            return;
        };
        let (bitmap, mut payload) = wire.split_at(self.bitmap_len());
        for (index, (cell, original)) in self
            .data
            .chunks_mut(CELL)
            .zip(base.chunks(CELL))
            .enumerate()
        {
            cell.copy_from_slice(original);
            if bit_set(bitmap, index) {
                let (xor, rest) = payload.split_at(cell.len());
                for (byte, diff) in cell.iter_mut().zip(xor) {
                    *byte ^= diff;
                }
                payload = rest;
            }
        }
        self.stamp.fill(self.sync);
    }
}

fn bit_set(bitmap: &[u8], index: usize) -> bool {
    bitmap[index / 8] & (1 << (index % 8)) != 0
}

struct PatchBytes(Vec<u8>);

impl Put for PatchBytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}
