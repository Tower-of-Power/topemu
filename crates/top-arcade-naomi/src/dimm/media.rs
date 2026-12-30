// SPDX-License-Identifier: MPL-2.0
//! Path-free attachment boundary. Search order follows
//! `crates/top-content/src/arcade/mod.rs:523-549`. The host supplies
//! read-only, CRC-checking frame providers and verified CHD metadata.

use super::{Density, Error};
use crate::protection::MaterialId;
use alloc::collections::BTreeMap;
use top_disc::{CdMedia, MediaKind};
use top_gdrom::{HIGH_DENSITY_START_FAD, Identity};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Origin {
    Set,
    Parent,
    Root,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskId {
    pub region: u16,
    pub sha1: [u8; 20],
    pub parent_sha1: Option<[u8; 20]>,
    pub media_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug)]
pub struct Slot {
    pub id: DiskId,
    pub optional: bool,
}

pub struct Candidate {
    pub id: DiskId,
    pub origin: Origin,
    pub media: CdMedia,
}

/// An admitted disc retains its immutable provider for the entire mount.
#[derive(Clone)]
pub struct Disk {
    pub(super) id: DiskId,
    pub(super) media: CdMedia,
    pub(super) origin: Origin,
}

impl Disk {
    #[must_use]
    pub const fn origin(&self) -> Origin {
        self.origin
    }
}

/// Missing optional regions leave holes. An invalid higher priority file
/// shadows all lower priority copies, even if a lower copy is correct.
///
/// # Errors
/// Rejects duplicate regions, missing required discs, wrong parents,
/// mismatched identities and timelines without the GD density boundary.
pub fn resolve(
    slots: &[Slot],
    candidates: &[Candidate],
) -> Result<BTreeMap<u16, Option<Disk>>, Error> {
    let mut disks = BTreeMap::new();
    for slot in slots {
        let region = slot.id.region;
        if disks.contains_key(&region) {
            return Err(Error::DuplicateRegion(region));
        }
        let mut files = BTreeMap::new();
        for file in candidates.iter().filter(|c| c.id.region == region) {
            if files.insert(file.origin, file).is_some() {
                return Err(Error::DuplicateRegion(region));
            }
        }
        let disk = if let Some((_, file)) = files.first_key_value() {
            if file.id.parent_sha1 != slot.id.parent_sha1 {
                return Err(Error::WrongParent(region));
            }
            let media = &file.media;
            if file.id != slot.id
                || media.media_digest() != slot.id.media_digest
                || media.media_kind() != MediaKind::GdRom
                || !media.contains_frame(HIGH_DENSITY_START_FAD)
                || media.layout().and_then(|l| l.high_density_start_track()) != Some(3)
                || media.tracks().get(2).map(|t| t.index_one) != Some(HIGH_DENSITY_START_FAD)
            {
                return Err(Error::WrongDisk(region));
            }
            Some(Disk {
                id: file.id,
                origin: file.origin,
                media: media.clone(),
            })
        } else if slot.optional {
            None
        } else {
            return Err(Error::MissingDisk(region));
        };
        disks.insert(region, disk);
    }
    Ok(disks)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PicPart {
    Pic16C622A,
    Pic16C621A,
    Absent,
}

/// Authorised PIC and controller transaction boundary. The device owns
/// private material. Clones must be independent continuations. Each
/// successful exchange replaces input with authorised output in place.
/// A refusal never publishes input bytes. Reset cancels partial work.
pub trait Pic: Clone {
    fn part(&self) -> PicPart;
    fn verified_material(&self) -> Option<MaterialId>;
    fn valid(&self) -> bool;
    fn reset(&mut self);
    fn begin(&mut self, disk: DiskId, packet: &[u8; 12]) -> bool;
    fn exchange(&mut self, bytes: &mut [u8]) -> bool;
}

/// Board straps, externally reviewed identities and drive identification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub density: Density,
    pub disk: DiskId,
    pub firmware_sha256: [u8; 32],
    pub material: MaterialId,
    pub drive: Identity,
    pub cpu_mode: u32,
    pub cpu_version: u32,
}

impl Profile {
    pub(super) fn qualify(&self, pic: &impl Pic) -> Result<(), Error> {
        if pic.part() != PicPart::Pic16C622A {
            return Err(Error::WrongPic);
        }
        if pic.verified_material().ok_or(Error::MissingMaterial)? != self.material {
            return Err(Error::WrongMaterial);
        }
        if !pic.valid() {
            return Err(Error::DeviceFault);
        }
        Ok(())
    }
}
