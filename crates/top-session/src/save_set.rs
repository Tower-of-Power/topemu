// SPDX-License-Identifier: MPL-2.0
//! Every save medium of a session, and what of it still has to reach the disk
//! (ADR-0070 §2.5 and §2.10).
//!
//! The session tells the set what the guest wrote. The runtime takes one write
//! after another out of it and says how each ended. Neither a file nor a time is
//! known here.
//!
//! # Rules
//!
//! 1. Bytes come from [`SaveSet::confirm`], which a session calls at a confirmed
//!    cut only (ADR-0003 §10), or from the player's own [`SaveSet::keep`]. A
//!    prediction is never offered.
//! 2. A medium has one write under way at a time. One that fails is offered
//!    again with the same bytes, and a newer image waits for it.
//! 3. A state of another time that brings other bytes detaches the medium
//!    ([`Lineage::Foreign`]). What the guest had saved before is still written.
//!    After that the file rests, and the guest goes on with bytes of its own.
//! 4. A sealed set has no way to a file: it offers nothing and keeps nothing.
//! 5. A unit is known by its tag, not by its socket. One that was taken out
//!    stays in the set with what still has to be written, and comes back with
//!    those bytes. The runtime lets it go when its file is closed
//!    ([`SaveSet::forget`]).
//! 6. An event that puts a unit in names its image by digest, and the bytes are
//!    on the shelf. Whatever leaves is put there too, so a replay without files
//!    finds it.

use alloc::{
    borrow::ToOwned,
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    vec::Vec,
};

use sha2::{Digest as _, Sha256};
use top_host_api::{DevicePath, SaveId, StateError};

use crate::persistence::WriteAck;

/// Which card it is, whatever socket it is in (ADR-0070 U5).
pub type UnitTag = [u8; 32];

/// SHA-256 of an image.
pub type ImageDigest = [u8; 32];

/// Images that the shelf keeps. The oldest makes room.
const SHELF: usize = 32;

/// A medium as its file knows it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SaveKey {
    /// One that stays where it is. For a socket that has a unit, every method
    /// takes it for the key of that unit.
    Place(SaveId),
    Unit(UnitTag),
}

impl From<SaveId> for SaveKey {
    fn from(id: SaveId) -> Self {
        Self::Place(id)
    }
}

/// How the machine came to a state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lineage {
    /// Back inside the session's own time: rewind, run-ahead or rollback. The
    /// next confirmed cut goes on from there.
    Retained,
    /// Any other state, even if its bytes happen to match.
    Foreign,
}

/// Why a medium no longer goes to its file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DetachReason {
    /// A state brought other save data.
    Loaded,
    /// Another process has the file.
    Locked,
    /// Somebody replaced the file while the session ran.
    Replaced,
    /// The file has a length or a format that does not fit, and the player
    /// started without it.
    Unfit,
}

/// Something to tell the player once.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SaveNotice {
    /// Where the medium is. A unit that has left was there last, and another can
    /// be there now.
    pub id: SaveId,
    pub detached: DetachReason,
}

/// One write for the runtime.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveOffer {
    pub key: SaveKey,
    /// Number of the write, for [`SaveSet::acknowledge`].
    pub write: u64,
    /// Confirmed revision of this write, matching [`Waiting::revision`] and
    /// [`SaveSet::revision`] when it was captured. A retried write or a
    /// pre-load flush after a foreign detach keeps its original revision so
    /// the runtime pairs it with the matching clock or sidecar snapshot.
    pub revision: u64,
    pub image: Arc<[u8]>,
    /// Non-ticking sidecar bytes captured at [`Self::revision`] (empty when
    /// the medium has no sidecar).
    pub sidecar: Arc<[u8]>,
    /// The player asked to keep these saves: back the file up and replace it,
    /// whatever it holds.
    pub keep: bool,
}

/// A medium with something to write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Waiting {
    pub key: SaveKey,
    /// Revision of the next write [`SaveSet::offer`] will yield. While a failed
    /// write is waiting to retry, this holds that pending write's revision
    /// rather than newer queued edits; otherwise it advances with each change
    /// of the image or sidecar.
    pub revision: u64,
    /// The unit is out of the machine: nothing more comes, so write it now.
    pub out: bool,
}

struct Pending {
    write: u64,
    revision: u64,
    image: Arc<[u8]>,
    sidecar: Arc<[u8]>,
    keep: bool,
    /// The runtime has it and has not answered.
    under_way: bool,
}

struct Detached {
    reason: DetachReason,
    image: Vec<u8>,
    sidecar: Vec<u8>,
}

struct Medium {
    /// Where it is, or was last.
    id: SaveId,
    /// What the file should hold: the last confirmed image while attached.
    wanted: Vec<u8>,
    /// Non-ticking sidecar bytes paired with `wanted` (empty when unused).
    wanted_sidecar: Vec<u8>,
    /// What the disk has confirmed. The first image, if there is no file.
    persisted: Arc<[u8]>,
    /// Non-ticking sidecar bytes confirmed on disk (empty when unused).
    persisted_sidecar: Arc<[u8]>,
    pending: Option<Pending>,
    /// The reason, and the image and sidecar of the guest since then.
    detached: Option<Detached>,
    /// A write is due although the image and sidecar are the same.
    touched: bool,
    keep: bool,
    revision: u64,
}

impl Medium {
    fn new(id: SaveId, image: &[u8], sidecar: &[u8]) -> Self {
        Self {
            id,
            wanted: image.to_vec(),
            wanted_sidecar: sidecar.to_vec(),
            persisted: image.into(),
            persisted_sidecar: sidecar.into(),
            pending: None,
            detached: None,
            touched: false,
            keep: false,
            revision: 0,
        }
    }

    fn due(&self) -> bool {
        match &self.pending {
            Some(pending) => !pending.under_way,
            None => {
                self.touched
                    || self.keep
                    || self.wanted[..] != self.persisted[..]
                    || self.wanted_sidecar[..] != self.persisted_sidecar[..]
            }
        }
    }

    fn image(&self) -> &[u8] {
        match &self.detached {
            Some(detached) => &detached.image,
            None => &self.wanted,
        }
    }

    fn sidecar(&self) -> &[u8] {
        match &self.detached {
            Some(detached) => &detached.sidecar,
            None => &self.wanted_sidecar,
        }
    }

    /// Takes a new image (and optional sidecar) for the file.
    fn want_parts(&mut self, image: &[u8], sidecar: Option<&[u8]>) {
        let mut changed = false;
        if self.wanted != image {
            image.clone_into(&mut self.wanted);
            changed = true;
        }
        if let Some(sidecar) = sidecar
            && self.wanted_sidecar != sidecar
        {
            sidecar.clone_into(&mut self.wanted_sidecar);
            changed = true;
        }
        if changed {
            self.revision += 1;
        }
    }
}

/// One for a session, whatever the number of media. An id that was never added
/// is a fault of the session and does nothing.
#[derive(Default)]
pub struct SaveSet {
    media: BTreeMap<SaveKey, Medium>,
    /// The unit in each socket that has one.
    sockets: BTreeMap<SaveId, UnitTag>,
    shelf: VecDeque<(ImageDigest, Arc<[u8]>)>,
    notices: VecDeque<SaveNotice>,
    writes: u64,
    sealed: bool,
}

impl SaveSet {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The set of a session that comes from a record: a movie, a netplay peer
    /// or a compared bench (ADR-0070 C6).
    #[must_use]
    pub fn sealed() -> Self {
        Self {
            sealed: true,
            ..Self::default()
        }
    }

    /// Adds a medium with the bytes that the machine started with: those of its
    /// file, or its first image. An unchanged first image makes no file.
    pub fn add(&mut self, id: SaveId, image: &[u8]) {
        self.add_with_sidecar(id, image, &[]);
    }

    /// Adds a medium with its starting memory image and non-ticking sidecar
    /// bytes (for example, battery-backed controller settings kept in the
    /// medium's `.rtc` file beside raw RAM, ADR-0070 §3.1).
    ///
    /// A medium registered with sidecar bytes should use the `*_with_sidecar`
    /// methods consistently (and conversely a medium registered with
    /// [`Self::add`] should not later pass non-empty bytes to
    /// [`Self::restored_with_sidecar`], which would see a mismatch against its
    /// empty sidecar).
    pub fn add_with_sidecar(&mut self, id: SaveId, image: &[u8], sidecar: &[u8]) {
        debug_assert!(self.unit(id).is_none(), "{id:?} has a unit");
        let old = self
            .media
            .insert(id.into(), Medium::new(id, image, sidecar));
        debug_assert!(old.is_none(), "{id:?} is in the set");
    }

    /// Puts a unit into a socket, at the start or while the machine runs. The
    /// image is what the machine gets: for a unit that the set still has, its
    /// newest one ([`Self::image`]). It goes on with what it still has to write.
    ///
    /// Returns `false` and changes nothing if the socket is taken, if this unit
    /// is in another socket, or if the set has a newer image of it.
    pub fn put_in(&mut self, id: SaveId, unit: UnitTag, image: &[u8]) -> bool {
        let free = self
            .sockets
            .iter()
            .all(|(&at, &tag)| (at == id) == (tag == unit));
        let known = self.media.get(&SaveKey::Unit(unit));
        if !free
            || self.media.contains_key(&SaveKey::Place(id))
            || known.is_some_and(|medium| medium.image() != image)
        {
            return false;
        }
        self.sockets.insert(id, unit);
        let medium = self
            .media
            .entry(SaveKey::Unit(unit))
            .or_insert_with(|| Medium::new(id, image, &[]));
        medium.id = id;
        true
    }

    /// Takes out the unit of a socket. Its last confirmed image is its last one,
    /// so the caller confirms first. It goes to the shelf, and what the file does
    /// not have waits as [`Waiting::out`]. `None` if the socket is empty.
    pub fn take_out(&mut self, id: SaveId) -> Option<UnitTag> {
        let unit = self.sockets.remove(&id)?;
        if let Some(medium) = self.media.get(&SaveKey::Unit(unit)) {
            let image = medium.image().into();
            self.shelve(image);
        }
        Some(unit)
    }

    /// The unit in a socket.
    #[must_use]
    pub fn unit(&self, id: SaveId) -> Option<UnitTag> {
        self.sockets.get(&id).copied()
    }

    /// The socket of an attached unit. Never use a removed card's last
    /// socket to read the clock of its replacement.
    #[must_use]
    pub fn socket_of(&self, unit: UnitTag) -> Option<SaveId> {
        self.sockets
            .iter()
            .find_map(|(&id, &tag)| (tag == unit).then_some(id))
    }

    /// Whether a unit is in the socket at this path.
    #[must_use]
    pub fn has_unit(&self, at: DevicePath) -> bool {
        self.sockets.keys().any(|id| id.at == at)
    }

    /// Compares the units that a state was saved with to those that are in the
    /// sockets now. The state names every socket of the machine, with `None` for
    /// an empty one. A load asks before it changes anything (ADR-0070 T3).
    ///
    /// # Errors
    /// Names the first socket that differs, and what the state had there.
    pub fn same_units(
        &self,
        state: impl IntoIterator<Item = (SaveId, Option<UnitTag>)>,
    ) -> Result<(), StateError> {
        for (id, unit) in state {
            if self.unit(id) != unit {
                return Err(StateError::OtherUnit { at: id.at, unit });
            }
        }
        Ok(())
    }

    /// Lets go of a unit whose file is closed. From then on the file is the only
    /// place that knows its bytes, because another machine can have the unit.
    /// Returns `false` for one that the set does not have, that is in a socket or
    /// has something to write, and for a detached one: only the session has its
    /// bytes.
    pub fn forget(&mut self, unit: UnitTag) -> bool {
        let key = SaveKey::Unit(unit);
        let out = !self.sockets.values().any(|&tag| tag == unit);
        let rests = |medium: &Medium| {
            self.sealed || medium.pending.is_none() && !medium.due() && medium.detached.is_none()
        };
        if out && self.media.get(&key).is_some_and(rests) {
            self.media.remove(&key);
            true
        } else {
            false
        }
    }

    /// Lays an image ready for an event that names it by the returned digest.
    pub fn shelve(&mut self, image: Arc<[u8]>) -> ImageDigest {
        let digest = Sha256::digest(&image).into();
        self.shelf.retain(|(other, _)| *other != digest);
        if self.shelf.len() == SHELF {
            self.shelf.pop_front();
        }
        self.shelf.push_back((digest, image));
        digest
    }

    /// The image with this digest, if it is on the shelf.
    #[must_use]
    pub fn shelved(&self, digest: &ImageDigest) -> Option<Arc<[u8]>> {
        let (_, image) = self.shelf.iter().find(|(other, _)| other == digest)?;
        Some(Arc::clone(image))
    }

    /// The key under which the medium is kept.
    fn key(&self, key: SaveKey) -> SaveKey {
        match key {
            SaveKey::Place(id) => self.unit(id).map_or(key, SaveKey::Unit),
            SaveKey::Unit(_) => key,
        }
    }

    fn get(&self, key: impl Into<SaveKey>) -> Option<&Medium> {
        self.media.get(&self.key(key.into()))
    }

    fn get_mut(&mut self, key: impl Into<SaveKey>) -> Option<&mut Medium> {
        let key = self.key(key.into());
        self.media.get_mut(&key)
    }

    /// Takes what the guest has written, at a confirmed cut only.
    pub fn confirm(&mut self, id: SaveId, image: &[u8]) {
        self.confirm_parts(id, image, None);
    }

    /// Takes what the guest has written to both the memory image and its
    /// non-ticking sidecar bytes, at a confirmed cut only.
    pub fn confirm_with_sidecar(&mut self, id: SaveId, image: &[u8], sidecar: &[u8]) {
        self.confirm_parts(id, image, Some(sidecar));
    }

    fn confirm_parts(&mut self, id: SaveId, image: &[u8], sidecar: Option<&[u8]>) {
        let Some(medium) = self.get_mut(id) else {
            debug_assert!(false, "{id:?} is not in the set");
            return;
        };
        match &mut medium.detached {
            Some(detached) => {
                if detached.image != image {
                    image.clone_into(&mut detached.image);
                }
                if let Some(sidecar) = sidecar
                    && detached.sidecar != sidecar
                {
                    sidecar.clone_into(&mut detached.sidecar);
                }
            }
            None => medium.want_parts(image, sidecar),
        }
    }

    /// Asks for a write although the memory is the same: the guest wrote the
    /// clock that shares its battery (ADR-0070 C4). At a confirmed cut only.
    pub fn touch(&mut self, id: SaveId) {
        if let Some(medium) = self.get_mut(id)
            && medium.detached.is_none()
        {
            medium.touched = true;
            medium.revision += 1;
        }
    }

    /// Says that the machine went to a state in which the medium has these
    /// bytes. A [`Lineage::Foreign`] one with other bytes than the last
    /// confirmed ones detaches it.
    pub fn restored(&mut self, id: SaveId, image: &[u8], lineage: Lineage) {
        self.restored_parts(id, image, None, false, lineage);
    }

    /// A clock beside the memory belongs to the same medium. Its state can
    /// differ even on a board whose memory image is empty (ADR-0070 C8).
    pub(crate) fn restored_with_clock(
        &mut self,
        id: SaveId,
        image: &[u8],
        lineage: Lineage,
        clock_changed: bool,
    ) {
        self.restored_parts(id, image, None, clock_changed, lineage);
    }

    /// Says that the machine went to a state in which the medium has these
    /// memory bytes and non-ticking sidecar bytes. A [`Lineage::Foreign`] load
    /// whose memory or sidecar differs from the last confirmed state detaches
    /// the medium, preventing a sidecar-only divergence from overwriting the
    /// host file.
    ///
    /// Use this only on media registered with [`Self::add_with_sidecar`] (or
    /// when passing an empty sidecar slice), so a non-empty sidecar is not
    /// compared against an empty default sidecar.
    pub fn restored_with_sidecar(
        &mut self,
        id: SaveId,
        image: &[u8],
        sidecar: &[u8],
        lineage: Lineage,
    ) {
        self.restored_parts(id, image, Some(sidecar), false, lineage);
    }

    fn restored_parts(
        &mut self,
        id: SaveId,
        image: &[u8],
        sidecar: Option<&[u8]>,
        clock_changed: bool,
        lineage: Lineage,
    ) {
        if lineage == Lineage::Retained {
            return;
        }
        let sealed = self.sealed;
        let Some(medium) = self.get_mut(id) else {
            debug_assert!(false, "{id:?} is not in the set");
            return;
        };
        let same_image = medium.image() == image;
        let same_sidecar = sidecar.is_none_or(|bytes| medium.sidecar() == bytes);
        if !clock_changed && same_image && same_sidecar {
            return;
        }
        if let Some(detached) = &mut medium.detached {
            image.clone_into(&mut detached.image);
            if let Some(bytes) = sidecar {
                bytes.clone_into(&mut detached.sidecar);
            }
        } else if sealed {
            medium.want_parts(image, sidecar);
        } else {
            let detached_sidecar =
                sidecar.map_or_else(|| medium.wanted_sidecar.clone(), ToOwned::to_owned);
            medium.detached = Some(Detached {
                reason: DetachReason::Loaded,
                image: image.to_vec(),
                sidecar: detached_sidecar,
            });
            self.notices.push_back(SaveNotice {
                id,
                detached: DetachReason::Loaded,
            });
        }
    }

    /// The media with something to write, and a number that changes with each
    /// change. The runtime waits until it rests, unless the unit is out
    /// (ADR-0070 B2).
    pub fn waiting(&self) -> impl Iterator<Item = Waiting> {
        self.media
            .iter()
            .filter(|(_, medium)| !self.sealed && medium.due())
            .map(|(&key, medium)| Waiting {
                key,
                revision: medium
                    .pending
                    .as_ref()
                    .map_or(medium.revision, |pending| pending.revision),
                out: matches!(key, SaveKey::Unit(tag) if self.unit(medium.id) != Some(tag)),
            })
    }

    /// Takes the next write of a medium. Its image does not change any more.
    /// `None` if nothing is due, one is under way or the set is sealed.
    pub fn offer(&mut self, key: impl Into<SaveKey>) -> Option<SaveOffer> {
        if self.sealed {
            return None;
        }
        let key = self.key(key.into());
        let medium = self.media.get_mut(&key).filter(|medium| medium.due())?;
        let pending = medium.pending.get_or_insert_with(|| {
            self.writes += 1;
            medium.touched = false;
            Pending {
                write: self.writes,
                revision: medium.revision,
                image: medium.wanted.as_slice().into(),
                sidecar: medium.wanted_sidecar.as_slice().into(),
                keep: core::mem::take(&mut medium.keep),
                under_way: true,
            }
        });
        pending.under_way = true;
        Some(SaveOffer {
            key,
            write: pending.write,
            revision: pending.revision,
            image: Arc::clone(&pending.image),
            sidecar: Arc::clone(&pending.sidecar),
            keep: pending.keep,
        })
    }

    /// Says how a write ended. An answer to another write does nothing.
    pub fn acknowledge(&mut self, key: impl Into<SaveKey>, write: u64, ack: WriteAck) {
        let Some(medium) = self.get_mut(key) else {
            return;
        };
        if ack == WriteAck::Complete {
            if let Some(pending) = medium.pending.take_if(|pending| pending.write == write) {
                medium.persisted = pending.image;
                medium.persisted_sidecar = pending.sidecar;
            }
        } else if let Some(pending) = &mut medium.pending
            && pending.write == write
        {
            pending.under_way = false;
        }
    }

    /// Says that the file is not the medium's any more. Nothing goes to it from
    /// now on, not even what waits. For a state use [`Self::restored`].
    pub fn detach(&mut self, key: impl Into<SaveKey>, why: DetachReason) {
        let key = key.into();
        let sealed = self.sealed;
        let Some(medium) = self.get_mut(key) else {
            debug_assert!(false, "{key:?} is not in the set");
            return;
        };
        let id = medium.id;
        let before = medium.detached.as_ref().map(|detached| detached.reason);
        let image = medium.image().to_vec();
        let sidecar = medium.sidecar().to_vec();
        medium.wanted = medium.persisted.to_vec();
        medium.wanted_sidecar = medium.persisted_sidecar.to_vec();
        medium.pending = None;
        medium.touched = false;
        medium.keep = false;
        medium.revision += 1;
        medium.detached = Some(Detached {
            reason: why,
            image,
            sidecar,
        });
        if !sealed && before != Some(why) {
            self.notices.push_back(SaveNotice { id, detached: why });
        }
    }

    /// Why the medium does not go to its file. `None` while it does.
    #[must_use]
    pub fn detached(&self, key: impl Into<SaveKey>) -> Option<DetachReason> {
        Some(self.get(key)?.detached.as_ref()?.reason)
    }

    /// *Keep these saves*: the medium takes these bytes and goes to its file
    /// again. When re-attaching a detached medium, it inherits the detached
    /// copy's non-ticking sidecar bytes (use [`Self::keep_with_sidecar`] to
    /// supply explicit sidecar bytes). A write that failed gives way to it. The
    /// caller has the file's lock. Returns `false` for a sealed set and for an
    /// unknown medium.
    pub fn keep(&mut self, id: SaveId, image: &[u8]) -> bool {
        self.keep_parts(id, image, None)
    }

    /// *Keep these saves* with explicit non-ticking sidecar bytes.
    pub fn keep_with_sidecar(&mut self, id: SaveId, image: &[u8], sidecar: &[u8]) -> bool {
        self.keep_parts(id, image, Some(sidecar))
    }

    fn keep_parts(&mut self, id: SaveId, image: &[u8], sidecar: Option<&[u8]>) -> bool {
        if self.sealed {
            return false;
        }
        let Some(medium) = self.get_mut(id) else {
            return false;
        };
        let detached = medium.detached.take();
        medium.pending.take_if(|pending| !pending.under_way);
        medium.keep = true;
        let next_sidecar = sidecar.or_else(|| detached.as_ref().map(|d| d.sidecar.as_slice()));
        let before = medium.revision;
        medium.want_parts(image, next_sidecar);
        // Keeping identical bytes still forces a write and needs a fresh revision.
        if medium.revision == before {
            medium.revision += 1;
        }
        true
    }

    /// The last confirmed image, for an export.
    #[must_use]
    pub fn image(&self, key: impl Into<SaveKey>) -> Option<&[u8]> {
        self.get(key).map(Medium::image)
    }

    /// The last confirmed non-ticking sidecar bytes (empty when unused).
    #[must_use]
    pub fn sidecar(&self, key: impl Into<SaveKey>) -> Option<&[u8]> {
        self.get(key).map(Medium::sidecar)
    }

    /// Revision of the current target image for disk writes.
    #[must_use]
    pub fn revision(&self, key: impl Into<SaveKey>) -> Option<u64> {
        self.get(key).map(|medium| medium.revision)
    }

    /// Revision of an in-flight or waiting retry write, if one exists.
    #[must_use]
    pub fn pending_revision(&self, key: impl Into<SaveKey>) -> Option<u64> {
        self.get(key)?
            .pending
            .as_ref()
            .map(|pending| pending.revision)
    }

    pub fn take_notice(&mut self) -> Option<SaveNotice> {
        self.notices.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    const FLASH: SaveId = SaveId {
        console: 0,
        decl: 0,
        at: DevicePath::CONSOLE,
    };

    fn card(port: u8) -> SaveId {
        SaveId {
            console: 0,
            decl: 1,
            at: DevicePath::port(port.into()),
        }
    }

    fn set() -> SaveSet {
        let mut set = SaveSet::new();
        set.add(FLASH, &[0; 4]);
        set
    }

    fn write(set: &mut SaveSet, key: impl Into<SaveKey>) -> Option<(Vec<u8>, bool)> {
        let offer = set.offer(key)?;
        set.acknowledge(offer.key, offer.write, WriteAck::Complete);
        Some((offer.image.to_vec(), offer.keep))
    }

    #[test]
    fn only_a_changed_image_is_written_and_only_once() {
        let mut set = set();
        set.confirm(FLASH, &[0; 4]);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.offer(FLASH), None);
        set.confirm(FLASH, &[1; 4]);
        let offer = set.offer(FLASH).unwrap();
        assert_eq!(offer.image[..], [1; 4]);
        assert!(!offer.keep);
        // One is under way.
        set.confirm(FLASH, &[2; 4]);
        assert_eq!(set.offer(FLASH), None);
        set.acknowledge(FLASH, offer.write, WriteAck::Complete);
        let next = set.offer(FLASH).unwrap();
        assert_eq!(next.image[..], [2; 4]);
        set.acknowledge(FLASH, next.write, WriteAck::Complete);
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn a_failed_write_comes_again_with_the_same_bytes() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let first = set.offer(FLASH).unwrap();
        set.confirm(FLASH, &[2; 4]);
        set.acknowledge(FLASH, first.write + 1, WriteAck::Incomplete);
        assert_eq!(set.offer(FLASH), None, "an answer to another write");
        set.acknowledge(FLASH, first.write, WriteAck::Incomplete);
        assert_eq!(set.offer(FLASH), Some(first.clone()));
        set.acknowledge(FLASH, first.write, WriteAck::Complete);
        assert_eq!(write(&mut set, FLASH), Some((vec![2; 4], false)));
    }

    #[test]
    fn a_change_moves_the_number_and_a_rest_does_not() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let before: Vec<_> = set.waiting().collect();
        set.confirm(FLASH, &[1; 4]);
        assert!(set.waiting().eq(before.iter().copied()));
        set.confirm(FLASH, &[2; 4]);
        assert!(set.waiting().ne(before));
        // Back to what the disk has: nothing to write.
        set.confirm(FLASH, &[0; 4]);
        assert_eq!(set.waiting().count(), 0);
    }

    #[test]
    fn a_guest_write_to_the_clock_is_a_write() {
        let mut set = set();
        set.touch(FLASH);
        assert_eq!(set.waiting().count(), 1);
        assert_eq!(write(&mut set, FLASH), Some((vec![0; 4], false)));
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn a_rewind_keeps_the_file_and_offers_no_prediction() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        set.restored(FLASH, &[9; 4], Lineage::Retained);
        assert_eq!(set.detached(FLASH), None);
        assert_eq!(write(&mut set, FLASH), Some((vec![1; 4], false)));
        set.confirm(FLASH, &[3; 4]);
        assert_eq!(write(&mut set, FLASH), Some((vec![3; 4], false)));
        assert_eq!(set.take_notice(), None);
    }

    #[test]
    fn a_state_with_other_bytes_detaches_and_what_was_saved_is_written() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        set.restored(FLASH, &[1; 4], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), None, "the same bytes");
        set.restored(FLASH, &[7; 4], Lineage::Foreign);
        set.restored(FLASH, &[8; 4], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), Some(DetachReason::Loaded));
        let notice = SaveNotice {
            id: FLASH,
            detached: DetachReason::Loaded,
        };
        assert_eq!(set.take_notice(), Some(notice));
        assert_eq!(set.take_notice(), None, "told once");

        set.confirm(FLASH, &[9; 4]);
        set.touch(FLASH);
        assert_eq!(write(&mut set, FLASH), Some((vec![1; 4], false)));
        assert_eq!(set.offer(FLASH), None);
        assert_eq!(set.image(FLASH), Some(&[9; 4][..]));

        assert!(set.keep(FLASH, &[9; 4]));
        assert_eq!(set.detached(FLASH), None);
        assert_eq!(write(&mut set, FLASH), Some((vec![9; 4], true)));
        set.confirm(FLASH, &[10; 4]);
        assert_eq!(write(&mut set, FLASH), Some((vec![10; 4], false)));
    }

    #[test]
    fn keeping_what_the_file_should_hold_still_writes_it() {
        let mut set = set();
        set.detach(FLASH, DetachReason::Replaced);
        assert!(set.keep(FLASH, &[0; 4]));
        assert_eq!(write(&mut set, FLASH), Some((vec![0; 4], true)));
    }

    #[test]
    fn a_file_that_is_lost_gets_nothing_more() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let offer = set.offer(FLASH).unwrap();
        set.detach(FLASH, DetachReason::Replaced);
        set.acknowledge(FLASH, offer.write, WriteAck::Incomplete);
        assert_eq!(set.offer(FLASH), None);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.image(FLASH), Some(&[1; 4][..]));
        assert_eq!(set.detached(FLASH), Some(DetachReason::Replaced));
    }

    #[test]
    fn a_load_does_not_stop_a_write_that_is_under_way() {
        for ack in [WriteAck::Complete, WriteAck::Incomplete] {
            let mut set = set();
            set.confirm(FLASH, &[1; 4]);
            let offer = set.offer(FLASH).unwrap();
            set.restored(FLASH, &[7; 4], Lineage::Foreign);
            assert_eq!(set.offer(FLASH), None);
            set.acknowledge(FLASH, offer.write, ack);
            let again = (ack == WriteAck::Incomplete).then_some((vec![1; 4], false));
            assert_eq!(write(&mut set, FLASH), again);
            assert_eq!(set.offer(FLASH), None);
            assert_eq!(set.image(FLASH), Some(&[7; 4][..]));
        }
    }

    #[test]
    fn keeping_waits_for_a_write_and_replaces_a_failed_one() {
        let mut set = set();
        set.confirm(FLASH, &[1; 4]);
        let offer = set.offer(FLASH).unwrap();
        assert!(set.keep(FLASH, &[5; 4]));
        assert_eq!(set.offer(FLASH), None, "one is under way");
        set.acknowledge(FLASH, offer.write, WriteAck::Complete);
        assert_eq!(write(&mut set, FLASH), Some((vec![5; 4], true)));

        set.confirm(FLASH, &[6; 4]);
        let offer = set.offer(FLASH).unwrap();
        set.acknowledge(FLASH, offer.write, WriteAck::Incomplete);
        set.restored(FLASH, &[7; 4], Lineage::Foreign);
        assert!(set.keep(FLASH, &[7; 4]));
        assert_eq!(write(&mut set, FLASH), Some((vec![7; 4], true)));
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn each_reason_is_told_once() {
        let mut set = set();
        set.restored(FLASH, &[7; 4], Lineage::Foreign);
        for why in [DetachReason::Replaced, DetachReason::Replaced] {
            set.detach(FLASH, why);
        }
        for detached in [DetachReason::Loaded, DetachReason::Replaced] {
            let id = FLASH;
            assert_eq!(set.take_notice(), Some(SaveNotice { id, detached }));
        }
        assert_eq!(set.take_notice(), None);
    }

    #[test]
    fn ten_media_go_their_own_ways() {
        let mut set = set();
        for port in 0..9 {
            set.add(card(port), &[0; 2]);
        }
        set.confirm(FLASH, &[1; 4]);
        for port in 0..9 {
            // The length of a medium can change.
            set.confirm(card(port), &vec![1; usize::from(port) + 1]);
        }
        set.restored(card(3), &[5; 2], Lineage::Foreign);
        let waiting: Vec<_> = set.waiting().map(|waiting| waiting.key).collect();
        assert_eq!(waiting.len(), 10);
        let offers: Vec<_> = waiting
            .into_iter()
            .map(|key| set.offer(key).unwrap())
            .collect();
        for offer in &offers {
            let ack = if offer.key == card(5).into() {
                WriteAck::Incomplete
            } else {
                WriteAck::Complete
            };
            set.acknowledge(offer.key, offer.write, ack);
        }
        assert!(
            set.waiting()
                .map(|waiting| waiting.key)
                .eq([card(5).into()])
        );
        assert_eq!(set.offer(card(5)).unwrap().image[..], [1; 6]);
        assert_eq!(set.detached(card(3)), Some(DetachReason::Loaded));
        assert_eq!(set.detached(card(4)), None);
    }

    const RED: UnitTag = [1; 32];
    const BLUE: UnitTag = [2; 32];

    #[test]
    fn a_unit_that_leaves_is_written_and_another_takes_its_socket() {
        let mut set = set();
        assert!(set.put_in(card(2), RED, &[0; 2]));
        assert_eq!(set.waiting().count(), 0, "a new unit is not a change");
        set.confirm(card(2), &[1; 2]);
        assert!(!set.waiting().any(|waiting| waiting.out));
        assert_eq!(set.take_out(card(2)), Some(RED));
        assert_eq!((set.take_out(card(2)), set.unit(card(2))), (None, None));
        assert!(set.put_in(card(2), BLUE, &[5; 2]));
        set.confirm(card(2), &[6; 2]);

        let waiting: Vec<_> = set
            .waiting()
            .map(|waiting| (waiting.key, waiting.out))
            .collect();
        let (red, blue) = (SaveKey::Unit(RED), SaveKey::Unit(BLUE));
        assert_eq!(waiting, [(red, true), (blue, false)]);
        assert_eq!(write(&mut set, red), Some((vec![1; 2], false)));
        assert_eq!(write(&mut set, card(2)), Some((vec![6; 2], false)));
        assert_eq!(set.waiting().count(), 0);
    }

    #[test]
    fn a_unit_comes_back_with_its_newest_bytes_and_its_open_write() {
        let mut set = set();
        assert!(set.put_in(card(2), RED, &[0; 2]));
        set.confirm(card(2), &[1; 2]);
        let offer = set.offer(card(2)).unwrap();
        set.confirm(card(2), &[2; 2]);
        set.take_out(card(2));
        // The other slot, as a player would.
        let newest = set.image(SaveKey::Unit(RED)).unwrap().to_vec();
        assert_eq!(newest, [2; 2]);
        assert!(!set.put_in(card(3), RED, &[1; 2]), "an older image");
        assert_eq!(set.image(SaveKey::Unit(RED)), Some(&newest[..]));
        assert!(set.put_in(card(3), RED, &newest));
        assert_eq!(set.offer(card(3)), None, "one is under way");
        set.acknowledge(offer.key, offer.write, WriteAck::Complete);
        assert_eq!(write(&mut set, card(3)), Some((vec![2; 2], false)));
        assert_eq!(set.image(card(2)), None);
    }

    #[test]
    fn a_write_that_fails_after_the_unit_left_follows_it() {
        let mut set = set();
        assert!(set.put_in(card(2), RED, &[0; 2]));
        set.confirm(card(2), &[1; 2]);
        let offer = set.offer(card(2)).unwrap();
        set.take_out(card(2));
        assert!(set.put_in(card(2), BLUE, &[5; 2]));
        set.acknowledge(offer.key, offer.write, WriteAck::Incomplete);
        assert!(set.waiting().eq([Waiting {
            key: SaveKey::Unit(RED),
            revision: 1,
            out: true,
        }]));
        assert!(set.put_in(card(3), RED, &[1; 2]));
        assert_eq!(write(&mut set, card(3)), Some((vec![1; 2], false)));
        assert_eq!(set.offer(card(2)), None);
    }

    #[test]
    fn a_unit_is_in_one_socket_and_a_socket_has_one_unit() {
        let mut set = set();
        set.add(card(0), &[0; 2]);
        assert!(set.put_in(card(2), RED, &[1; 2]));
        assert!(!set.put_in(card(3), RED, &[1; 2]));
        assert!(!set.put_in(card(2), BLUE, &[1; 2]));
        assert!(
            !set.put_in(card(0), BLUE, &[1; 2]),
            "not a socket for units"
        );
        assert_eq!(set.unit(card(2)), Some(RED));
        assert_eq!(set.unit(card(3)), None);
        // What was refused changed nothing.
        assert_eq!(set.image(card(0)), Some(&[0; 2][..]));
        assert_eq!(set.waiting().count(), 0);
        // A rollback repeats the event.
        assert!(set.put_in(card(2), RED, &[1; 2]));
    }

    #[test]
    fn a_unit_is_forgotten_only_when_it_is_out_and_written() {
        let mut set = set();
        assert!(!set.forget(RED));
        assert!(set.put_in(card(2), RED, &[0; 2]));
        assert!(!set.forget(RED), "in a socket");
        set.confirm(card(2), &[1; 2]);
        set.take_out(card(2));
        assert!(!set.forget(RED), "not written");
        let offer = set.offer(SaveKey::Unit(RED)).unwrap();
        assert!(!set.forget(RED), "under way");
        set.acknowledge(offer.key, offer.write, WriteAck::Complete);
        assert!(set.forget(RED));
        assert_eq!(set.image(SaveKey::Unit(RED)), None);
        // It was in another machine since.
        assert!(set.put_in(card(2), RED, &[9; 2]));
        assert_eq!(set.waiting().count(), 0);
    }

    #[test]
    fn a_state_with_another_unit_is_refused_by_name() {
        let mut set = set();
        assert!(set.put_in(card(2), [1; 32], &[0; 4]));
        assert!(set.has_unit(DevicePath::port(2)));
        assert!(!set.has_unit(DevicePath::port(3)));
        let state = |first, second| [(card(2), first), (card(3), second)];
        assert_eq!(set.same_units(state(Some([1; 32]), None)), Ok(()));
        for (first, second, port, unit) in [
            (Some([2; 32]), None, 2, Some([2; 32])),
            (None, None, 2, None),
            (Some([1; 32]), Some([2; 32]), 3, Some([2; 32])),
        ] {
            assert_eq!(
                set.same_units(state(first, second)),
                Err(StateError::OtherUnit {
                    at: DevicePath::port(port),
                    unit,
                })
            );
        }
    }

    #[test]
    fn a_detached_unit_stays_detached_when_it_comes_back() {
        let mut set = set();
        assert!(set.put_in(card(2), RED, &[0; 2]));
        set.restored(card(2), &[7; 2], Lineage::Foreign);
        set.take_out(card(2));
        assert!(set.put_in(card(2), RED, &[7; 2]));
        assert_eq!(set.detached(card(2)), Some(DetachReason::Loaded));
        set.confirm(card(2), &[8; 2]);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.take_notice().unwrap().id, card(2));
        // Its file does not have these bytes, so the session keeps them.
        set.take_out(card(2));
        assert!(!set.forget(RED));
        assert_eq!(set.image(SaveKey::Unit(RED)), Some(&[8; 2][..]));
    }

    #[test]
    fn the_shelf_finds_an_image_by_its_digest() {
        let mut set = SaveSet::sealed();
        let digest = set.shelve([1, 2, 3].into());
        assert_eq!(digest, ImageDigest::from(Sha256::digest([1, 2, 3])));
        assert_eq!(set.shelved(&digest).as_deref(), Some(&[1, 2, 3][..]));
        assert_eq!(set.shelved(&[0; 32]), None);
        // What leaves is there, also without a file.
        assert!(set.put_in(card(2), RED, &[0; 2]));
        set.confirm(card(2), &[4; 2]);
        set.take_out(card(2));
        let last = Sha256::digest([4; 2]).into();
        assert_eq!(set.shelved(&last).as_deref(), Some(&[4; 2][..]));
        for n in 0..SHELF {
            set.shelve(n.to_be_bytes().as_slice().into());
        }
        assert_eq!(set.shelved(&digest), None, "the oldest made room");
    }

    #[test]
    fn a_sealed_set_offers_nothing() {
        let mut set = SaveSet::sealed();
        set.add(FLASH, &[0; 4]);
        set.confirm(FLASH, &[1; 4]);
        set.touch(FLASH);
        set.restored(FLASH, &[2; 4], Lineage::Foreign);
        assert_eq!(set.waiting().count(), 0);
        assert_eq!(set.offer(FLASH), None);
        assert!(!set.keep(FLASH, &[2; 4]));
        assert_eq!(set.take_notice(), None);
        assert_eq!(set.image(FLASH), Some(&[2; 4][..]));
    }

    #[test]
    fn a_retried_offer_keeps_its_revision_and_sidecar_while_newer_state_waits() {
        let mut set = SaveSet::new();
        set.add_with_sidecar(FLASH, &[0; 4], &[0x00, 0x00]);
        assert_eq!(set.revision(FLASH), Some(0));
        assert_eq!(set.pending_revision(FLASH), None);
        assert_eq!(set.sidecar(FLASH), Some(&[0x00, 0x00][..]));

        set.confirm_with_sidecar(FLASH, &[1; 4], &[0x11, 0x22]);
        assert_eq!(set.revision(FLASH), Some(1));
        let first = set.offer(FLASH).unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(first.image[..], [1; 4]);
        assert_eq!(first.sidecar[..], [0x11, 0x22]);
        assert_eq!(set.pending_revision(FLASH), Some(1));

        // Newer confirmed state advances revision while write 1 is under way.
        set.confirm_with_sidecar(FLASH, &[2; 4], &[0x33, 0x44]);
        assert_eq!(set.revision(FLASH), Some(2));
        assert_eq!(set.pending_revision(FLASH), Some(1));
        assert_eq!(set.offer(FLASH), None);

        // Failed write 1 retries with its original revision and sidecar.
        set.acknowledge(FLASH, first.write, WriteAck::Incomplete);
        assert!(set.waiting().eq([Waiting {
            key: FLASH.into(),
            revision: 1,
            out: false,
        }]));
        assert_eq!(set.offer(FLASH), Some(first.clone()));
        set.acknowledge(FLASH, first.write, WriteAck::Complete);
        assert_eq!(set.pending_revision(FLASH), None);

        // Next offer carries revision 2 and its paired sidecar.
        let second = set.offer(FLASH).unwrap();
        assert_eq!(second.revision, 2);
        assert_eq!(second.image[..], [2; 4]);
        assert_eq!(second.sidecar[..], [0x33, 0x44]);
        set.acknowledge(FLASH, second.write, WriteAck::Complete);
        assert_eq!(set.offer(FLASH), None);
    }

    #[test]
    fn a_foreign_load_preserves_preload_revision_and_sidecar_for_flush() {
        let mut set = SaveSet::new();
        set.add_with_sidecar(FLASH, &[0; 4], &[0x10, 0x20]);
        set.confirm_with_sidecar(FLASH, &[1; 4], &[0x11, 0x22]);
        assert_eq!(set.revision(FLASH), Some(1));

        // Foreign load detaches while keeping pre-load revision 1 queued.
        set.restored_with_sidecar(FLASH, &[9; 4], &[0x99, 0x88], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), Some(DetachReason::Loaded));
        assert_eq!(set.image(FLASH), Some(&[9; 4][..]));
        assert_eq!(set.sidecar(FLASH), Some(&[0x99, 0x88][..]));
        assert_eq!(set.revision(FLASH), Some(1));

        // Detached writes update only the detached copy, never the pre-load revision.
        set.confirm_with_sidecar(FLASH, &[8; 4], &[0x77, 0x66]);
        set.touch(FLASH);
        assert_eq!(set.revision(FLASH), Some(1));
        assert_eq!(set.image(FLASH), Some(&[8; 4][..]));
        assert_eq!(set.sidecar(FLASH), Some(&[0x77, 0x66][..]));

        let preload = set.offer(FLASH).unwrap();
        assert_eq!(preload.revision, 1);
        assert_eq!(preload.image[..], [1; 4]);
        assert_eq!(preload.sidecar[..], [0x11, 0x22]);
        assert!(!preload.keep);
        set.acknowledge(FLASH, preload.write, WriteAck::Complete);
        assert_eq!(set.offer(FLASH), None);
        assert_eq!(set.waiting().count(), 0);

        // Keeping the detached saves promotes its sidecar and advances revision.
        assert!(set.keep(FLASH, &[8; 4]));
        assert_eq!(set.detached(FLASH), None);
        let kept = set.offer(FLASH).unwrap();
        assert_eq!(kept.revision, 2);
        assert_eq!(kept.image[..], [8; 4]);
        assert_eq!(kept.sidecar[..], [0x77, 0x66]);
        assert!(kept.keep);
    }

    #[test]
    fn a_foreign_load_with_identical_ram_and_different_sidecar_detaches() {
        let mut set = SaveSet::new();
        set.add_with_sidecar(FLASH, &[1; 4], &[0xAA, 0xBB, 0xCC, 0xDD]);
        assert_eq!(set.waiting().count(), 0);

        // Identical RAM and identical sidecar stay attached.
        set.restored_with_sidecar(FLASH, &[1; 4], &[0xAA, 0xBB, 0xCC, 0xDD], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), None);
        assert_eq!(set.take_notice(), None);

        // Rewind within the session never detaches even when sidecar differs.
        set.restored_with_sidecar(FLASH, &[1; 4], &[0x01, 0x02, 0x03, 0x04], Lineage::Retained);
        assert_eq!(set.detached(FLASH), None);

        // Foreign load with identical RAM and different sidecar must detach.
        set.restored_with_sidecar(FLASH, &[1; 4], &[0x01, 0x02, 0x03, 0x04], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), Some(DetachReason::Loaded));
        assert_eq!(
            set.take_notice(),
            Some(SaveNotice {
                id: FLASH,
                detached: DetachReason::Loaded,
            })
        );
        assert_eq!(set.sidecar(FLASH), Some(&[0x01, 0x02, 0x03, 0x04][..]));
        assert_eq!(set.waiting().count(), 0);

        // Sidecar-only changes before a foreign load are dirty and still flush.
        let mut dirty = SaveSet::new();
        dirty.add_with_sidecar(FLASH, &[1; 4], &[0xAA, 0xBB, 0xCC, 0xDD]);
        dirty.confirm_with_sidecar(FLASH, &[1; 4], &[0x11, 0x22, 0x33, 0x44]);
        assert_eq!(dirty.revision(FLASH), Some(1));
        assert_eq!(dirty.waiting().count(), 1);
        dirty.restored_with_sidecar(FLASH, &[1; 4], &[0x99, 0x88, 0x77, 0x66], Lineage::Foreign);
        assert_eq!(dirty.detached(FLASH), Some(DetachReason::Loaded));
        let offer = dirty.offer(FLASH).unwrap();
        assert_eq!(offer.revision, 1);
        assert_eq!(offer.image[..], [1; 4]);
        assert_eq!(offer.sidecar[..], [0x11, 0x22, 0x33, 0x44]);
        dirty.acknowledge(FLASH, offer.write, WriteAck::Complete);
        assert_eq!(dirty.offer(FLASH), None);
    }

    #[test]
    fn keeping_while_preload_write_fails_retries_preload_before_kept_write() {
        let mut set = SaveSet::new();
        set.add_with_sidecar(FLASH, &[0; 4], &[0x00, 0x00]);
        set.confirm_with_sidecar(FLASH, &[1; 4], &[0x11, 0x22]);
        let preload = set.offer(FLASH).unwrap();
        assert_eq!(preload.revision, 1);
        assert_eq!(preload.sidecar[..], [0x11, 0x22]);
        assert!(!preload.keep);

        // Foreign load detaches while pre-load write is still under way.
        set.restored_with_sidecar(FLASH, &[7; 4], &[0x77, 0x88], Lineage::Foreign);
        assert_eq!(set.detached(FLASH), Some(DetachReason::Loaded));

        // Player chooses Keep while the pre-load write is still in flight.
        assert!(set.keep(FLASH, &[7; 4]));
        assert_eq!(set.detached(FLASH), None);
        assert_eq!(set.revision(FLASH), Some(2));
        assert_eq!(set.offer(FLASH), None, "pre-load write is still under way");

        // Pre-load write fails: it retries first with keep=false and rev 1.
        set.acknowledge(FLASH, preload.write, WriteAck::Incomplete);
        let retry = set.offer(FLASH).unwrap();
        assert_eq!(retry, preload);
        assert!(!retry.keep);
        set.acknowledge(FLASH, retry.write, WriteAck::Complete);

        // Kept write follows with keep=true, rev 2, and the detached sidecar.
        let kept = set.offer(FLASH).unwrap();
        assert_eq!(kept.revision, 2);
        assert_eq!(kept.image[..], [7; 4]);
        assert_eq!(kept.sidecar[..], [0x77, 0x88]);
        assert!(kept.keep);
        set.acknowledge(FLASH, kept.write, WriteAck::Complete);
        assert_eq!(set.offer(FLASH), None);
    }
}
