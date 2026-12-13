// SPDX-License-Identifier: MPL-2.0
//! Immutable `LaserDisc` field codes. The host extracts these before admission.

use alloc::{boxed::Box, sync::Arc};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VbiField {
    A,
    B,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VbiEntry {
    pub field: VbiField,
    pub valid: bool,
    pub code: u32,
    pub stop: bool,
}

/// The two field results for one picture, in presentation order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PictureVbi {
    pub field_a: VbiEntry,
    pub field_b: VbiEntry,
}

/// Immutable resident VBI results for all QON pictures.
#[derive(Clone, Debug)]
pub struct VbiTable {
    pictures: Arc<[PictureVbi]>,
    digest: [u8; 32],
}

impl VbiTable {
    #[must_use]
    pub fn pictures(&self) -> &[PictureVbi] {
        &self.pictures
    }

    #[must_use]
    pub const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// Build the resident table and bind its canonical entries to an identity.
    #[must_use]
    pub fn new(pictures: Box<[PictureVbi]>) -> Self {
        let mut hash = Sha256::new();
        let mut field = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        field(b"mld-vbi-v1");
        field(&(pictures.len() as u64).to_le_bytes());
        for picture in &pictures {
            field(&picture.field_a.canonical_bytes());
            field(&picture.field_b.canonical_bytes());
        }
        Self {
            pictures: Arc::from(pictures),
            digest: hash.finalize().into(),
        }
    }
}

impl VbiEntry {
    fn canonical_bytes(self) -> [u8; 7] {
        let field = u8::from(self.field == VbiField::B);
        let [a, b, c, d] = self.code.to_le_bytes();
        [field, u8::from(self.valid), a, b, c, d, u8::from(self.stop)]
    }
}
