// SPDX-License-Identifier: MPL-2.0
//! The floppy in the drive, with what the console wrote on it.
//!
//! # Rules
//!
//! 1. **Medium.** A floppy is known by the SHA-256 of its image, scheme 1 of
//!    ADR-0066. A state has that tag, or zeros for an empty drive. A state file
//!    loads only with the same floppy in the drive (ADR-0070 T2, T3 and §2.5),
//!    checked by `FileMachine::admits_file` with
//!    [`OTHER_FLOPPY`](crate::state::OTHER_FLOPPY). The tag is not part of the
//!    launch identity. On refusal the session reads the required tag from the
//!    decoded scalars and tells the player which floppy to insert or remove
//!    (ADR-0070 T3).
//! 2. **Writes.** They are in the state, as differences to the image
//!    (`top-floppy`, rule 11). The place for them is there without a floppy too,
//!    and then costs a file only its map of pages, 72 bytes (ADR-0071 O1).
//! 3. **Protection.** The image or the player protects a floppy. The switch is in
//!    the state of the drive, so a state brings its own.

use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_floppy::{FloppyDisk, FloppyImage, ImageError, Tracks};
use top_marty::floppy::Floppy;
use top_state::{MemId, Pod, StateError};

const WRITES: MemId = MemId {
    path: [8, 1, 0, 0],
    key: 1,
};

/// A floppy to put in the drive.
pub struct Disk {
    /// SHA-256 of the image, or zeros.
    tag: [u8; 32],
    pub(crate) place: FloppyDisk,
    pub(crate) protected: bool,
}

/// What a state has of the floppy beside the block of its writes.
#[derive(Clone, Copy, Pod)]
pub struct DiskScalars {
    #[id(1)]
    tag: [u8; 32],
    #[id(2)]
    tracks: Tracks,
}

impl Disk {
    /// A floppy as its image has it. `protected` is the switch of the player.
    #[must_use]
    pub fn new(image: FloppyImage, protected: bool) -> Self {
        Self {
            tag: Sha256::digest(image.bytes()).into(),
            place: FloppyDisk::new(WRITES, Some(image)),
            protected,
        }
    }

    pub(crate) fn none() -> Self {
        Self {
            tag: [0; 32],
            place: FloppyDisk::new(WRITES, None),
            protected: false,
        }
    }

    /// Put back what [`Self::writes`] gave for the same image.
    ///
    /// # Errors
    /// The bytes are no writes to this kind of floppy. Nothing changes then.
    pub fn put_back(&mut self, writes: &[u8]) -> Result<(), ImageError> {
        self.place.import(writes)
    }

    /// What was written since the image, or `None` if nothing was.
    #[must_use]
    pub fn writes(&self) -> Option<Vec<u8>> {
        self.place.changed().then(|| self.place.export())
    }

    /// The image, or `None` for an empty drive.
    #[must_use]
    pub const fn image(&self) -> Option<&FloppyImage> {
        self.place.image()
    }

    pub(crate) fn insert_into(&self, drive: &mut Floppy) {
        drive.insert(&self.place, self.protected);
    }

    pub(crate) const fn scalars(&self) -> DiskScalars {
        DiskScalars {
            tag: self.tag,
            tracks: *self.place.tracks(),
        }
    }

    pub(crate) const fn restore(&mut self, scalars: &DiskScalars) {
        self.place.restore(scalars.tracks);
    }

    /// Whether a state of the drive and its floppy fits the parts of this drive.
    pub(crate) fn fits(&self, drive: &Floppy, scalars: &DiskScalars) -> bool {
        drive.holds(&self.place) && (self.image().is_some() || scalars.tracks == Tracks::UNTOUCHED)
    }

    /// Identify a refusal that the player can resolve by changing the disk.
    pub(crate) fn check_tag(&self, scalars: &DiskScalars) -> Result<(), StateError> {
        if self.tag == scalars.tag {
            Ok(())
        } else {
            Err(StateError::IncompatibleOption(crate::state::OTHER_FLOPPY))
        }
    }
}

impl DiskScalars {
    pub(crate) fn medium(&self) -> Option<[u8; 32]> {
        (self.tag != [0; 32]).then_some(self.tag)
    }

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        self.tracks.validate()
    }
}

#[cfg(test)]
pub(crate) mod tests;
