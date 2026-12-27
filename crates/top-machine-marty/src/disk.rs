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
//! 4. **Save file.** The host keeps the player's switch and the rule 12
//!    differences together. The original D88 protection is part of the base
//!    image alone (ADR-0066 F2, F5). Whole tracks are for local copies only.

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
    /// None takes the player's switch from a save, initially off.
    protected: Option<bool>,
}

/// What a state has of the floppy beside the block of its writes.
#[derive(Clone, Copy, PartialEq, Eq, Pod)]
pub struct DiskScalars {
    #[id(1)]
    tag: [u8; 32],
    #[id(2)]
    tracks: Tracks,
}

impl From<FloppyImage> for Disk {
    fn from(image: FloppyImage) -> Self {
        Self {
            tag: Sha256::digest(image.bytes()).into(),
            place: FloppyDisk::new(WRITES, Some(image)),
            protected: None,
        }
    }
}

impl Disk {
    /// Largest possible family body in an ADR-0070 writes file.
    pub const MAX_PATCH: u32 = FloppyDisk::MAX_PATCH as u32;

    /// Mount with an explicit player switch. Use `Disk::from(image)` to
    /// inherit a saved switch at launch instead.
    #[must_use]
    pub fn new(image: FloppyImage, protected: bool) -> Self {
        Self {
            protected: Some(protected),
            ..Self::from(image)
        }
    }

    pub(crate) fn none() -> Self {
        Self {
            tag: [0; 32],
            place: FloppyDisk::new(WRITES, None),
            protected: None,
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

    /// Whether this disk already carries changes to the base image.
    #[must_use]
    pub fn has_writes(&self) -> bool {
        self.place.changed()
    }

    /// The player's switch, independent of protection in a D88 header.
    #[must_use]
    pub const fn protected(&self) -> bool {
        matches!(self.protected, Some(true))
    }

    /// Changes when a save might need a new patch, within this power cycle.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.place.revision()
    }

    /// Session image. The first byte goes in the envelope, the rest is
    /// the canonical XOR body.
    #[must_use]
    pub fn overlay(&self) -> Vec<u8> {
        let mut bytes = Vec::from([u8::from(self.protected())]);
        self.place.append_patch(&mut bytes);
        bytes
    }

    /// Load a verified base's overlay before inserting the disk. An explicit
    /// switch at launch wins over the one in the envelope.
    ///
    /// # Errors
    /// Invalid switch or track data leaves the disk unchanged.
    pub fn load_overlay(&mut self, bytes: &[u8]) -> Result<(), ImageError> {
        let [switch @ 0..=1, patch @ ..] = bytes else {
            return Err(ImageError::Inconsistent);
        };
        self.place.import_patch(patch)?;
        self.protected.get_or_insert(*switch != 0);
        Ok(())
    }

    /// The image, or `None` for an empty drive.
    #[must_use]
    pub const fn image(&self) -> Option<&FloppyImage> {
        self.place.image()
    }

    pub(crate) fn insert_into(&self, drive: &mut Floppy) {
        drive.insert(&self.place, self.protected());
    }

    pub(crate) const fn scalars(&self) -> DiskScalars {
        DiskScalars {
            tag: self.tag,
            tracks: *self.place.tracks(),
        }
    }

    pub(crate) fn restore(&mut self, scalars: &DiskScalars, floppy: &Floppy) {
        self.place.restore(scalars.tracks);
        // The drive saves the OR of the player's switch and the image flag.
        // Only a writable base lets us recover the switch from that signal.
        // Keep it with the disk for exports and the next power cycle.
        if self.image().is_some_and(|image| !image.protected()) {
            self.protected = Some(floppy.drive().protected);
        }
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
    pub(crate) const EMPTY: Self = Self {
        tag: [0; 32],
        tracks: Tracks::UNTOUCHED,
    };

    pub(crate) fn medium(&self) -> Option<[u8; 32]> {
        (self.tag != [0; 32]).then_some(self.tag)
    }

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        self.tracks.validate()
    }
}

#[cfg(test)]
pub(crate) mod tests;
